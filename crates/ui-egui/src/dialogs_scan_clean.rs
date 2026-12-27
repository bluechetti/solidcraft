//! The scan-cleaning dialogs. Remove Floating Pieces (`scan.remove_floating`): the scan's pieces are
//! found once, and the slider says how small a piece must be, against the largest, to float; the
//! pieces that would go are painted on the scan (in the analysis colours' bad colour) and counted.
//! A click on a piece turns it over: one that would go stays, one that would stay goes. OK takes
//! them off, one undo step.
//!
//! Fill Holes (`scan.fill_holes`): the scan's holes and rims are found once and outlined over the
//! picture, those it would close in the accent colour and the rest dimmed; the size limit ticks
//! the holes within it, and a click by an outline ticks or unticks that ring (a rim ticked is
//! capped). OK closes the ticked ones, one undo step.
//!
//! Reduce Scan (`scan.reduce`): to a tolerance (how far the surface may move from the scan, a
//! quarter of the scan's own tolerance until one is typed; as few triangles as that allows) or to
//! a share (how much of the scan to keep, the count it means, and the most a collapse may move
//! the surface), and whether the rim stays put; OK reduces it, one undo step, and the status line
//! says how far the scan was measured to lie from the result.

use cad_geom::det::DetMath as _;
use std::cell::Cell;
use std::sync::Arc;

use serde_json::{Value, json};
use solidcraft_engine::cmd::scan::clean;
use solidcraft_engine::doc::scan_clean::CleanStep;
use solidcraft_viewport_gpu::view::{CloudStyle, ColorMode, GpuCloud};

use cad_values::Vec3;
use solidcraft_engine::geom::prelude::*;

use crate::SolveApp;
use crate::dialogs::{Kind, check, form_row};
use crate::scan_dots::{Dot, cloud_dot};
use crate::ui_kit;

/// The marks' id among the clouds the viewport draws.
const CLOUD_ID: u128 = crate::scan_overlay::Overlay::Clean.id();

/// A mark's size on screen, in pixels.
const DOT_PIXELS: f32 = 3.0;

thread_local! {
    static VERSION: Cell<u64> = const { Cell::new(0) };
}

/// The Remove Floating Pieces dialog's values.
#[derive(Clone, Debug)]
pub struct Floating {
    /// The share of the largest piece below which a piece floats, as log₁₀ of a percentage.
    pub log_percent: f64,
    shown: Option<Shown>,
}

impl Default for Floating {
    fn default() -> Self {
        Floating { log_percent: (100.0 * clean::FLOATING_SHARE).det_log10(), shown: None }
    }
}

#[derive(Clone, Debug)]
struct Shown {
    key: (u64, u64, String),
    result: Result<Marked, String>,
}

#[derive(Clone, Debug)]
struct Marked {
    body: String,
    /// The clicks that keep a piece the size would take off, and that take off one it would keep.
    keep: Vec<[f64; 3]>,
    remove: Vec<[f64; 3]>,
    pieces: usize,
    floating: usize,
    triangles: usize,
    version: u64,
    dots: Arc<Vec<u8>>,
}

pub fn start(_app: &SolveApp, id: &str) -> Option<(Kind, Vec<crate::selection::SelInput>)> {
    match id {
        "scan.remove_floating" => {
            Some((Kind::ScanFloating(Floating::default()), vec![crate::selection::SelInput::new("Point", crate::selection::FACES, true).places()]))
        }
        "scan.fill_holes" => Some((Kind::ScanHoles(Holes::default()), Vec::new())),
        "scan.reduce" => Some((Kind::ScanReduce(Reduce::default()), vec![crate::selection::SelInput::new("Point", crate::selection::FACES, false)])),
        "scan.clean_up" => Some((Kind::ScanCleanUp(CleanUp::default()), Vec::new())),
        _ => None,
    }
}

/// A tool's dialog `kind` set to the settings of the Scan Clean `step` being edited.
pub fn refill(kind: &mut Kind, step: &CleanStep) {
    match (kind, step) {
        (Kind::ScanFloating(k), CleanStep::RemoveFloating { below, .. }) => k.log_percent = (100.0 * below).max(MIN_PERCENT).det_log10(),
        (Kind::ScanHoles(k), CleanStep::FillHoles { max_edges, fair, at }) => {
            k.max_edges = *max_edges as usize;
            k.fair = *fair;
            k.at = at.iter().map(|p| cad_values::Vec3::new(p[0], p[1], p[2])).collect();
            k.by_hand = !at.is_empty();
        }
        (Kind::ScanReduce(k), CleanStep::Reduce { within, ratio, max_error, keep_rim, area, .. }) => {
            // A step keeps the way it was made: one with no tolerance is a share, as it always was.
            k.to = if within.is_some() { TO_TOLERANCE } else { TO_SHARE };
            k.within = within.unwrap_or(0.0);
            k.floor = ratio.filter(|_| within.is_some());
            k.percent = ratio.map_or(50.0, |r| (100.0 * r).clamp(1.0, 99.0));
            k.max_error = *max_error;
            k.keep_rim = *keep_rim;
            k.kept = area.as_ref().and_then(|a| serde_json::to_value(a).ok());
        }
        (Kind::ScanRun(k), CleanStep::Remesh { cell, sharp, offset, area, .. }) if k.id == "scan.remesh" => {
            k.cell = *cell;
            k.sharp = *sharp;
            k.offset = None;
            k.offset_expr = offset.as_ref().map(|e| e.as_str().to_owned());
            k.kept = area.as_ref().and_then(|a| serde_json::to_value(a).ok());
        }
        (Kind::ScanRun(k), CleanStep::TidyRim { ears, rows, even, holes }) if k.id == "scan.tidy_rim" => {
            k.ears = *ears;
            k.rows = f64::from(*rows);
            k.even = *even;
            k.holes = *holes;
        }
        (Kind::ScanRun(k), CleanStep::RemoveAndFill { area, fair }) if k.id == "scan.remove_and_fill" => {
            k.fair = *fair;
            k.kept = serde_json::to_value(area).ok();
        }
        (Kind::ScanDenoise(k), CleanStep::Denoise { strength, area }) => {
            *k = strength.map_or_else(crate::dialogs_scan_denoise::Denoise::default, crate::dialogs_scan_denoise::Denoise::chosen);
            k.kept = area.as_ref().and_then(|a| serde_json::to_value(a).ok());
        }
        _ => {}
    }
}

/// The dialog `d` set to the Scan Clean `step` of the scan `body` being edited, for the steps that
/// keep a place on it (Split Mesh's cutter, Mirror Fill's plane): kept in the scan's own frame,
/// shown in the world where the scan's component puts it, as the commands turn them.
pub fn refill_placed(app: &SolveApp, d: &mut crate::dialogs::Dialog, body: &str, step: &CleanStep) {
    let frame = solidcraft_engine::cmd::scan::scan_frame(&app.session, body);
    match (&mut d.kind, step) {
        (Kind::ScanSplit(k), CleanStep::Split { .. }) => crate::dialogs_scan_split::refill(k, step, frame.as_ref()),
        (Kind::ScanSymmetry(k), CleanStep::MirrorFill { .. }) => {
            crate::dialogs_scan::refill(k, step, frame.as_ref());
            // On the step's own scan, whatever else is selected.
            if let Some(scan) = d.inputs.get_mut(1) {
                scan.items = vec![solidcraft_engine::Sel::Body { name: body.to_owned() }];
            }
        }
        _ => {}
    }
}

/// The smallest share the Remove Floating slider shows, in percent.
const MIN_PERCENT: f64 = 0.01;

impl Floating {
    /// The share of the largest piece, 0 to 0.5.
    pub fn share(&self) -> f64 {
        (10f64.det_powf(self.log_percent) / 100.0).clamp(0.0, 0.5)
    }
}

/// Mark the floating pieces again when the share or the design has changed.
fn mark(app: &SolveApp, k: &mut Floating, inputs: &[crate::selection::SelInput]) {
    let clicks: Vec<(String, cad_values::Vec3)> = crate::selection::items(inputs, 0)
        .iter()
        .filter_map(|s| match s {
            solidcraft_engine::Sel::Face { body, point, .. } => Some((body.clone(), *point)),
            _ => None,
        })
        .collect();
    let key = (k.log_percent.to_bits(), app.session.revision, format!("{clicks:?}"));
    if k.shown.as_ref().is_some_and(|s| s.key == key) {
        return;
    }
    let share = k.share();
    let result = clean::pieces_of(&app.session, None, "scan.remove_floating").map_err(|e| e.to_string()).and_then(|(body, found)| {
        let mut floating = found.floating(share);
        // Each click turns its piece over (twice, back); a point of the piece's own finds it again
        // as the step runs.
        let mut flips: Vec<Option<cad_values::Vec3>> = vec![None; floating.len()];
        for (_, at) in clicks.iter().filter(|(b, _)| *b == body) {
            if let Some(f) = clean::piece_at(&app.session, &body, &found, *at).and_then(|p| flips.get_mut(p)) {
                *f = if f.is_some() { None } else { Some(*at) };
            }
        }
        let (mut keep, mut remove) = (Vec::new(), Vec::new());
        for (f, flip) in floating.iter_mut().zip(&flips) {
            if let Some(a) = flip {
                *f = !*f;
                if *f { &mut remove } else { &mut keep }.push([a.x, a.y, a.z]);
            }
        }
        let shown = solidcraft_engine::cmd::scan::shown_mesh(&app.session, &body).ok_or("the scan is gone")?;
        let (positions, triangles) = (shown.positions.as_slice(), shown.triangles.as_slice());
        let rgb = solidcraft_theme::Tokens::get().analysis.draft[2].map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8);
        let mut dots = Vec::new();
        let going = |t: usize| found.of.get(t).is_some_and(|&p| p != u32::MAX && floating.get(p as usize) == Some(&true));
        let count = (0..triangles.len()).filter(|&t| going(t)).count();
        // Every so many past the most a colouring paints.
        let step = count.div_ceil(crate::scan_dots::PAINT_MOST).max(1);
        let lifts = crate::scan_dots::PaintLifts::of(positions, triangles);
        for tri in triangles.iter().enumerate().filter(|(t, _)| going(*t)).step_by(step).map(|(_, tri)| tri) {
            lifts.paint(&mut dots, positions, *tri, 0.0, rgb);
        }
        let version = VERSION.with(|v| {
            v.set(v.get() + 1);
            v.get()
        });
        Ok(Marked {
            body,
            keep,
            remove,
            pieces: found.sizes.len(),
            floating: floating.iter().filter(|f| **f).count(),
            triangles: count,
            version,
            dots: Arc::new(dots),
        })
    });
    k.shown = Some(Shown { key, result });
}

/// The dialog's rows.
pub fn rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut Floating, inputs: &[crate::selection::SelInput]) -> bool {
    mark(app, k, inputs);
    // 0.05 % to 50 % of the largest piece, on a log scale.
    let format = |v: f64| format!("{:.2} %", 10f64.det_powf(v));
    form_row(ui, solidcraft_ui_text::tr("ui.scan_floating_below"), |ui| {
        ui_kit::slider(ui, &mut k.log_percent, -1.3..=1.7, ui_kit::Slider { format, ..ui_kit::Slider::default() })
    });
    match k.shown.as_ref().map(|s| &s.result) {
        Some(Ok(m)) => {
            let found = solidcraft_ui_text::format(
                "ui.scan_floating_found",
                &[("floating", &m.floating.to_string()), ("pieces", &m.pieces.to_string()), ("triangles", &m.triangles.to_string())],
            );
            ui_kit::text(ui, &found, ui_kit::Text::Note("scan_floating_found"));
        }
        Some(Err(why)) => {
            ui_kit::text(ui, &crate::dialogs::shown_error(why), ui_kit::Text::Report("scan_floating_error", true));
        }
        None => {}
    }
    ui_kit::text(ui, solidcraft_ui_text::tr("ui.scan_floating_hint"), ui_kit::Text::Hint("scan_floating_hint"));
    false
}

/// What OK runs: the floating pieces taken off.
pub fn commands(k: &Floating) -> Result<Vec<(String, Value)>, String> {
    let m = k.shown.as_ref().ok_or("still finding the pieces")?.result.as_ref().map_err(Clone::clone)?;
    if m.floating == 0 {
        return Err(solidcraft_ui_text::tr("ui.scan_floating_none").into());
    }
    let mut p = json!({"body": m.body, "below": k.share()});
    if !m.keep.is_empty() {
        p["keep"] = json!(m.keep);
    }
    if !m.remove.is_empty() {
        p["remove"] = json!(m.remove);
    }
    Ok(vec![("scan.remove_floating".into(), p)])
}

/// The floating pieces marked for the GPU viewport while the dialog is open.
pub(crate) fn gpu_marks(app: &SolveApp) -> Option<GpuCloud> {
    let Some(Kind::ScanFloating(k)) = app.dialog.as_ref().map(|d| &d.kind) else { return None };
    let m = k.shown.as_ref()?.result.as_ref().ok()?;
    Some(GpuCloud {
        id: CLOUD_ID,
        version: m.version,
        dots: crate::scan_dots::none(),
        segments: crate::scan_dots::none(),
        triangles: m.dots.clone(),
        style: CloudStyle { mode: ColorMode::Own, range: [0.0, 1.0], filters: Default::default(), point_size: DOT_PIXELS },
    })
}

/// The Fill Holes dialog's values.
#[derive(Clone, Debug)]
pub struct Holes {
    /// The largest hole to close, by its size across in mm; 0 until the holes are found, when it
    /// starts at the largest hole of at most [`Holes::max_edges`] edges round it.
    pub largest: f64,
    /// The size limit of a step made before holes were chosen by size: edges round a hole.
    pub max_edges: usize,
    /// Each patch shaped to carry the surface across.
    pub fair: bool,
    /// The rings ticked by hand, each by a point of its own, once a click has ticked one.
    pub at: Vec<Vec3>,
    /// Whether the rings are ticked by hand ([`Holes::at`]) rather than by the size limit.
    pub by_hand: bool,
    found: Option<FoundHoles>,
}

impl Default for Holes {
    fn default() -> Self {
        Holes { largest: 0.0, max_edges: clean::MAX_EDGES, fair: true, at: Vec::new(), by_hand: false, found: None }
    }
}

/// One ring of open edges round a hole or along a piece's rim.
#[derive(Clone, Debug)]
struct Outline {
    points: Vec<Vec3>,
    edges: usize,
    rim: bool,
    /// How big it is: the width of the box round it, mm.
    across: f64,
}

/// The width of the box round `points`.
fn across(points: &[Vec3]) -> f64 {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in points {
        for (k, v) in [p.x, p.y, p.z].into_iter().enumerate() {
            lo[k] = lo[k].min(v);
            hi[k] = hi[k].max(v);
        }
    }
    let d: f64 = (0..3).map(|k| (hi[k] - lo[k]).det_powi(2)).sum::<f64>().sqrt();
    if d.is_finite() { d } else { 0.0 }
}

#[derive(Clone, Debug)]
struct FoundHoles {
    revision: u64,
    /// The scan, its rings and the open edges in none; or why not.
    result: Result<(String, Vec<Outline>, usize), String>,
}

/// The ring passing nearest `at`, by its points (as the step finds a ticked ring again).
fn nearest(outlines: &[Outline], at: Vec3) -> Option<usize> {
    let far = |o: &Outline| o.points.iter().map(|p| p.dist(at)).fold(f64::INFINITY, f64::min);
    (0..outlines.len()).min_by(|&a, &b| far(&outlines[a]).total_cmp(&far(&outlines[b])))
}

impl Holes {
    /// Which rings OK closes: those ticked by hand, else the holes within the size limit.
    fn ticked(&self, outlines: &[Outline]) -> Vec<bool> {
        if !self.by_hand {
            // A hair over, so the hole the limit was set from is ticked too.
            let limit = self.largest * (1.0 + 1e-9);
            return outlines.iter().map(|o| !o.rim && o.across <= limit).collect();
        }
        let mut ticked = vec![false; outlines.len()];
        for &a in &self.at {
            if let Some(t) = nearest(outlines, a).and_then(|i| ticked.get_mut(i)) {
                *t = true;
            }
        }
        ticked
    }

    /// Tick or untick ring `i`: from then on the rings are ticked by hand.
    fn turn(&mut self, outlines: &[Outline], i: usize) {
        let mut ticked = self.ticked(outlines);
        if let Some(t) = ticked.get_mut(i) {
            *t = !*t;
        }
        self.by_hand = true;
        self.at = outlines.iter().zip(ticked).filter(|(o, t)| *t && !o.points.is_empty()).map(|(o, _)| o.points[0]).collect();
    }
}

/// Find the holes again when the design has changed.
fn find_holes(app: &SolveApp, k: &mut Holes) {
    if k.found.as_ref().is_some_and(|f| f.revision == app.session.revision) {
        return;
    }
    let result = clean::holes_of(&app.session, None, "scan.fill_holes").map_err(|e| e.to_string()).and_then(|(body, found)| {
        let shown = solidcraft_engine::cmd::scan::shown_mesh(&app.session, &body).ok_or("the scan is gone")?;
        let positions = shown.positions.as_slice();
        let outlines: Vec<Outline> = found
            .rings
            .iter()
            .map(|r| {
                let points: Vec<Vec3> = r.points.iter().filter_map(|&i| positions.get(i as usize).copied()).collect();
                Outline { across: across(&points), edges: r.points.len(), rim: r.rim, points }
            })
            .collect();
        Ok((body, outlines, found.unfillable_edges))
    });
    // The size limit starts where the edge limit was: the largest hole within it.
    if k.largest <= 0.0
        && let Ok((_, outlines, _)) = &result
    {
        k.largest = outlines.iter().filter(|o| !o.rim && o.edges <= k.max_edges).map(|o| o.across).fold(0.0, f64::max);
    }
    k.found = Some(FoundHoles { revision: app.session.revision, result });
}

/// The Fill Holes dialog's rows.
pub fn holes_rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut Holes) -> bool {
    find_holes(app, k);
    let before = k.largest;
    let (units, decimals) = (app.session.doc.units.clone(), app.preferences.length_decimals);
    form_row(ui, solidcraft_ui_text::tr("ui.scan_holes_largest"), |ui| ui_kit::length_field(ui, &mut k.largest, &units, decimals));
    k.largest = k.largest.max(0.0);
    if k.largest != before {
        // A new limit ticks by size again.
        k.at.clear();
        k.by_hand = false;
    }
    form_row(ui, solidcraft_ui_text::tr("ui.scan_holes_fair"), |ui| check(ui, &mut k.fair));
    match k.found.as_ref().map(|f| &f.result) {
        Some(Ok((_, outlines, unfillable))) => {
            let within = k.ticked(outlines).iter().filter(|t| **t).count();
            let holes = outlines.iter().filter(|o| !o.rim).count();
            let found = solidcraft_ui_text::format(
                "ui.scan_holes_found",
                &[("within", &within.to_string()), ("holes", &holes.to_string()), ("unfillable", &unfillable.to_string())],
            );
            ui_kit::text(ui, &found, ui_kit::Text::Note("scan_holes_found"));
            if ui_kit::row(ui, "", |ui| ui_kit::button(ui, solidcraft_ui_text::tr("ui.scan_holes_by_size"), ui_kit::Button::Enabled(k.by_hand)))
                .clicked()
            {
                k.at.clear();
                k.by_hand = false;
            }
        }
        Some(Err(why)) => {
            ui_kit::text(ui, &crate::dialogs::shown_error(why), ui_kit::Text::Report("scan_holes_error", true));
        }
        None => {}
    }
    ui_kit::text(ui, solidcraft_ui_text::tr("ui.scan_holes_hint"), ui_kit::Text::Hint("scan_holes_hint"));
    false
}

/// What OK runs: the ticked holes closed.
pub fn holes_commands(k: &Holes) -> Result<Vec<(String, Value)>, String> {
    let (body, outlines, _) = k.found.as_ref().ok_or("still finding the holes")?.result.as_ref().map_err(Clone::clone)?;
    if !k.ticked(outlines).iter().any(|t| *t) {
        return Err(solidcraft_ui_text::tr("ui.scan_holes_none").into());
    }
    // The holes ticked, each by a point of its own, whether by size or by hand: the step closes
    // those, found again by their points when the scan is cleaned again.
    let at: Vec<[f64; 3]> = if k.by_hand {
        k.at.iter().map(|a| [a.x, a.y, a.z]).collect()
    } else {
        outlines
            .iter()
            .zip(k.ticked(outlines))
            .filter(|(o, t)| *t && !o.points.is_empty())
            .map(|(o, _)| [o.points[0].x, o.points[0].y, o.points[0].z])
            .collect()
    };
    let p = json!({"body": body, "max_edges": k.max_edges, "fair": k.fair, "at": at});
    Ok(vec![("scan.fill_holes".into(), p)])
}

/// Whether Fill Holes is open: a click in the view ticks the ring nearest it.
pub(crate) fn choosing_holes(app: &SolveApp) -> bool {
    matches!(app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanHoles(_)))
}

/// How near an outline, in points on screen, a click ticks it.
const CLICK_REACH: f32 = 24.0;

/// The ring whose outline passes nearest `at` on screen, within [`CLICK_REACH`].
fn under(outlines: &[Outline], proj: &crate::viewport::Proj, at: egui::Pos2) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, o) in outlines.iter().enumerate() {
        let line: Vec<egui::Pos2> = o.points.iter().filter_map(|p| proj.to_screen(*p)).collect();
        for (j, &a) in line.iter().enumerate() {
            let b = line[(j + 1) % line.len()];
            let d = egui::Rect::from_two_pos(a, b).distance_to_pos(at).max(segment_distance(a, b, at));
            if d <= CLICK_REACH && best.is_none_or(|(_, e)| d < e) {
                best = Some((i, d));
            }
        }
    }
    best.map(|(i, _)| i)
}

fn segment_distance(a: egui::Pos2, b: egui::Pos2, p: egui::Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 { ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
    (a + ab * t).distance(p)
}

/// A click in the view while Fill Holes is open: the ring whose outline is nearest is ticked or
/// unticked.
pub(crate) fn hole_click(app: &mut SolveApp, proj: &crate::viewport::Proj, at: egui::Pos2) {
    let Some(Kind::ScanHoles(k)) = app.dialog.as_mut().map(|d| &mut d.kind) else { return };
    let Some(Ok((_, outlines, _))) = k.found.as_ref().map(|f| &f.result) else { return };
    let outlines = outlines.clone();
    if let Some(i) = under(&outlines, proj, at) {
        k.turn(&outlines, i);
    } else {
        app.set_tool_hint(solidcraft_ui_text::tr("ui.scan_pick_hole"));
    }
}

/// The holes outlined over the picture while the dialog is open: those OK closes in the accent
/// colour, the rest dimmed (a rim dashed).
pub(crate) fn draw(app: &SolveApp, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    let Some(Kind::ScanHoles(k)) = app.dialog.as_ref().map(|d| &d.kind) else { return };
    let Some(Ok((_, outlines, _))) = k.found.as_ref().map(|f| &f.result) else { return };
    let t = solidcraft_theme::Tokens::get();
    for (o, ticked) in outlines.iter().zip(k.ticked(outlines)) {
        let stroke = if ticked { egui::Stroke::new(2.5, t.accent) } else { egui::Stroke::new(1.0, t.text_dim) };
        let mut line: Vec<egui::Pos2> = o.points.iter().filter_map(|p| proj.to_screen(*p)).collect();
        if line.len() == o.points.len() && line.len() > 1 {
            line.push(line[0]);
            if o.rim && !ticked {
                painter.extend(egui::Shape::dashed_line(&line, stroke, 6.0, 4.0));
            } else {
                painter.add(egui::Shape::line(line, stroke));
            }
        }
    }
}

/// The Clean Up dialog's values: which tools run, in order.
#[derive(Clone, Debug)]
pub struct CleanUp {
    pub repair: bool,
    pub floating: bool,
    pub holes: bool,
    pub reduce: bool,
    /// The share of the triangles Reduce keeps, in percent.
    pub percent: f64,
    /// What OK would do, worked out on a copy of the design beside the window (Clean Up's reply),
    /// for the values in the key, and the one being worked out: pressing the button showed
    /// nothing of what each tool would do until OK had done it.
    shown: Option<(String, Result<Value, String>)>,
    pending: Option<std::sync::Arc<crate::scan_job::Job<String, Result<Value, String>>>>,
}

impl Default for CleanUp {
    fn default() -> Self {
        CleanUp { repair: true, floating: true, holes: true, reduce: false, percent: 50.0, shown: None, pending: None }
    }
}

/// Work out again what Clean Up would do when its ticks or the design have changed, beside the
/// window, up to [`crate::dialogs_scan_run::PREVIEW_MOST`] triangles (past that, how many).
fn clean_up_preview(app: &SolveApp, k: &mut CleanUp) -> Option<usize> {
    let size = crate::scan_job::biggest_scan(app);
    let Ok(Some((id, p))) = clean_up_commands(k).map(|c| c.into_iter().next()) else {
        k.shown = None;
        k.pending = None;
        return None;
    };
    if size > crate::dialogs_scan_run::preview_most() {
        k.shown = None;
        k.pending = None;
        return Some(size);
    }
    let key = format!("{p}|{}", app.session.revision);
    if k.shown.as_ref().is_some_and(|(shown, _)| *shown == key) {
        k.pending = None;
        return None;
    }
    if let Some(job) = k.pending.clone() {
        match job.poll() {
            crate::scan_job::Poll::Working if job.key == key => return None,
            crate::scan_job::Poll::Done(result) if job.key == key => {
                k.pending = None;
                k.shown = Some((key, result));
                return None;
            }
            _ => k.pending = None,
        }
    }
    let (given, command) = (p.clone(), id.clone());
    let work = move |s: &solidcraft_engine::Session| s.scratch().execute(&command, &given).map_err(|e| e.to_string());
    match crate::scan_job::spawn(app, key.clone(), work) {
        Some(job) => k.pending = Some(std::sync::Arc::new(job)),
        None => k.shown = Some((key, app.session.scratch().execute(&id, &p).map_err(|e| e.to_string()))),
    }
    None
}

/// What each tool of Clean Up would do (its note), and the scan's triangles before and after.
fn clean_up_result_rows(app: &SolveApp, ui: &mut egui::Ui, k: &CleanUp, too_large: Option<usize>) {
    let tr = solidcraft_ui_text::tr_by_id;
    match k.shown.as_ref().map(|(_, r)| r) {
        Some(Err(why)) => {
            ui_kit::text(ui, &crate::dialogs::shown_error(why), ui_kit::Text::Report("scan_clean_up_error", true));
        }
        Some(Ok(r)) => {
            for step in r.get("steps").and_then(Value::as_array).into_iter().flatten() {
                let (Some(command), Some(note)) = (step.get("command").and_then(Value::as_str), step.get("note").and_then(Value::as_str)) else {
                    continue;
                };
                let key = format!("cmd.{}", command.replace('.', "_"));
                let label = tr(&key);
                ui_kit::text(ui, &format!("{label}: {note}"), ui_kit::Text::Hint("scan_clean_up_step"));
            }
            let body = r.get("body").and_then(Value::as_str);
            let before = body.and_then(|b| app.session.model.state().body(b).and_then(|b| b.body.kept_mesh()).map(|m| m.triangles.len()));
            if let (Some(before), Some(after)) = (before, r.get("triangles").and_then(Value::as_u64)) {
                let change =
                    solidcraft_ui_text::format("ui.scan_run_triangles_change", &[("before", &before.to_string()), ("after", &after.to_string())]);
                form_row(ui, tr("ui.scan_run_triangles"), |ui| ui_kit::text(ui, &change, ui_kit::Text::Cell));
            }
        }
        None => {}
    }
    if k.pending.is_some() {
        ui_kit::text(ui, tr("ui.scan_run_working"), ui_kit::Text::Hint("scan_clean_up_refining"));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    if let Some(count) = too_large {
        let text = solidcraft_ui_text::format("ui.scan_run_too_large", &[("triangles", &count.to_string())]);
        ui_kit::text(ui, &text, ui_kit::Text::Hint("scan_clean_up_too_large"));
    }
}

/// The Clean Up dialog's rows: a tick for each tool, in the order they run.
pub fn clean_up_rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut CleanUp) -> bool {
    let tr = solidcraft_ui_text::tr;
    form_row(ui, tr("cmd.scan_repair"), |ui| check(ui, &mut k.repair));
    form_row(ui, tr("cmd.scan_remove_floating"), |ui| check(ui, &mut k.floating));
    form_row(ui, tr("cmd.scan_fill_holes"), |ui| check(ui, &mut k.holes));
    form_row(ui, tr("cmd.scan_reduce"), |ui| check(ui, &mut k.reduce));
    if k.reduce {
        let format = |v: f64| format!("{v:.0} %");
        form_row(ui, tr("ui.scan_clean_up_reduce"), |ui| {
            ui_kit::slider(ui, &mut k.percent, 5.0..=95.0, ui_kit::Slider { format, ..ui_kit::Slider::default() })
        });
    }
    let too_large = clean_up_preview(app, k);
    clean_up_result_rows(app, ui, k, too_large);
    ui_kit::text(ui, tr("ui.scan_clean_up_hint"), ui_kit::Text::Hint("scan_clean_up_hint"));
    false
}

/// What OK runs: one Clean Up, each tool its own step.
pub fn clean_up_commands(k: &CleanUp) -> Result<Vec<(String, Value)>, String> {
    let mut p = json!({"repair": k.repair, "floating": k.floating, "holes": k.holes});
    if k.reduce {
        p["reduce"] = json!((k.percent / 100.0).clamp(0.05, 0.95));
    }
    if !(k.repair || k.floating || k.holes || k.reduce) {
        return Err(solidcraft_ui_text::tr("ui.scan_clean_up_hint").into());
    }
    Ok(vec![("scan.clean_up".into(), p)])
}

/// Reduce Scan's two ways: as far as a tolerance allows, or to a share of the triangles.
pub const TO_TOLERANCE: usize = 0;
pub const TO_SHARE: usize = 1;
/// The tolerance Reduce Scan starts from, as a share of the scan's own: the scan's tolerance is
/// what a fit is held to, and reducing may use up only part of it.
const REDUCE_SHARE_OF_TOLERANCE: f64 = 0.25;

/// The Reduce Scan dialog's values.
#[derive(Clone, Debug)]
pub struct Reduce {
    /// [`TO_TOLERANCE`] or [`TO_SHARE`].
    pub to: usize,
    /// How far the surface may move from the scan, in mm; 0 until one is typed (a quarter of the
    /// scan's tolerance).
    pub within: f64,
    /// Editing a step made with a tolerance and a share: the share, kept as it is.
    pub floor: Option<f64>,
    /// The share of the triangles to keep, in percent.
    pub percent: f64,
    /// The most a collapse may move the surface, in mm; 0 for no such limit.
    pub max_error: f64,
    pub keep_rim: bool,
    /// Which part of the scan: the whole scan unless another way is chosen.
    pub area: crate::scan_area::Area,
    /// The area of the step being edited, as it keeps it: kept as it is.
    pub kept: Option<Value>,
    /// The area chosen, marked on the scan.
    pub marks: AreaMarks,
    /// The scan and its triangles, for the count the share means.
    scan: Option<(u64, Result<(String, usize), String>)>,
}

impl Default for Reduce {
    fn default() -> Self {
        Reduce {
            to: TO_TOLERANCE,
            within: 0.0,
            floor: None,
            percent: 50.0,
            max_error: 0.0,
            keep_rim: true,
            area: crate::scan_area::Area::clean(),
            kept: None,
            marks: AreaMarks::default(),
            scan: None,
        }
    }
}

/// The Area row of a clean tool, or, editing a step made on an area, a note that it keeps it.
pub(crate) fn area_row(app: &SolveApp, ui: &mut egui::Ui, id: &str, area: &mut crate::scan_area::Area, kept: Option<&Value>) {
    if kept.is_some() {
        form_row(ui, solidcraft_ui_text::tr("ui.scan_fit_area"), |ui| {
            ui_kit::text(ui, solidcraft_ui_text::tr("ui.scan_area_kept"), ui_kit::Text::Cell)
        });
    } else {
        crate::scan_area::row(app, ui, id, area);
    }
}

/// The area a clean tool will work on, found beside the window and marked on the scan: for which
/// design, area and selection, and (once in) how many triangles it holds and its marks.
#[derive(Clone, Debug, Default)]
pub struct AreaMarks {
    key: String,
    found: Arc<std::sync::Mutex<Option<Result<(usize, Arc<Vec<u8>>), String>>>>,
    version: u64,
}

/// The area marks' id among the clouds the viewport draws.
const AREA_CLOUD_ID: u128 = crate::scan_overlay::Overlay::CleanArea.id();

/// Find the area again when the design, the area or the selection has changed: on a copy of the
/// design beside the window (growing it over a large scan takes a while). The whole scan, or an
/// area still waiting for a click, has no marks.
pub(crate) fn mark_area(
    app: &SolveApp,
    area: &crate::scan_area::Area,
    kept: Option<&Value>,
    inputs: &[crate::selection::SelInput],
    marks: &mut AreaMarks,
) {
    mark_area_at(app, area, kept, inputs, 0, marks);
}

/// [`mark_area`] with the click in input `click`.
pub(crate) fn mark_area_at(
    app: &SolveApp,
    area: &crate::scan_area::Area,
    kept: Option<&Value>,
    inputs: &[crate::selection::SelInput],
    click: usize,
    marks: &mut AreaMarks,
) {
    let asked = area_params_at(app, area, kept, inputs, click).ok().filter(|p| p.as_object().is_some_and(|o| o.keys().any(|k| k != "body")));
    let Some(p) = asked else {
        *marks = AreaMarks::default();
        return;
    };
    let key = format!("{}|{p}|{}", app.session.revision, solidcraft_engine::cmd::scan::select::stamp(&app.session));
    if marks.key == key {
        return;
    }
    let found = Arc::new(std::sync::Mutex::new(None));
    *marks = AreaMarks { key, found: found.clone(), version: crate::dialogs_scan_surface::next_shade_version() };
    let body = match solidcraft_engine::cmd::scan::mesh_body_name(&app.session, p.get("body").and_then(Value::as_str), "scan.denoise") {
        Ok(body) => body,
        Err(e) => {
            if let Ok(mut f) = found.lock() {
                *f = Some(Err(e.to_string()));
            }
            return;
        }
    };
    let copy = app.session.scratch();
    // The scan's own accent: the scan clicked shows in the selection's, which the area must stand out on.
    let rgb = solidcraft_theme::Tokens::get().mesh_accent.to_array();
    let work = move || {
        let made = solidcraft_engine::cmd::scan::flatten::step_area(&copy, &p, &body, "scan.denoise").map_err(|e| e.to_string()).map(|chosen| {
            let shown = solidcraft_engine::cmd::scan::shown_mesh(&copy, &body);
            let (Some(chosen), Some((positions, triangles))) = (chosen, shown.as_ref().map(|m| (m.positions.as_slice(), m.triangles.as_slice())))
            else {
                return (0, crate::scan_dots::none());
            };
            let flags = chosen.flags();
            let count = chosen.count();
            // At most a few hundred thousand marks: every so many triangles of a vast area.
            let step = (count / 400_000).max(1);
            let mut dots = Vec::new();
            for t in flags.iter().enumerate().filter(|(_, on)| **on).map(|(t, _)| t).step_by(step) {
                let Some(tri) = triangles.get(t) else { continue };
                let m = tri.iter().filter_map(|v| positions.get(*v as usize)).fold(Vec3::ZERO, |a, p| a + *p) / 3.0;
                cloud_dot(&mut dots, &Dot { at: [m.x as f32, m.y as f32, m.z as f32], rgb: [rgb[0], rgb[1], rgb[2]], ..Dot::default() });
            }
            (count, Arc::new(dots))
        });
        if let Ok(mut f) = found.lock() {
            *f = Some(made);
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = std::thread::Builder::new().name("clean area".into()).spawn(work);
    }
    #[cfg(target_arch = "wasm32")]
    work();
}

/// The area's triangle count once found, or why it could not be.
pub(crate) fn area_count(marks: &AreaMarks) -> Option<Result<usize, String>> {
    let found = marks.found.lock().ok()?;
    found.as_ref().map(|r| r.as_ref().map(|(n, _)| *n).map_err(Clone::clone))
}

/// The area Denoise or Reduce Scan will work on, marked on the scan while its dialog is open.
pub(crate) fn gpu_area_marks(app: &SolveApp) -> Option<GpuCloud> {
    let marks = match app.dialog.as_ref().map(|d| &d.kind)? {
        Kind::ScanReduce(k) => &k.marks,
        Kind::ScanDenoise(k) => &k.marks,
        Kind::ScanRun(k) if matches!(k.id, "scan.remesh" | "scan.remove_and_fill") => &k.marks,
        _ => return None,
    };
    let dots = marks.found.lock().ok()?.as_ref()?.as_ref().ok()?.1.clone();
    Some(GpuCloud {
        id: AREA_CLOUD_ID,
        version: marks.version,
        dots,
        segments: crate::scan_dots::none(),
        triangles: crate::scan_dots::none(),
        style: CloudStyle { mode: ColorMode::Own, range: [0.0, 1.0], filters: Default::default(), point_size: 2.5 },
    })
}

/// What a clean tool is sent for its area beside `body`: the kept one when editing a step made on
/// an area, else as the row says. `Err` with what it waits for.
pub(crate) fn area_params(
    app: &SolveApp,
    area: &crate::scan_area::Area,
    kept: Option<&Value>,
    inputs: &[crate::selection::SelInput],
) -> Result<Value, String> {
    area_params_at(app, area, kept, inputs, 0)
}

/// [`area_params`] with the click in input `click`.
pub(crate) fn area_params_at(
    app: &SolveApp,
    area: &crate::scan_area::Area,
    kept: Option<&Value>,
    inputs: &[crate::selection::SelInput],
    click: usize,
) -> Result<Value, String> {
    if let Some(kept) = kept {
        return Ok(json!({ "area": kept }));
    }
    let clicked = match crate::selection::items(inputs, click).first() {
        Some(solidcraft_engine::Sel::Face { body, point, .. }) => Some((body.as_str(), *point)),
        _ => None,
    };
    area.step_params(app, clicked).ok_or_else(|| crate::scan_area::waiting(area, "ui.scan_clean_area_hint").to_owned())
}

/// The Reduce Scan dialog's rows.
pub fn reduce_rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut Reduce, inputs: &[crate::selection::SelInput]) -> bool {
    if k.scan.as_ref().is_none_or(|(revision, _)| *revision != app.session.revision) {
        let found = solidcraft_engine::cmd::scan::mesh_body_name(&app.session, None, "scan.reduce").map_err(|e| e.to_string()).and_then(|name| {
            let count = app.session.model.state().body(&name).and_then(|b| b.body.triangle_mesh()).map(|(_, t)| t.len()).ok_or("the scan is gone")?;
            Ok((name, count))
        });
        k.scan = Some((app.session.revision, found));
    }
    let tr = solidcraft_ui_text::tr;
    let ways = [tr("ui.scan_reduce_to_tolerance"), tr("ui.scan_reduce_to_share")];
    ui_kit::choice_row(ui, tr("ui.scan_reduce_to"), "scan_reduce_to", &mut k.to, &ways);
    if k.to == TO_TOLERANCE {
        let start = reduce_tolerance(app, k, 0.0);
        let mut value = reduce_tolerance(app, k, k.within);
        // The tool's own value, as every tool's Fit within is: Tolerance is the scan's alone.
        crate::scan_fidelity::fit_within_row(app, ui, &mut value);
        if !(value.is_finite() && value > 0.0) {
            value = start;
        }
        // Typed here it is the tool's own; left alone it follows the scan's tolerance.
        k.within = if (value - start).abs() > 1e-12 { value.min(100.0) } else { 0.0 };
        form_row(ui, tr("ui.scan_reduce_rim"), |ui| check(ui, &mut k.keep_rim));
        area_row(app, ui, "scan_reduce_area", &mut k.area, k.kept.as_ref());
        mark_area(app, &k.area, k.kept.as_ref(), inputs, &mut k.marks);
        if let Some(Err(why)) = area_count(&k.marks) {
            ui_kit::text(ui, &crate::dialogs::shown_error(&why), ui_kit::Text::Report("scan_reduce_area_error", true));
        }
        if let Some(Err(why)) = k.scan.as_ref().map(|(_, r)| r) {
            ui_kit::text(ui, &crate::dialogs::shown_error(why), ui_kit::Text::Report("scan_reduce_error", true));
        }
        ui_kit::text(ui, tr("ui.scan_reduce_within_hint"), ui_kit::Text::Hint("scan_reduce_hint"));
        return false;
    }
    let format = |v: f64| format!("{v:.0} %");
    form_row(ui, tr("ui.scan_reduce_keep"), |ui| {
        ui_kit::slider(ui, &mut k.percent, 1.0..=99.0, ui_kit::Slider { format, ..ui_kit::Slider::default() })
    });
    let limits = [tr("ui.scan_limit_none"), tr("ui.scan_fit_detail_set")];
    crate::dialogs_scan_surface::own_or_set(
        app,
        ui,
        "scan_reduce_limit",
        tr("ui.scan_reduce_limit"),
        limits,
        tr("ui.scan_reduce_most"),
        &mut k.max_error,
        0.05,
    );
    k.max_error = k.max_error.clamp(0.0, 100.0);
    form_row(ui, tr("ui.scan_reduce_rim"), |ui| check(ui, &mut k.keep_rim));
    area_row(app, ui, "scan_reduce_area", &mut k.area, k.kept.as_ref());
    mark_area(app, &k.area, k.kept.as_ref(), inputs, &mut k.marks);
    let whole = k.kept.is_none() && k.area.is_whole();
    if !whole {
        match area_count(&k.marks) {
            // The share is of the area's triangles.
            Some(Ok(count)) => {
                let kept = ((k.percent / 100.0) * count as f64).round() as usize;
                let note = solidcraft_ui_text::format("ui.scan_reduce_area_count", &[("now", &count.to_string()), ("kept", &kept.to_string())]);
                ui_kit::text(ui, &note, ui_kit::Text::Note("scan_reduce_count"));
            }
            Some(Err(why)) => {
                ui_kit::text(ui, &crate::dialogs::shown_error(&why), ui_kit::Text::Report("scan_reduce_area_error", true));
            }
            None if !k.marks.key.is_empty() => crate::scan_job::refining_note(ui, "scan_reduce_area_finding"),
            None => {}
        }
    }
    match k.scan.as_ref().map(|(_, r)| r) {
        // The count the share keeps, of the whole scan (an area's own is worked out on OK).
        Some(Ok((_, count))) if whole => {
            let kept = ((k.percent / 100.0) * *count as f64).round() as usize;
            let note = solidcraft_ui_text::format("ui.scan_reduce_count", &[("now", &count.to_string()), ("kept", &kept.to_string())]);
            ui_kit::text(ui, &note, ui_kit::Text::Note("scan_reduce_count"));
        }
        Some(Err(why)) => {
            ui_kit::text(ui, &crate::dialogs::shown_error(why), ui_kit::Text::Report("scan_reduce_error", true));
        }
        _ => {}
    }
    ui_kit::text(ui, tr("ui.scan_reduce_hint"), ui_kit::Text::Hint("scan_reduce_hint"));
    false
}

/// The tolerance Reduce Scan would hold to, in mm: `own` when one was typed, else a quarter of the
/// scan's tolerance.
fn reduce_tolerance(app: &SolveApp, k: &Reduce, own: f64) -> f64 {
    if own.is_finite() && own > 0.0 {
        return own;
    }
    let scan = k.scan.as_ref().and_then(|(_, r)| r.as_ref().ok()).map(|(name, _)| name.as_str());
    REDUCE_SHARE_OF_TOLERANCE * crate::scan_fidelity::of(app, scan)
}

/// What the status line says of a scan reduced to a tolerance, from the command's reply: the
/// triangles before and after, and how far the scan was measured to lie from the result.
pub(crate) fn reduced_note(app: &SolveApp, reply: &Value) -> Option<String> {
    let (within, farthest) = (reply.get("within")?.as_f64()?, reply.get("farthest")?.as_f64()?);
    let count = |key: &str| reply.get(key).and_then(Value::as_u64).map(|n| n.to_string());
    let (before, after) = (count("before")?, count("triangles")?);
    let len = |v: f64| crate::prefs::show_mm(app, v, 1);
    let (farthest_shown, within_shown) = (len(farthest), len(within));
    let mut with =
        vec![("before", before.as_str()), ("after", after.as_str()), ("farthest", farthest_shown.as_str()), ("within", within_shown.as_str())];
    if farthest <= within {
        return Some(solidcraft_ui_text::format("ui.scan_reduce_done", &with));
    }
    let share = format!("{:.1}", 100.0 * reply.get("share_within").and_then(Value::as_f64).unwrap_or(0.0));
    with.push(("share", share.as_str()));
    Some(solidcraft_ui_text::format("ui.scan_reduce_done_over", &with))
}

/// What OK runs: the scan reduced.
pub fn reduce_commands(app: &SolveApp, k: &Reduce, inputs: &[crate::selection::SelInput]) -> Result<Vec<(String, Value)>, String> {
    let (body, _) = k.scan.as_ref().ok_or("still reading the scan")?.1.as_ref().map_err(Clone::clone)?;
    let mut p = area_params(app, &k.area, k.kept.as_ref(), inputs)?;
    if p.get("body").is_none() {
        p["body"] = json!(body);
    }
    p["keep_rim"] = json!(k.keep_rim);
    if k.to == TO_TOLERANCE {
        p["within"] = json!(format!("{} mm", reduce_tolerance(app, k, k.within)));
        if let Some(floor) = k.floor {
            p["ratio"] = json!(floor);
        }
        return Ok(vec![("scan.reduce".into(), p)]);
    }
    p["ratio"] = json!((k.percent / 100.0).clamp(0.01, 0.99));
    if k.max_error > 0.0 {
        p["max_error"] = json!(format!("{} mm", k.max_error));
    }
    Ok(vec![("scan.reduce".into(), p)])
}

/// The clean tools that add a Scan Clean step (Clean Up one for each tool it runs), or write the
/// scan back with `in_place`.
pub(crate) fn is_clean_step(id: &str) -> bool {
    matches!(
        id,
        "scan.clean_up"
            | "scan.remove_markers"
            | "scan.remove_floating"
            | "scan.fill_holes"
            | "scan.reduce"
            | "scan.repair"
            | "scan.tidy_rim"
            | "scan.denoise"
            | "scan.remesh"
            | "scan.remove_and_fill"
    )
}

/// With the preference to clean scans in place (the way before), a clean tool's run from the
/// window writes the scan back into its Insert Mesh feature instead of adding a step.
pub(crate) fn in_place(app: &SolveApp, id: &str, params: &mut Value) {
    if app.preferences.scan_clean_in_place
        && is_clean_step(id)
        && let Some(p) = params.as_object_mut()
    {
        p.insert("in_place".into(), json!(true));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A box of `n` × `n` squares a side from `lo` to `hi`, as STL facets.
    fn box_facets(lo: [f64; 3], hi: [f64; 3], n: u32) -> String {
        let mut stl = String::new();
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for high in [false, true] {
                let at = |i: u32, j: u32| {
                    let mut c = lo;
                    if high {
                        c[axis] = hi[axis];
                    }
                    c[u] = lo[u] + (hi[u] - lo[u]) * f64::from(i) / f64::from(n);
                    c[v] = lo[v] + (hi[v] - lo[v]) * f64::from(j) / f64::from(n);
                    c
                };
                for i in 0..n {
                    for j in 0..n {
                        for tri in [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]] {
                            stl += "facet normal 0 0 0\nouter loop\n";
                            for [x, y, z] in tri {
                                stl += &format!("vertex {x} {y} {z}\n");
                            }
                            stl += "endloop\nendfacet\n";
                        }
                    }
                }
            }
        }
        stl
    }

    /// A block with a speck beside it: the dialog marks the speck's 12 triangles and OK takes
    /// them off.
    #[test]
    fn the_speck_is_marked_and_taken_off() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("specked.stl");
        let stl =
            format!("solid s\n{}{}endsolid s\n", box_facets([0.0; 3], [30.0, 20.0, 10.0], 12), box_facets([50.0, 0.0, 0.0], [51.0, 1.0, 1.0], 1));
        std::fs::write(&path, stl).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.start("scan.remove_floating");
        h.frames(2);
        let marks = gpu_marks(&h.app).expect("the speck marked");
        assert_eq!(marks.triangles.len(), 12 * crate::scan_dots::DOT_SIZE, "its 12 triangles painted");
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().map(|d| d.error.clone()));
        let state = h.app.session.model.state();
        let (positions, _) = state.bodies.iter().find(|b| b.body.is_mesh()).and_then(|b| b.body.triangle_mesh()).unwrap();
        assert!(positions.iter().all(|p| p.x <= 30.0), "the speck is gone");
    }

    /// Clean Up's OK honours the preference to clean scans in place, as the tools it runs do on
    /// their own: off (the default) taking the speck off adds a step; on, the scan is written
    /// back into its Insert Mesh with no step (controls audit 2026-12-10: Clean Up added steps
    /// either way).
    #[test]
    fn clean_up_cleans_in_place_with_the_preference() {
        for on in [false, true] {
            let mut h = crate::scenario::Harness::new();
            h.app.preferences.scan_clean_in_place = on;
            let path = h.dir.join("specked.stl");
            let stl =
                format!("solid s\n{}{}endsolid s\n", box_facets([0.0; 3], [30.0, 20.0, 10.0], 12), box_facets([50.0, 0.0, 0.0], [51.0, 1.0, 1.0], 1));
            std::fs::write(&path, stl).unwrap();
            h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
            let features = h.app.session.doc.features.len();
            h.app.start("scan.clean_up");
            h.settle();
            h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
            // Clean Up's OK works beside the window: wait for it to land, however busy the machine.
            let began = std::time::Instant::now();
            while h.app.dialog.is_some() && began.elapsed() < std::time::Duration::from_secs(120) {
                h.settle();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(
                h.app.dialog.is_none(),
                "in place {on}: {:?}, applying {}, computing {:?}, status {:?}, ok {:?}",
                h.app.dialog.as_ref().map(|d| d.error.clone()),
                h.app.applying.is_some(),
                h.app.computing_command(),
                h.app.status.as_ref().map(|s| s.0.clone()),
                crate::scenario::count_of("dialog:ok:enabled")
            );
            let state = h.app.session.model.state();
            let (positions, _) = state.bodies.iter().find(|b| b.body.is_mesh()).and_then(|b| b.body.triangle_mesh()).unwrap();
            assert!(positions.iter().all(|p| p.x <= 30.0), "in place {on}: the speck is gone");
            let added = h.app.session.doc.features.len() - features;
            assert_eq!(added, usize::from(!on), "in place {on}: a step for the speck only with the preference off");
        }
        // The preference's note names the two that missed it before.
        let note = solidcraft_ui_text::tr("prefs.scan_clean_in_place_note");
        for tool in ["cmd.scan_clean_up", "cmd.scan_remove_markers"] {
            assert!(note.contains(solidcraft_ui_text::tr(tool)), "{note}");
        }
    }

    /// A click on the speck keeps it: nothing is left to take off; a click on the block marks
    /// the block to go instead, and OK sends the point.
    #[test]
    fn a_click_turns_a_piece_over() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("specked.stl");
        let stl =
            format!("solid s\n{}{}endsolid s\n", box_facets([0.0; 3], [30.0, 20.0, 10.0], 12), box_facets([50.0, 0.0, 0.0], [51.0, 1.0, 1.0], 1));
        std::fs::write(&path, stl).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        let body = h.app.session.model.state().bodies.iter().find(|b| b.body.is_mesh()).map(|b| b.name.clone()).unwrap();
        h.app.start("scan.remove_floating");
        let click = |h: &mut crate::scenario::Harness, at: [f64; 3]| {
            let Some(d) = h.app.dialog.as_mut() else { panic!("open") };
            d.inputs[0].items.push(solidcraft_engine::Sel::Face { body: body.clone(), index: 0, point: Vec3::new(at[0], at[1], at[2]) });
            h.frames(2);
        };
        click(&mut h, [50.5, 0.5, 1.0]);
        let Some(Kind::ScanFloating(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("open") };
        assert!(super::commands(k).is_err(), "the speck is kept: nothing floats");
        click(&mut h, [15.0, 10.0, 10.0]);
        let Some(Kind::ScanFloating(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("open") };
        let cmds = super::commands(k).unwrap();
        assert_eq!(cmds[0].1["keep"].as_array().map(Vec::len), Some(1), "{}", cmds[0].1);
        assert_eq!(cmds[0].1["remove"].as_array().map(Vec::len), Some(1), "{}", cmds[0].1);
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        let state = h.app.session.model.state();
        let (positions, _) = state.bodies.iter().find(|b| b.body.is_mesh()).and_then(|b| b.body.triangle_mesh()).unwrap();
        assert!(positions.iter().all(|p| p.x >= 50.0), "only the speck is left");
    }

    /// Taking the speck off is computed beside the window, as a feature's OK is: a real scan's
    /// millions of triangles took a minute on the window thread. The dialog stays, saying it is
    /// computing, nothing changes until the result is in, and then it is applied.
    #[test]
    fn taking_the_speck_off_is_computed_beside_the_window() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("specked.stl");
        let stl =
            format!("solid s\n{}{}endsolid s\n", box_facets([0.0; 3], [30.0, 20.0, 10.0], 12), box_facets([50.0, 0.0, 0.0], [51.0, 1.0, 1.0], 1));
        std::fs::write(&path, stl).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.apply_off_thread = Some(std::time::Duration::ZERO);
        let (finish, gate) = std::sync::mpsc::channel();
        h.app.apply_gate = Some(std::sync::Arc::new(std::sync::Mutex::new(gate)));
        h.app.start("scan.remove_floating");
        h.frames(2);
        let before = h.app.session.doc.clone();
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        assert!(h.app.applying.is_some(), "computing beside the window");
        h.frames(2);
        assert!(std::sync::Arc::ptr_eq(&before, &h.app.session.doc) && h.app.dialog.is_some(), "nothing applied while it computes");
        finish.send(()).unwrap();
        for _ in 0..500 {
            if h.app.applying.is_none() {
                break;
            }
            h.frames(1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.frames(1);
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().map(|d| d.error.clone()));
        let state = h.app.session.model.state();
        let (positions, _) = state.bodies.iter().find(|b| b.body.is_mesh()).and_then(|b| b.body.triangle_mesh()).unwrap();
        assert!(positions.iter().all(|p| p.x <= 30.0), "the speck is gone");
        // One undo step, as on the window thread.
        h.app.run("edit.undo", json!({})).unwrap();
        assert!(std::sync::Arc::ptr_eq(&before, &h.app.session.doc));
    }

    /// A plate with a square hole: the dialog finds the hole, and OK closes it.
    #[test]
    fn the_hole_is_found_and_closed() {
        let mut h = crate::scenario::Harness::new();
        let mut stl = String::from("solid p\n");
        for y in 0..10 {
            for x in 0..10 {
                if (4..=5).contains(&x) && (4..=5).contains(&y) {
                    continue;
                }
                let p = |i: i32, j: i32| [x + i, y + j, 0];
                for tri in [[p(0, 0), p(1, 0), p(1, 1)], [p(0, 0), p(1, 1), p(0, 1)]] {
                    stl += "facet normal 0 0 0\nouter loop\n";
                    for [a, b, c] in tri {
                        stl += &format!("vertex {a} {b} {c}\n");
                    }
                    stl += "endloop\nendfacet\n";
                }
            }
        }
        let path = h.dir.join("plate.stl");
        std::fs::write(&path, stl + "endsolid p\n").unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.start("scan.fill_holes");
        h.frames(2);
        let Some(Kind::ScanHoles(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the Fill Holes dialog") };
        let Some(Ok((_, outlines, _))) = k.found.as_ref().map(|f| &f.result) else { panic!("holes found") };
        assert_eq!(outlines.iter().filter(|o| !o.rim).map(|o| o.edges).collect::<Vec<_>>(), vec![8], "the hole, not the rim");
        assert!(outlines.iter().any(|o| o.rim), "the rim is outlined too");
        let outlines = outlines.clone();
        let hole = outlines.iter().position(|o| !o.rim).unwrap();
        // The size limit starts at the hole's size (a 2 mm square: 2.83 across), so it is ticked
        // and sent by a point of its own; a smaller limit ticks nothing.
        assert!((k.largest - 8f64.sqrt()).abs() < 1e-6, "{}", k.largest);
        let by_size = super::holes_commands(k).unwrap();
        assert_eq!(by_size[0].1["at"].as_array().map(Vec::len), Some(1), "{}", by_size[0].1);
        let Some(Kind::ScanHoles(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) else { panic!("open") };
        k.largest = 2.0;
        assert!(super::holes_commands(k).is_err(), "a 2 mm limit leaves the hole");
        k.largest = 3.0;
        // Unticked by a click, nothing is closed; ticked again, it is closed by its point.
        let Some(Kind::ScanHoles(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) else { panic!("open") };
        k.turn(&outlines, hole);
        assert!(super::holes_commands(k).is_err(), "nothing ticked");
        k.turn(&outlines, hole);
        let cmds = super::holes_commands(k).unwrap();
        assert_eq!(cmds[0].1["at"].as_array().map(Vec::len), Some(1), "{}", cmds[0].1);
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().map(|d| d.error.clone()));
        let state = h.app.session.model.state();
        let (_, triangles) = state.bodies.iter().find(|b| b.body.is_mesh()).and_then(|b| b.body.triangle_mesh()).unwrap();
        assert!(triangles.len() > 192, "patched: {}", triangles.len());
    }

    /// A finely cut block reduced to a tenth through the dialog keeps its shape.
    #[test]
    fn the_dialog_reduces_a_block() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("block.stl");
        std::fs::write(&path, format!("solid b\n{}endsolid b\n", box_facets([0.0; 3], [30.0, 20.0, 10.0], 12))).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.start("scan.reduce");
        h.frames(2);
        // It opens on a distance to fit within: a quarter of the scan's tolerance (0.1 mm for a
        // scan with none kept), or the one typed. It is the tool's own value, so its row is the
        // shared Fit within, and the word tolerance is left for the scan's own.
        assert!(crate::scenario::rect_of("dialog:row:Fit within").is_some(), "the distance");
        for old in ["Stay within", "To a tolerance", "Tolerance"] {
            assert!(h.widget(old).is_none(), "no {old}");
        }
        assert!(h.widget("To a distance").is_some(), "the way");
        assert!(crate::scenario::rect_of("dialog:row:Keep").is_none(), "no share while to a tolerance");
        let Some(d) = h.app.dialog.as_ref() else { panic!("open") };
        let Kind::ScanReduce(k) = &d.kind else { panic!("the Reduce Scan dialog") };
        let own = super::reduce_tolerance(&h.app, k, 0.0);
        let scans = crate::scan_fidelity::of(&h.app, k.scan.as_ref().and_then(|(_, r)| r.as_ref().ok()).map(|(name, _)| name.as_str()));
        assert!((own - 0.25 * scans).abs() < 1e-12 && own > 0.0, "{own} of {scans}");
        let cmds = super::reduce_commands(&h.app, k, &d.inputs).unwrap();
        assert_eq!(cmds[0].1["within"], json!(format!("{own} mm")), "{}", cmds[0].1);
        assert!(cmds[0].1.get("ratio").is_none() && cmds[0].1.get("max_error").is_none(), "{}", cmds[0].1);
        let reply = h.app.run("scan.reduce", cmds[0].1.clone()).unwrap();
        assert!(reply["farthest"].as_f64().unwrap() <= own && reply["triangles"].as_u64().unwrap() < 1728, "{reply}");
        let said = super::reduced_note(&h.app, &reply).unwrap();
        assert!(said.starts_with("1728 triangles now ") && said.contains("farthest"), "{said}");
        assert_eq!(h.app.status.as_ref().map(|(text, _, error)| (text.as_str(), *error)), Some((said.as_str(), false)), "said on the status line");
        h.app.run("edit.undo", json!({})).unwrap();
        // To a share is as it was. No error limit is a choice, not a 0 typed: the length shows
        // only once a limit is set.
        if let Some(Kind::ScanReduce(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
            k.to = super::TO_SHARE;
        }
        h.frames(2);
        assert!(crate::scenario::rect_of("dialog:row:Fit within").is_none(), "no distance while to a share");
        assert!(crate::scenario::rect_of("dialog:row:Error limit").is_some(), "the choice");
        assert!(crate::scenario::rect_of("dialog:row:Most error").is_none(), "no length while None");
        if let Some(Kind::ScanReduce(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
            k.max_error = 0.05;
        }
        h.frames(2);
        assert!(crate::scenario::rect_of("dialog:row:Most error").is_some(), "the length once Set");
        if let Some(Kind::ScanReduce(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
            k.max_error = 0.0;
            k.percent = 10.0;
        }
        h.frames(1);
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().map(|d| d.error.clone()));
        let state = h.app.session.model.state();
        let (positions, triangles) = state.bodies.iter().find(|b| b.body.is_mesh()).and_then(|b| b.body.triangle_mesh()).unwrap();
        assert!(triangles.len() <= 173, "a tenth of 1728: {}", triangles.len());
        assert!(positions.iter().all(|p| p.x >= -1e-4 && p.x <= 30.0 + 1e-4 && p.z <= 10.0 + 1e-4), "the block's shape");
    }
}
