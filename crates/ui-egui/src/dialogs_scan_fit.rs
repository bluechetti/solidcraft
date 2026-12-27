//! Fit Shape (`scan.fit_plane`, `_cylinder`, `_sphere`, `_cone`, `_torus`): one dialog for all five.
//! Click the scan where the shape is; the region the shape was fitted to is painted on the scan,
//! and the dialog says the shape's size and how closely it fits. The region grows as far as the
//! scan lies within the Tolerance (the scan's own, shared with the other scan tools; a change is
//! kept for the scan by OK). The Area can instead be the scan round the click within a radius, or
//! what is selected on the scan (Select on Scan: brush, lasso, region), fitted as it is with no
//! click; the dialog opens on that when part of a scan is selected first. OK keeps the shape as a face trimmed to the painted region (the
//! default), as a construction plane, axis or point, or both. The shape can be changed without
//! clicking again. On a large scan the fit is worked out beside the window, the last one staying
//! painted until the new one arrives.

use cad_geom::det::DetMath as _;
use std::sync::Arc;

use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_engine::Sel;
use solidcraft_engine::cmd::scan::fitting::{Kind as Shape, Shape as Fitted};
use solidcraft_engine::cmd::scan::{FitPreview, fit_preview_of};
use solidcraft_engine::geom::prelude::*;
use solidcraft_viewport_gpu::view::{CloudStyle, ColorMode, GpuCloud};

use crate::SolveApp;
use crate::dialogs::{Kind, form_row};
use crate::scan_job;
use crate::selection::{FACES, SelInput, items};
use crate::ui_kit::{self, choice_row};

/// The painted region's id among the clouds the viewport draws.
const CLOUD_ID: u128 = crate::scan_overlay::Overlay::Fit.id();

/// The commands, in the dialog's order of shapes.
pub const COMMANDS: [&str; 5] = ["scan.fit_plane", "scan.fit_cylinder", "scan.fit_sphere", "scan.fit_cone", "scan.fit_torus"];
const SHAPES: [Shape; 5] = [Shape::Plane, Shape::Cylinder, Shape::Sphere, Shape::Cone, Shape::Torus];

/// The ways of the Area row Fit Shape offers (it has no whole piece): the region grown from the
/// click as far as the scan is that shape within the tolerance, the scan round the click within a
/// radius, or what is selected on the scan. Its growing is not Select's region angle, as the
/// others' Grow from the click is, so it keeps its own name (As far as the shape fits).
pub const AREA_WAYS: [usize; 3] = [crate::scan_area::GROW, crate::scan_area::ROUND, crate::scan_area::SELECTED];

/// The radius Round the click starts at, mm.
const RADIUS: f64 = 10.0;

/// The words of the fit's refusal when the area round the click is no shape of the kind
/// (`solidcraft_scan::fit::FitError::NoFit`).
const NOT_THAT_SHAPE: &str = "the scan there is not that shape";

/// A round area whose fit lies off the shape by more than this many tolerances on average is said
/// to hold more than the shape.
const POOR_ROUND: f64 = 3.0;

/// With values typed over a fit, the region is coloured as a deviation map whose scale ends this
/// many tolerances off the shape.
const DEVIATION_REACH: f64 = 5.0;

/// What OK keeps.
pub const KEEP_FACE: usize = 0;
pub const KEEP_CONSTRUCTION: usize = 1;
pub const KEEP_BOTH: usize = 2;

/// The painted triangles' version, one count for every thread: the preview is made on a worker thread (`scan_job::spawn`), and a count kept by
/// each thread gave the same version twice, so the view kept the first colours it was given
/// (the renderer uploads a cloud again only for a new version; found by the Air session in Scan
/// Run's preview, 2026-11-30).
static VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The Fit Shape dialog's values (the click on the scan is its selection input).
#[derive(Clone, Debug, Default)]
pub struct FitShape {
    /// The shape fitted (index into [`COMMANDS`]).
    pub shape: usize,
    /// What OK keeps: [`KEEP_FACE`], [`KEEP_CONSTRUCTION`] or [`KEEP_BOTH`].
    pub keep: usize,
    /// Where the shape is fitted, one of [`AREA_WAYS`], and the radius Round the click goes to.
    pub area: crate::scan_area::Area,
    /// The tolerance changed here, mm (0: the scan's).
    pub tolerance: f64,
    /// A changed tolerance OK keeps for the scan.
    keep_tolerance: Option<(String, f64)>,
    /// Keep for this scan ticked: OK keeps a changed tolerance for every tool (else it is this tool's).
    keep_for_scan: bool,
    /// The tolerance in force, mm.
    within: f64,
    /// Values typed over the fit, kept while the rest is fitted again (`hold`).
    held: Held,
    /// What `held` was typed over: the fit asked and its shape. A new click, area or shape starts
    /// a fit with nothing held.
    held_for: String,
    shown: Option<Box<Shown>>,
    pending: Option<Arc<scan_job::Job<String, Result<Painted, String>>>>,
}

/// Values typed over a fit (as `scan.fit_*`'s `hold` takes them), in millimetres and radians.
#[derive(Clone, Debug, Default, PartialEq)]
struct Held {
    axis: Option<Vec3>,
    radius: Option<f64>,
    half_angle: Option<f64>,
    major: Option<f64>,
    minor: Option<f64>,
    /// The direction as typed, while it is typed or when it is no direction.
    axis_text: Option<String>,
}

impl Held {
    fn any(&self) -> bool {
        self.axis.is_some() || self.radius.is_some() || self.half_angle.is_some() || self.major.is_some() || self.minor.is_some()
    }

    /// As `scan.fit_*`'s `hold`.
    fn json(&self) -> Value {
        let mut h = json!({});
        if let Some(a) = self.axis {
            h["axis"] = json!([a.x, a.y, a.z]);
        }
        for (key, v) in [("radius", self.radius), ("major", self.major), ("minor", self.minor)] {
            if let Some(v) = v {
                h[key] = json!(format!("{v} mm"));
            }
        }
        if let Some(a) = self.half_angle {
            h["half_angle"] = json!(format!("{} deg", a.to_degrees()));
        }
        h
    }
}

/// A direction typed as three numbers ("0, 0, 1"), not zero.
fn typed_direction(text: &str) -> Option<Vec3> {
    let n: Vec<f64> = text.split([',', ';', ' ']).filter(|t| !t.trim().is_empty()).map(|t| t.trim().parse::<f64>().ok()).collect::<Option<_>>()?;
    let [x, y, z] = n[..] else { return None };
    // Made unit length by the fit (`hold`); here only refused when it is no direction at all.
    ([x, y, z].iter().all(|c| c.is_finite()) && [x, y, z].iter().any(|c| *c != 0.0)).then(|| Vec3::new(x, y, z))
}

#[derive(Clone, Debug)]
struct Shown {
    key: String,
    /// What the fit was asked (as `scan.fit_*` takes it), for OK to ask the same.
    params: Value,
    result: Result<Painted, String>,
}

#[derive(Clone, Debug)]
struct Painted {
    found: FitPreview,
    version: u64,
    triangles: Arc<Vec<u8>>,
}

pub fn start(app: &SolveApp, id: &str) -> Option<(Kind, Vec<SelInput>)> {
    let shape = COMMANDS.iter().position(|c| *c == id)?;
    let mut input = SelInput::new("Point", FACES, false);
    // A point picked on a scan before the button keeps working, as the command takes it.
    if let Some(pick) = app.session.selection.iter().rev().find(|s| matches!(s, Sel::Face { body, .. } if is_scan(app, body))) {
        input.items.push(pick.clone());
    }
    // Part of a scan selected first, and no point: that part is fitted.
    let selected = solidcraft_engine::cmd::scan::select::selected(&app.session).is_some_and(|k| k.count > 0);
    let way = if selected && input.items.is_empty() { crate::scan_area::SELECTED } else { crate::scan_area::GROW };
    let area = crate::scan_area::Area { way, radius: RADIUS, whole: false };
    Some((Kind::ScanFit(FitShape { shape, area, ..FitShape::default() }), vec![input]))
}

fn is_scan(app: &SolveApp, body: &str) -> bool {
    app.session.model.state().body(body).is_some_and(|b| b.body.is_mesh())
}

fn tr(id: &'static str) -> &'static str {
    solidcraft_ui_text::tr(id)
}

/// The click on the scan: its scan and the point.
fn picked(app: &SolveApp, inputs: &[SelInput]) -> Option<(String, Vec3)> {
    items(inputs, 0).iter().find_map(|s| match s {
        Sel::Face { body, point, .. } if is_scan(app, body) => Some((body.clone(), *point)),
        _ => None,
    })
}

/// What the fit is asked, as `scan.fit_*` takes it: the click (and the radius round it), or what is
/// selected on the scan. `None` until there is a click, or with nothing selected.
fn params(app: &SolveApp, k: &mut FitShape, inputs: &[SelInput]) -> Option<Value> {
    let mut p = asked(app, k, inputs)?;
    let typed_over = format!("{p}|{}", k.shape);
    if k.held_for != typed_over {
        k.held = Held::default();
        k.held_for = typed_over;
    }
    if k.held.any() {
        p["hold"] = k.held.json();
    }
    Some(p)
}

/// The fit asked, with nothing typed over it.
fn asked(app: &SolveApp, k: &FitShape, inputs: &[SelInput]) -> Option<Value> {
    let mut p = if k.area.way == crate::scan_area::SELECTED {
        let sel = solidcraft_engine::cmd::scan::select::selected(&app.session).filter(|s| s.count > 0)?;
        json!({"body": sel.scan})
    } else {
        let (body, point) = picked(app, inputs)?;
        let mut p = json!({"body": body, "point": [point.x, point.y, point.z]});
        // Grown from the click by the shape alone (no `grow`: that is Select's region angle).
        if k.area.way == crate::scan_area::ROUND {
            p["radius"] = json!(k.area.radius.max(1e-3));
        }
        p
    };
    // In millimetres, as OK sends it: a bare number is read in the design's units, so in an inch
    // design the preview fitted at 25.4 times the tolerance OK keeps.
    p["tolerance"] = json!(format!("{} mm", k.within));
    Some(p)
}

fn compute(
    s: &solidcraft_engine::Session,
    p: &Value,
    shape: Shape,
    rgb: [u8; 3],
    colours: Option<(crate::scan_deviation::Colours, f64)>,
) -> Result<Painted, String> {
    let found = fit_preview_of(s, p, shape).map_err(|e| e.to_string())?;
    // Let go while it fitted (a newer edit took its place): painting it would go nowhere.
    if scan_job::superseded() {
        return Err(String::new());
    }
    let mut out = Vec::new();
    match colours {
        // Values typed over the fit: the region by how far it lies off the shape they make.
        Some((colours, tolerance)) => crate::scan_dots::paint_corners(
            &mut out,
            found.region.iter().enumerate().map(|(i, &corners)| {
                let s = found.scale(i, tolerance, DEVIATION_REACH * tolerance).unwrap_or(0.0);
                (corners, s as f32, crate::scan_deviation::colour(colours, s))
            }),
        ),
        None => crate::scan_dots::paint_corners(&mut out, found.region.iter().map(|&corners| (corners, 0.0, rgb))),
    }
    let version = VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    Ok(Painted { found, version, triangles: Arc::new(out) })
}

/// Fit again when the click, the shape or the design has changed.
fn look(app: &SolveApp, k: &mut FitShape, inputs: &[SelInput]) {
    let Some(p) = params(app, k, inputs) else {
        k.shown = None;
        k.pending = None;
        return;
    };
    let shape = SHAPES[k.shape.min(SHAPES.len() - 1)];
    // The selection is not in the design's revision: its stamp stands for it.
    let key = format!("{p}|{shape:?}|{}|{}", app.session.revision, solidcraft_engine::cmd::scan::select::stamp(&app.session));
    if k.shown.as_ref().is_some_and(|s| s.key == key) {
        k.pending = None;
        return;
    }
    // The colours are read here: the theme is the window thread's.
    let rgb = solidcraft_theme::Tokens::get().analysis.draft[1].map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8);
    let colours = k.held.any().then(|| (crate::scan_deviation::colours(), k.within.max(1e-6)));
    if scan_job::beside_window(app) {
        if let Some(job) = k.pending.clone() {
            match job.poll() {
                scan_job::Poll::Working if job.key == key => return,
                scan_job::Poll::Done(result) if job.key == key => {
                    k.pending = None;
                    k.shown = Some(Box::new(Shown { key, params: p, result }));
                    return;
                }
                _ => k.pending = None,
            }
        }
        let given = p.clone();
        if let Some(job) = scan_job::spawn(app, key.clone(), move |s| compute(s, &given, shape, rgb, colours)) {
            k.pending = Some(Arc::new(job));
            return;
        }
    }
    let result = compute(&app.session, &p, shape, rgb, colours);
    k.shown = Some(Box::new(Shown { key, params: p, result }));
}

/// A direction as three short numbers.
fn direction(v: Vec3) -> String {
    format!("{:.3}, {:.3}, {:.3}", v.x, v.y, v.z)
}

/// The dialog's rows (after the click).
pub fn rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut FitShape, inputs: &[SelInput]) -> bool {
    let shapes =
        [tr("ui.scan_split_plane"), tr("ui.scan_split_cylinder"), tr("ui.scan_split_sphere"), tr("ui.scan_split_cone"), tr("ui.scan_split_torus")];
    choice_row(ui, solidcraft_ui_text::tr_label("Shape"), "scan_fit_shape", &mut k.shape, &shapes);
    crate::scan_area::row_of(app, ui, "scan_fit_shape_area", &mut k.area, &AREA_WAYS, "ui.scan_fit_area_shape");
    let scan = k.area.scan(app, picked(app, inputs).as_ref().map(|(body, _)| body.as_str()));
    let t = crate::scan_fidelity::row(app, ui, scan.as_deref(), &mut k.tolerance, &mut k.keep_for_scan);
    (k.within, k.keep_tolerance) = (t.mm, t.keep);
    let keeps = [tr("ui.scan_fit_keep_face"), tr("ui.scan_fit_keep_construction"), tr("ui.scan_fit_keep_both")];
    choice_row(ui, tr("ui.scan_fit_keep"), "scan_fit_keep", &mut k.keep, &keeps);
    look(app, k, inputs);
    let len = |v: f64| crate::prefs::show_mm(app, v, 1);
    let row = |ui: &mut egui::Ui, label: &str, text: &str| form_row(ui, label, |ui| ui_kit::text(ui, text, ui_kit::Text::Cell));
    let label = solidcraft_ui_text::tr_label;
    match k.shown.as_ref().map(|s| &s.result) {
        None if k.area.way == crate::scan_area::SELECTED => {
            ui_kit::text(ui, tr("ui.scan_area_select_first"), ui_kit::Text::Hint("scan_fit_click"));
        }
        None => {
            ui_kit::text(ui, tr("ui.scan_fit_click"), ui_kit::Text::Hint("scan_fit_click"));
        }
        Some(Err(why)) => {
            ui_kit::text(ui, &crate::dialogs::shown_error(why), ui_kit::Text::Report("scan_fit_error", true));
            // Grown within the tolerance, the area was too small to be a shape: on a real wall
            // that is often a tolerance below how far the scan strays off any plane, not the
            // wrong place (Scan2's wall: refused at 0.1 mm, fitted at 0.3 mm).
            if why.contains(NOT_THAT_SHAPE) && k.area.way == crate::scan_area::GROW {
                let more = solidcraft_ui_text::format("ui.scan_fit_raise_tolerance", &[("tolerance", &crate::prefs::show_mm(app, k.within, 1))]);
                ui_kit::text(ui, &more, ui_kit::Text::Hint("scan_fit_raise_tolerance"));
            }
        }
        Some(Ok(p)) => {
            let f = p.found.fitted.clone();
            let (units, decimals) = (app.session.doc.units.clone(), app.preferences.length_decimals);
            let held = &mut k.held;
            // A length the fit found, in a field: typed over, it is held and the rest fitted again.
            let length = |ui: &mut egui::Ui, name: &str, held: &mut Option<f64>, found: f64, times: f64| {
                let mut v = held.unwrap_or(found) * times;
                let changed = form_row(ui, name, |ui| ui_kit::length_field(ui, &mut v, &units, decimals)).changed();
                if changed && v > 0.0 && v.is_finite() {
                    *held = Some(v / times);
                }
            };
            let direction_field = |ui: &mut egui::Ui, held: &mut Held, found: Vec3| {
                let mut text = held.axis_text.clone().unwrap_or_else(|| direction(held.axis.unwrap_or(found)));
                let typed = typed_direction(&text);
                let (_, response) = form_row(ui, label("Direction"), |ui| ui_kit::checked_field(ui, &mut text, "0, 0, 1", typed.is_none()));
                if response.changed() {
                    if let Some(a) = typed_direction(&text) {
                        held.axis = Some(a);
                    }
                    held.axis_text = Some(text);
                } else if !response.has_focus() && typed.is_some() {
                    held.axis_text = None;
                }
            };
            let makes = match f.shape {
                Fitted::Plane { normal, .. } => {
                    direction_field(ui, held, normal);
                    "ui.scan_fit_makes_plane"
                }
                Fitted::Cylinder { axis, radius, .. } => {
                    length(ui, label("Diameter"), &mut held.radius, radius, 2.0);
                    row(ui, label("Length"), &len(2.0 * f.half_length));
                    direction_field(ui, held, axis);
                    "ui.scan_fit_makes_axis"
                }
                Fitted::Sphere { radius, .. } => {
                    length(ui, label("Diameter"), &mut held.radius, radius, 2.0);
                    "ui.scan_fit_makes_point"
                }
                Fitted::Cone { axis, half_angle, .. } => {
                    let mut degrees = held.half_angle.unwrap_or(half_angle).to_degrees();
                    if form_row(ui, tr("ui.scan_fit_half_angle"), |ui| ui_kit::angle_field(ui, &mut degrees)).changed()
                        && degrees > 0.0
                        && degrees < 90.0
                    {
                        held.half_angle = Some(degrees.to_radians());
                    }
                    direction_field(ui, held, axis);
                    "ui.scan_fit_makes_axis"
                }
                Fitted::Torus { axis, major, minor, .. } => {
                    length(ui, label("Radius"), &mut held.major, major, 1.0);
                    length(ui, tr("ui.scan_fit_tube"), &mut held.minor, minor, 1.0);
                    direction_field(ui, held, axis);
                    "ui.scan_fit_makes_axis"
                }
            };
            row(ui, label("Area"), &crate::prefs::show_mm(app, f.area, 2));
            // How far the scan lies off the shape: on average and at worst, a row each (one row
            // holding both was cut off in every language).
            row(ui, tr("ui.scan_fit_average"), &len(f.rms));
            row(ui, tr("ui.scan_fit_worst"), &len(f.max));
            // A round taken in as it is, lying well off the shape on average: it crossed onto the
            // faces beside the one meant (a radius wider than a hole), and the shape is a guess.
            if k.area.way == crate::scan_area::ROUND && f.rms > POOR_ROUND * k.within {
                ui_kit::text(ui, tr("ui.scan_fit_round_poor"), ui_kit::Text::Report("scan_fit_round_poor", true));
            }
            let makes = if k.keep == KEEP_CONSTRUCTION { tr(makes) } else { tr("ui.scan_fit_makes_face") };
            ui_kit::text(ui, makes, ui_kit::Text::Hint("scan_fit_makes"));
        }
    }
    // Typed values stay while the rest is fitted again; this lets the fit find them all again.
    if k.held.any() || k.held.axis_text.is_some() {
        ui_kit::text(ui, tr("ui.scan_fit_typed_kept"), ui_kit::Text::Hint("scan_fit_typed_kept"));
        if ui_kit::row(ui, "", |ui| ui_kit::button(ui, tr("ui.scan_fit_again"), ui_kit::Button::Normal)).clicked() {
            k.held = Held::default();
        }
    }
    if k.pending.is_some() {
        scan_job::refining_note(ui, "scan_fit_refining");
    }
    false
}

/// What OK runs: the shape kept where it was fitted.
pub fn commands(k: &FitShape, _inputs: &[SelInput]) -> Result<Vec<(String, Value)>, String> {
    let shown = k.shown.as_ref().ok_or_else(|| tr("ui.scan_fit_click").to_owned())?;
    shown.result.as_ref().map_err(Clone::clone)?;
    let make = match k.keep {
        KEEP_FACE => "face",
        KEEP_BOTH => "both",
        _ => "construction",
    };
    // As the fit shown was asked: the click (and radius), or what is selected on the scan now.
    let mut fit = shown.params.clone();
    fit["tolerance"] = json!(format!("{} mm", k.within));
    fit["make"] = json!(make);
    let mut out: Vec<(String, Value)> = crate::scan_fidelity::keep(k.keep_tolerance.as_ref()).into_iter().collect();
    out.push((COMMANDS[k.shape.min(COMMANDS.len() - 1)].into(), fit));
    Ok(out)
}

/// The fitted region painted on the scan while the dialog is open.
/// The shape fitted, drawn over the scan while the dialog is open, so what OK keeps is seen before
/// it is kept: a plane as an outline over the area with its normal, a cylinder or cone as its axis
/// and end rings, a sphere as three great circles, a torus as its middle circle and tube rings.
pub(crate) fn draw(app: &SolveApp, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    let Some(Kind::ScanFit(k)) = app.dialog.as_ref().map(|d| &d.kind) else { return };
    let Some(Ok(painted)) = k.shown.as_ref().map(|s| &s.result) else { return };
    let line = solidcraft_theme::srgb(solidcraft_theme::Tokens::get().analysis.draft[1]);
    let stroke = egui::Stroke::new(2.0, line);
    let fitted = &painted.found.fitted;
    let polyline = |points: &[Vec3]| {
        for w in points.windows(2) {
            if let (Some(a), Some(b)) = (proj.to_screen(w[0]), proj.to_screen(w[1])) {
                painter.line_segment([a, b], stroke);
            }
        }
    };
    let ring = |centre: Vec3, axis: Vec3, radius: f64| -> Vec<Vec3> {
        let u = axis.any_perp().normalized().unwrap_or(Vec3::X);
        let v = axis.cross(u);
        (0..=48).map(|i| f64::from(i) * std::f64::consts::TAU / 48.0).map(|t| centre + (u * t.det_cos() + v * t.det_sin()) * radius).collect()
    };
    let corners: Vec<Vec3> = painted.found.region.iter().flatten().copied().collect();
    match fitted.shape {
        Fitted::Plane { normal, .. } => {
            // The area's extent in the plane, round its middle.
            let u = normal.any_perp().normalized().unwrap_or(Vec3::X);
            let v = normal.cross(u);
            let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for c in &corners {
                let d = *c - fitted.middle;
                for (i, a) in [d.dot(u), d.dot(v)].into_iter().enumerate() {
                    lo[i] = lo[i].min(a);
                    hi[i] = hi[i].max(a);
                }
            }
            if lo[0].is_finite() {
                let at = |a: f64, b: f64| fitted.middle + u * a + v * b;
                polyline(&[at(lo[0], lo[1]), at(hi[0], lo[1]), at(hi[0], hi[1]), at(lo[0], hi[1]), at(lo[0], lo[1])]);
                let reach = 0.25 * (hi[0] - lo[0]).max(hi[1] - lo[1]);
                polyline(&[fitted.middle, fitted.middle + normal * reach]);
            }
        }
        Fitted::Cylinder { axis, radius, .. } => {
            let (a, b) = (fitted.middle - axis * fitted.half_length, fitted.middle + axis * fitted.half_length);
            // The middle sits on the wall: the axis is a radius in from it.
            let centre = |p: Vec3| match fitted.shape {
                Fitted::Cylinder { point, .. } => point + axis * (p - point).dot(axis),
                _ => p,
            };
            polyline(&[centre(a), centre(b)]);
            polyline(&ring(centre(a), axis, radius));
            polyline(&ring(centre(b), axis, radius));
        }
        Fitted::Cone { apex, axis, half_angle } => {
            let along = (fitted.middle - apex).dot(axis);
            let (s0, s1) = ((along - fitted.half_length).max(0.0), along + fitted.half_length);
            polyline(&[apex + axis * s0, apex + axis * s1]);
            for s in [s0, s1] {
                polyline(&ring(apex + axis * s, axis, s * half_angle.det_tan()));
            }
        }
        Fitted::Sphere { center, radius } => {
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                polyline(&ring(center, axis, radius));
            }
        }
        Fitted::Torus { center, axis, major, minor } => {
            polyline(&ring(center, axis, major));
            let u = axis.any_perp().normalized().unwrap_or(Vec3::X);
            let v = axis.cross(u);
            for k in 0..4 {
                let t = f64::from(k) * std::f64::consts::FRAC_PI_2;
                let out = u * t.det_cos() + v * t.det_sin();
                let tube_axis = axis.cross(out);
                polyline(&ring(center + out * major, tube_axis, minor));
            }
        }
    }
}

pub(crate) fn gpu_marks(app: &SolveApp) -> Option<GpuCloud> {
    let Some(Kind::ScanFit(k)) = app.dialog.as_ref().map(|d| &d.kind) else { return None };
    let p = k.shown.as_ref()?.result.as_ref().ok()?;
    Some(GpuCloud {
        id: CLOUD_ID,
        version: p.version,
        dots: crate::scan_dots::none(),
        segments: crate::scan_dots::none(),
        triangles: p.triangles.clone(),
        style: CloudStyle { mode: ColorMode::Own, range: [0.0, 1.0], filters: Default::default(), point_size: 3.0 },
    })
}

#[cfg(test)]
mod tests {
    use cad_geom::det::DetMath as _;
    use cad_values::Vec3;
    use serde_json::{Value, json};
    use solidcraft_engine::Sel;

    use crate::dialogs::Kind;

    /// A tube of radius `r` along Z, 24 mm long, open at its ends, inserted as a scan: its name.
    fn tube(h: &mut crate::scenario::Harness, r: f64) -> String {
        let path = h.dir.join("tube.obj");
        let (n, rings) = (48, 12);
        let mut obj = String::new();
        for j in 0..=rings {
            for i in 0..n {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
                obj.push_str(&format!("v {} {} {}\n", r * a.det_cos(), r * a.det_sin(), 2.0 * f64::from(j)));
            }
        }
        for j in 0..rings {
            for i in 0..n {
                let (a, b) = (j * n + i + 1, j * n + (i + 1) % n + 1);
                let (c, d) = (a + n, b + n);
                obj.push_str(&format!("f {a} {b} {d}\nf {a} {d} {c}\n"));
            }
        }
        std::fs::write(&path, obj).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.session.model.state().bodies.iter().find(|b| b.body.is_mesh()).map(|b| b.name.clone()).unwrap()
    }

    /// A diameter typed over a fitted cylinder is held: the fit is worked out again with it, the
    /// region is coloured by how far it lies off that shape, OK keeps it, and Fit all values
    /// again lets the fit find the diameter once more (scan audit X2).
    #[test]
    fn a_diameter_typed_over_a_fit_is_kept() {
        let mut h = crate::scenario::Harness::new();
        let body = tube(&mut h, 5.0);
        h.app.start("scan.fit_cylinder");
        if let Some(d) = h.app.dialog.as_mut() {
            d.inputs[0].items.push(Sel::Face { body: body.clone(), index: 0, point: Vec3::new(5.0, 0.0, 12.0) });
        }
        h.frames(3);
        let fitted = |h: &crate::scenario::Harness| {
            let Some(Kind::ScanFit(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the Fit dialog") };
            let Some(Ok(p)) = k.shown.as_ref().map(|s| &s.result) else { panic!("fitted: {:?}", k.shown.as_ref().map(|s| &s.result)) };
            let solidcraft_engine::cmd::scan::fitting::Shape::Cylinder { radius, .. } = p.found.fitted.shape else { panic!("a cylinder") };
            (radius, p.found.fitted.rms)
        };
        let (free, free_rms) = fitted(&h);
        assert!((free - 5.0).abs() < 0.1, "radius {free}");
        h.step(&json!({"click": {"handle": "dialog:length:Diameter"}})).unwrap();
        h.step(&json!({"key": "A", "cmd": true})).unwrap();
        h.step(&json!({"text": "12"})).unwrap();
        h.frames(3);
        let (held, held_rms) = fitted(&h);
        assert!((held - 6.0).abs() < 1e-9, "the diameter typed is kept: radius {held}");
        assert!(held_rms > free_rms + 0.5, "the figures are for the shape typed: {held_rms} against {free_rms}");
        assert!(crate::scenario::handle_at("dialog:hint:scan_fit_typed_kept").is_some(), "the dialog says what typing does");
        let Some(d) = h.app.dialog.as_ref() else { panic!("still open") };
        let Kind::ScanFit(k) = &d.kind else { panic!("the Fit dialog") };
        let cmds = super::commands(k, &d.inputs).unwrap();
        assert_eq!(cmds.last().map(|c| c.1["hold"]["radius"].clone()), Some(json!("6 mm")), "{cmds:?}");
        // Fit all values again: nothing held, the fit's own diameter back.
        if let Some(Kind::ScanFit(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
            k.held = super::Held::default();
        }
        h.frames(3);
        assert!((fitted(&h).0 - free).abs() < 1e-9);
    }

    /// A surface `at(u, v)` over a `nu` × `nv` grid of the unit square (closed round in u with
    /// `wrap_u`, in v with `wrap_v`), inserted as a scan: its name.
    fn surface(h: &mut crate::scenario::Harness, file: &str, (wrap_u, wrap_v): (bool, bool), at: impl Fn(f64, f64) -> Vec3) -> String {
        let (nu, nv) = (48usize, 24usize);
        let (columns, rows) = (if wrap_u { nu } else { nu + 1 }, if wrap_v { nv } else { nv + 1 });
        let mut obj = String::new();
        for j in 0..rows {
            for i in 0..columns {
                let p = at(i as f64 / nu as f64, j as f64 / nv as f64);
                obj.push_str(&format!("v {} {} {}\n", p.x, p.y, p.z));
            }
        }
        for j in 0..nv {
            for i in 0..nu {
                let (j1, i1) = ((j + 1) % rows, (i + 1) % columns);
                let (a, b, c, d) = (j * columns + i + 1, j * columns + i1 + 1, j1 * columns + i + 1, j1 * columns + i1 + 1);
                obj.push_str(&format!("f {a} {b} {d}\nf {a} {d} {c}\n"));
            }
        }
        let path = h.dir.join(file);
        std::fs::write(&path, obj).unwrap();
        let reply = h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        reply["bodies"][0].as_str().unwrap().to_owned()
    }

    /// Every shape with each value its fields hold: the shape the preview shows is the shape OK
    /// keeps, to 1e-9, with the value held as typed (scan audit #9 (d)).
    #[test]
    fn the_preview_of_each_held_value_is_what_ok_keeps() {
        use solidcraft_engine::cmd::scan::fitting::Shape as S;
        use solidcraft_engine::geom::prelude::*;
        use std::f64::consts::{PI, TAU};
        let tilted = Vec3::new(0.05, 0.0, 1.0);
        let unit = |v: Vec3| v.normalized().unwrap();
        // (shape, file, closed in v, the surface, the click, what is held, as `Held`).
        type Surface = Box<dyn Fn(f64, f64) -> Vec3>;
        let cases: Vec<(usize, &str, bool, Surface, Vec3, super::Held)> = vec![
            (
                0,
                "plane.obj",
                false,
                Box::new(|u, v| Vec3::new(40.0 * u, 20.0 * v, 0.0)),
                Vec3::new(20.0, 10.0, 0.0),
                super::Held { axis: Some(tilted), ..Default::default() },
            ),
            (
                1,
                "tube.obj",
                false,
                Box::new(|u, v| Vec3::new(5.0 * (TAU * u).det_cos(), 5.0 * (TAU * u).det_sin(), 24.0 * v)),
                Vec3::new(5.0, 0.0, 12.0),
                super::Held { radius: Some(6.0), ..Default::default() },
            ),
            (
                1,
                "tube.obj",
                false,
                Box::new(|u, v| Vec3::new(5.0 * (TAU * u).det_cos(), 5.0 * (TAU * u).det_sin(), 24.0 * v)),
                Vec3::new(5.0, 0.0, 12.0),
                super::Held { axis: Some(tilted), ..Default::default() },
            ),
            (
                2,
                "ball.obj",
                false,
                Box::new(|u, v| {
                    let (a, b) = (TAU * u, PI * (0.15 + 0.7 * v));
                    Vec3::new(8.0 * b.det_sin() * a.det_cos(), 8.0 * b.det_sin() * a.det_sin(), 8.0 * b.det_cos())
                }),
                Vec3::new(8.0, 0.0, 0.0),
                super::Held { radius: Some(7.0), ..Default::default() },
            ),
            (
                3,
                "cone.obj",
                false,
                Box::new(|u, v| {
                    let z = 5.0 + 15.0 * v;
                    let r = z * (PI / 6.0).det_tan();
                    Vec3::new(r * (TAU * u).det_cos(), r * (TAU * u).det_sin(), z)
                }),
                Vec3::new(12.5 * (PI / 6.0).det_tan(), 0.0, 12.5),
                super::Held { half_angle: Some(25f64.to_radians()), ..Default::default() },
            ),
            (
                3,
                "cone.obj",
                false,
                Box::new(|u, v| {
                    let z = 5.0 + 15.0 * v;
                    let r = z * (PI / 6.0).det_tan();
                    Vec3::new(r * (TAU * u).det_cos(), r * (TAU * u).det_sin(), z)
                }),
                Vec3::new(12.5 * (PI / 6.0).det_tan(), 0.0, 12.5),
                super::Held { axis: Some(tilted), ..Default::default() },
            ),
            (
                4,
                "ring.obj",
                true,
                Box::new(|u, v| {
                    let (a, b) = (TAU * u, TAU * v);
                    let r = 10.0 + 3.0 * b.det_cos();
                    Vec3::new(r * a.det_cos(), r * a.det_sin(), 3.0 * b.det_sin())
                }),
                Vec3::new(13.0, 0.0, 0.0),
                super::Held { major: Some(11.0), ..Default::default() },
            ),
            (
                4,
                "ring.obj",
                true,
                Box::new(|u, v| {
                    let (a, b) = (TAU * u, TAU * v);
                    let r = 10.0 + 3.0 * b.det_cos();
                    Vec3::new(r * a.det_cos(), r * a.det_sin(), 3.0 * b.det_sin())
                }),
                Vec3::new(13.0, 0.0, 0.0),
                super::Held { minor: Some(2.5), ..Default::default() },
            ),
            (
                4,
                "ring.obj",
                true,
                Box::new(|u, v| {
                    let (a, b) = (TAU * u, TAU * v);
                    let r = 10.0 + 3.0 * b.det_cos();
                    Vec3::new(r * a.det_cos(), r * a.det_sin(), 3.0 * b.det_sin())
                }),
                Vec3::new(13.0, 0.0, 0.0),
                super::Held { axis: Some(tilted), ..Default::default() },
            ),
        ];
        let close = |a: f64, b: f64, what: &str, case: &str| assert!((a - b).abs() < 1e-9, "{case}: {what} {a} shown, {b} kept");
        let same = |a: Vec3, b: &Value, what: &str, case: &str| {
            for (i, x) in [a.x, a.y, a.z].into_iter().enumerate() {
                close(x, b[i].as_f64().unwrap_or(f64::NAN), what, case);
            }
        };
        for (shape, file, wrap_v, at, click, held) in cases {
            let mut h = crate::scenario::Harness::new();
            // Every shape but the plane goes round its axis in u.
            let body = surface(&mut h, file, (shape != 0, wrap_v), at);
            // In inches: a tolerance sent as a bare number would be read as inches.
            h.app.run("document.units", json!({"units": "in"})).unwrap();
            h.app.start(super::COMMANDS[shape]);
            if let Some(d) = h.app.dialog.as_mut() {
                d.inputs[0].items.push(Sel::Face { body: body.clone(), index: 0, point: click });
            }
            h.frames(3);
            if let Some(Kind::ScanFit(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
                k.held = held.clone();
            }
            h.frames(3);
            let case = format!("{} holding {}", super::COMMANDS[shape], held.json());
            let Some(d) = h.app.dialog.as_ref() else { panic!("{case}: the Fit dialog") };
            let Kind::ScanFit(k) = &d.kind else { panic!("{case}: the Fit dialog") };
            let Some(Ok(p)) = k.shown.as_ref().map(|s| &s.result) else { panic!("{case}: fitted: {:?}", k.shown.as_ref().map(|s| &s.result)) };
            let shown = p.found.fitted.clone();
            let cmds = super::commands(k, &d.inputs).unwrap();
            let (id, params) = cmds.last().cloned().unwrap();
            assert_eq!(params["hold"], held.json(), "{case}: OK holds what the preview held");
            let asked = &k.shown.as_ref().map(|s| s.params.clone()).unwrap_or_default()["tolerance"];
            assert_eq!(asked, &params["tolerance"], "{case}: the preview fits at the tolerance OK keeps");
            assert!(asked.as_str().is_some_and(|t| t.ends_with(" mm")), "{case}: {asked}");
            let kept = h.app.run(&id, params).unwrap_or_else(|e| panic!("{case}: OK: {e}"));
            close(shown.rms, kept["rms"].as_f64().unwrap_or(f64::NAN), "rms", &case);
            match shown.shape {
                S::Plane { normal, .. } => {
                    same(normal, &kept["plane"]["normal"], "normal", &case);
                    close(normal.dot(unit(tilted)).abs(), 1.0, "the normal held", &case);
                }
                S::Cylinder { axis, radius, .. } => {
                    same(axis, &kept["cylinder"]["axis"], "axis", &case);
                    close(radius, kept["cylinder"]["radius"].as_f64().unwrap_or(f64::NAN), "radius", &case);
                    if held.radius.is_some() {
                        close(radius, 6.0, "the radius held", &case);
                    } else {
                        close(axis.dot(unit(tilted)).abs(), 1.0, "the axis held", &case);
                    }
                }
                S::Sphere { center, radius } => {
                    same(center, &kept["sphere"]["center"], "centre", &case);
                    close(radius, kept["sphere"]["radius"].as_f64().unwrap_or(f64::NAN), "radius", &case);
                    close(radius, 7.0, "the radius held", &case);
                }
                S::Cone { apex, axis, half_angle } => {
                    same(apex, &kept["cone"]["apex"], "apex", &case);
                    same(axis, &kept["cone"]["axis"], "axis", &case);
                    close(half_angle.to_degrees(), kept["cone"]["half_angle"].as_f64().unwrap_or(f64::NAN), "half-angle", &case);
                    if held.half_angle.is_some() {
                        close(half_angle.to_degrees(), 25.0, "the half-angle held", &case);
                    } else {
                        close(axis.dot(unit(tilted)).abs(), 1.0, "the axis held", &case);
                    }
                }
                S::Torus { center, axis, major, minor } => {
                    same(center, &kept["torus"]["center"], "centre", &case);
                    same(axis, &kept["torus"]["axis"], "axis", &case);
                    close(major, kept["torus"]["major"].as_f64().unwrap_or(f64::NAN), "major", &case);
                    close(minor, kept["torus"]["minor"].as_f64().unwrap_or(f64::NAN), "minor", &case);
                    match (held.major, held.minor) {
                        (Some(m), _) => close(major, m, "the radius held", &case),
                        (_, Some(m)) => close(minor, m, "the tube held", &case),
                        _ => close(axis.dot(unit(tilted)).abs(), 1.0, "the axis held", &case),
                    }
                }
            }
        }
    }

    /// Two quick edits on a large scan: the first edit's worker is let go and hands nothing back,
    /// the second is the one worker left, the fit shown before stays drawn while it works, and
    /// what the dialog shows in the end is the last edit's (scan audit, previews).
    #[test]
    fn two_quick_edits_leave_one_worker_and_show_the_last() {
        let mut h = crate::scenario::Harness::new();
        let body = tube(&mut h, 5.0);
        h.app.start("scan.fit_cylinder");
        if let Some(d) = h.app.dialog.as_mut() {
            d.inputs[0].items.push(Sel::Face { body: body.clone(), index: 0, point: Vec3::new(5.0, 0.0, 12.0) });
        }
        h.frames(3);
        let radius = |h: &crate::scenario::Harness| {
            let Some(Kind::ScanFit(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the Fit dialog") };
            let Some(Ok(p)) = k.shown.as_ref().map(|s| &s.result) else { panic!("fitted: {:?}", k.shown.as_ref().map(|s| &s.result)) };
            let solidcraft_engine::cmd::scan::fitting::Shape::Cylinder { radius, .. } = p.found.fitted.shape else { panic!("a cylinder") };
            radius
        };
        let pending = |h: &crate::scenario::Harness| match h.app.dialog.as_ref().map(|d| &d.kind) {
            Some(Kind::ScanFit(k)) => k.pending.as_ref().map(|j| j.flags()),
            _ => None,
        };
        let free = radius(&h);
        assert!((free - 5.0).abs() < 0.1, "radius {free}");
        crate::scan_job::force(true);
        let gate = crate::scan_job::hold();
        let mut workers = Vec::new();
        for typed in ["11", "12"] {
            h.step(&json!({"click": {"handle": "dialog:length:Diameter"}})).unwrap();
            h.step(&json!({"key": "A", "cmd": true})).unwrap();
            h.step(&json!({"text": typed})).unwrap();
            h.frames(1);
            workers.push(pending(&h).expect("a worker for the edit"));
        }
        let [first, last] = &workers[..] else { panic!("two workers") };
        assert!(first.superseded(), "the first edit's worker is let go");
        assert!(!last.superseded(), "the last edit's worker is kept");
        assert!((radius(&h) - free).abs() < 1e-12, "the fit shown before stays drawn while the new one is worked out");
        gate.open();
        for _ in 0..400 {
            h.frames(1);
            if pending(&h).is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        crate::scan_job::force(false);
        for _ in 0..400 {
            if first.finished() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(first.finished() && !first.delivered(), "the first worker handed nothing back");
        assert!(last.worked() && last.delivered(), "one worker survived and handed its fit back");
        assert!(pending(&h).is_none(), "nothing still worked out");
        assert!((radius(&h) - 6.0).abs() < 1e-9, "the last edit's fit is shown: radius {}", radius(&h));
    }

    /// Part of the tube brushed first: the dialog opens on What is selected, fits that part as it
    /// is with no click, and OK keeps it the same way.
    #[test]
    fn what_is_selected_is_fitted_without_a_click() {
        let mut h = crate::scenario::Harness::new();
        let body = tube(&mut h, 5.0);
        h.app.run("scan.select", json!({"body": body, "brush": {"points": [[5, 0, 12]], "radius": 3}})).unwrap();
        h.app.start("scan.fit_cylinder");
        h.frames(3);
        let Some(Kind::ScanFit(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the Fit dialog") };
        assert_eq!(k.area.way, crate::scan_area::SELECTED, "a selection first: the dialog fits it");
        let Some(Ok(p)) = k.shown.as_ref().map(|s| &s.result) else { panic!("fitted: {:?}", k.shown.as_ref().map(|s| &s.result)) };
        let solidcraft_engine::cmd::scan::fitting::Shape::Cylinder { radius, .. } = p.found.fitted.shape else { panic!("a cylinder") };
        assert!((radius - 5.0).abs() < 0.1, "radius {radius}");
        let whole = 2.0 * std::f64::consts::PI * 5.0 * 24.0;
        assert!(p.found.fitted.area < 0.3 * whole, "only the part brushed: {}", p.found.fitted.area);
        let inputs = h.app.dialog.as_ref().map(|d| d.inputs.clone()).unwrap();
        let cmds = super::commands(k, &inputs).unwrap();
        assert!(cmds[0].1.get("point").is_none(), "{}", cmds[0].1);
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().map(|d| d.error.clone()));
        assert!(h.app.session.model.state().bodies.iter().any(|b| b.body.is_surface()), "the face is kept");
    }

    /// A tube: the Fit dialog opened from Fit Plane, its shape turned to Cylinder, a click on the
    /// wall paints the region and reads the diameter; OK keeps a face trimmed to the region, at
    /// the tolerance shown.
    #[test]
    fn a_click_on_a_tube_fits_a_cylinder_and_ok_keeps_its_axis() {
        let mut h = crate::scenario::Harness::new();
        let r = 5.0;
        let body = tube(&mut h, r);
        h.app.start("scan.fit_plane");
        let Some(d) = h.app.dialog.as_mut() else { panic!("the Fit dialog opens") };
        let Kind::ScanFit(k) = &mut d.kind else { panic!("the Fit dialog") };
        k.shape = 1;
        d.inputs[0].items.push(Sel::Face { body: body.clone(), index: 0, point: Vec3::new(r, 0.0, 12.0) });
        h.frames(3);
        let Some(Kind::ScanFit(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("still open") };
        let Some(Ok(p)) = k.shown.as_ref().map(|s| &s.result) else { panic!("fitted: {:?}", k.shown.as_ref().map(|s| &s.result)) };
        let solidcraft_engine::cmd::scan::fitting::Shape::Cylinder { radius, .. } = p.found.fitted.shape else { panic!("a cylinder") };
        assert!((radius - r).abs() < 0.1, "radius {radius}");
        assert!(!p.triangles.is_empty(), "the region is painted");
        assert!(super::gpu_marks(&h.app).is_some());
        // Worked out beside the window (as on a large scan, each on a thread of its own), a
        // preview clicked elsewhere is a new version, so the view draws it: counted by each
        // thread, every one was version 1 and the view kept the first colours.
        crate::scan_job::force(true);
        let mut versions = Vec::new();
        for at in [Vec3::new(0.0, r, 10.0), Vec3::new(-r, 0.0, 8.0)] {
            if let Some(d) = h.app.dialog.as_mut() {
                d.inputs[0].items.clear();
                d.inputs[0].items.push(Sel::Face { body: body.clone(), index: 0, point: at });
            }
            let mut seen = None;
            for _ in 0..400 {
                h.frames(1);
                let pending = matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanFit(k)) if k.pending.is_some());
                if !pending && let Some(v) = super::gpu_marks(&h.app).map(|c| c.version) {
                    seen = Some(v);
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            versions.push(seen.expect("the preview worked out beside the window"));
        }
        crate::scan_job::force(false);
        assert_ne!(versions[0], versions[1], "a new preview, a new version");
        let Some(Kind::ScanFit(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("still open") };
        let inputs = h.app.dialog.as_ref().map(|d| d.inputs.clone()).unwrap();
        let cmds = super::commands(k, &inputs).unwrap();
        assert_eq!(cmds[0].0, "scan.fit_cylinder");
        assert_eq!(cmds[0].1["make"], json!("face"), "a face by default");
        assert!(cmds[0].1["tolerance"].as_str().is_some_and(|t| t.ends_with(" mm")), "{}", cmds[0].1);
        let reply = h.app.run(&cmds[0].0, cmds[0].1.clone()).unwrap();
        let surface = reply["face"]["surface"].as_str().unwrap_or_default().to_owned();
        assert!(h.app.session.model.state().body(&surface).is_some_and(|b| b.body.is_surface()), "the face is kept: {reply}");
    }

    /// Fit Shape's Area row is the one every scan tool shares (controls audit 2026-12-10): As far as
    /// the shape fits, Round the click and What is selected. Its growing keeps a name of its own,
    /// as it grows as far as the scan is the shape, not by Select's angle as the others' Grow from
    /// the click does. OK sends what it sent: the click alone for growing (no `grow`), the click and
    /// the radius for round the click, the scan alone for what is selected.
    #[test]
    fn fit_shapes_area_is_the_shared_row_and_sends_what_it_sent() {
        let mut h = crate::scenario::Harness::new();
        let r = 5.0;
        let body = tube(&mut h, r);
        h.app.start("scan.fit_cylinder");
        let Some(d) = h.app.dialog.as_mut() else { panic!("the Fit dialog opens") };
        d.inputs[0].items.push(Sel::Face { body: body.clone(), index: 0, point: Vec3::new(r, 0.0, 12.0) });
        let sent = |h: &mut crate::scenario::Harness, way: usize| {
            if let Some(Kind::ScanFit(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
                k.area.way = way;
            }
            h.frames(3);
            let Some(d) = h.app.dialog.as_ref() else { panic!("still open") };
            let Kind::ScanFit(k) = &d.kind else { panic!("the Fit dialog") };
            let cmds = super::commands(k, &d.inputs).unwrap();
            let p = cmds.last().map(|c| c.1.clone()).unwrap_or_default();
            assert_eq!(cmds.last().map(|c| c.0.as_str()), Some("scan.fit_cylinder"));
            assert_eq!(p["body"], json!(body), "{p}");
            (p.get("grow").cloned(), p.get("radius").cloned(), p.get("point").is_some())
        };
        assert_eq!(sent(&mut h, crate::scan_area::GROW), (None, None, true), "grown by the shape from the click");
        assert!(h.widget("As far as the shape fits").is_some() && h.widget("Grow from the click").is_none(), "its growing keeps its own name");
        assert_eq!(sent(&mut h, crate::scan_area::ROUND), (None, Some(json!(10.0)), true), "round the click: the radius");
        assert!(h.widget("Round the click").is_some());
        h.app.run("scan.select", json!({"body": body, "brush": {"points": [[5, 0, 12]], "radius": 3}})).unwrap();
        assert_eq!(sent(&mut h, crate::scan_area::SELECTED), (None, None, false), "what is selected, fitted as it is");
        assert!(h.widget("What is selected").is_some());
        assert!(h.widget("Whole piece").is_none(), "no whole piece");
    }

    /// A plane clicked on a round wall is no plane within the tolerance: besides the refusal, the
    /// dialog says a larger tolerance may take it, naming the one it tried.
    #[test]
    fn a_refused_area_offers_a_larger_tolerance() {
        let mut h = crate::scenario::Harness::new();
        let r = 5.0;
        let body = tube(&mut h, r);
        h.app.start("scan.fit_plane");
        let Some(d) = h.app.dialog.as_mut() else { panic!("the Fit dialog opens") };
        d.inputs[0].items.push(Sel::Face { body, index: 0, point: Vec3::new(r, 0.0, 12.0) });
        h.frames(3);
        let Some(Kind::ScanFit(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("still open") };
        let why = k.shown.as_ref().and_then(|s| s.result.as_ref().err()).expect("refused");
        assert!(why.contains(super::NOT_THAT_SHAPE), "{why}");
        assert!(crate::scenario::handle_at("dialog:hint:scan_fit_raise_tolerance").is_some(), "the larger tolerance offered");
    }

    /// Nothing in the dialog is cut off, whichever way the area is chosen, in the languages whose
    /// words run longest: the choices ("Grow from the click", "Vom Klick aus wachsen") and how far
    /// the scan lies off the shape ("0.00 mm im Mittel, 0.00 mm höchstens" in one row was cut in
    /// every language).
    #[test]
    fn nothing_in_the_dialog_is_cut_off() {
        let mut h = crate::scenario::Harness::new();
        let r = 5.0;
        let body = tube(&mut h, r);
        h.app.start("scan.fit_plane");
        let Some(d) = h.app.dialog.as_mut() else { panic!("the Fit dialog opens") };
        let Kind::ScanFit(k) = &mut d.kind else { panic!("the Fit dialog") };
        k.shape = 1;
        d.inputs[0].items.push(Sel::Face { body: body.clone(), index: 0, point: Vec3::new(r, 0.0, 12.0) });
        h.frames(3);
        let ctx = crate::fonts::test_context();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0));
        let mut cut = Vec::new();
        for lang in ["en", "de", "ja", "vi", "ar"] {
            let _language = solidcraft_ui_text::scope(lang);
            h.app.preferences.language = lang.to_owned();
            for way in super::AREA_WAYS {
                if let Some(Kind::ScanFit(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
                    k.area.way = way;
                }
                let frame = |app: &mut crate::SolveApp| {
                    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                    crate::test_support::frame(&ctx, input, |ui| crate::dialogs::show(app, ui.ctx()))
                };
                frame(&mut h.app);
                let shown = frame(&mut h.app);
                assert!(crate::test_support::text_shapes(&shown).any(|t| t.galley.text().contains("mm")), "the fit is shown");
                cut.extend(
                    crate::test_support::text_shapes(&shown).filter(|t| t.galley.elided).map(|t| format!("{lang} {way}: {}", t.galley.text())),
                );
            }
        }
        assert!(cut.is_empty(), "cut off: {cut:?}");
    }
}
