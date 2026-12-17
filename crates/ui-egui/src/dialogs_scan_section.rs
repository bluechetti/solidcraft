//! Section to Sketch (`scan.section_sketch`): where a plane cuts the scan, fitted with lines, arcs
//! and circles. With a sketch being edited the cut is that sketch's plane; else the dialog chooses
//! a construction plane or XY, XZ or YZ with an offset. The fitted cut is drawn as it will be
//! sketched (lines in the sketch colour, arcs in the accent, the joints as dots); OK sketches it.

// Some of the calls are in its tests alone.
#[cfg_attr(not(test), allow(unused_imports))]
use cad_geom::det::DetMath as _;
use cad_values::{Plane, Vec2, Vec3};
use serde_json::{Value, json};
use solidcraft_engine::cmd::scan::section::{self, Outline, Piece};
use solidcraft_engine::geom::prelude::*;

use crate::SolveApp;
use crate::dialogs::Kind;
use crate::dialogs::tool_body::ToolBody;
use crate::tool_form::{Content, Field, Numeric};

/// The planes the dialog offers.
const PLANES: [&str; 3] = ["XY", "XZ", "YZ"];
const AXES: [&str; 3] = ["X", "Y", "Z"];

/// Samples along each arc and circle drawn.
const ARC_SAMPLES: usize = 32;

/// The Section to Sketch dialog's values.
#[derive(Clone, Debug)]
pub struct SectionSketch {
    /// Which of [`PLANES`], and how far along its normal (mm).
    pub plane: usize,
    /// The named construction plane chosen in the Plane row, when there is one.
    pub construction: Option<u64>,
    half: bool,
    axis: usize,
    construction_axis: Option<u64>,
    side: usize,
    angle: f64,
    pub offset: f64,
    /// An offset typed is kept; until then it is the middle of the scan along the plane's normal,
    /// so the first cut goes through the part (at 0 it grazed the bottom of a scan resting on the
    /// grid and sketched its noise).
    pub offset_set: bool,
    /// How far a piece may stray from the cut (mm).
    pub tolerance: f64,
    /// The tolerance follows the cut's noise (three times it, at least 0.1 mm) until one is typed;
    /// the preference `section_tolerance_from_scan` off starts it at 0.1 mm, as before.
    pub from_scan: bool,
    shown: Option<Shown>,
    /// The cut being worked out beside the window (a large scan), the last one staying drawn
    /// meanwhile.
    pending: Option<std::sync::Arc<crate::scan_job::Job<Key, Cut>>>,
}

/// What a cut was worked out for: the plane, the offset, the tolerance asked (0: the cut's own),
/// the design's revision, and whether the tolerance follows the cut.
type HalfKey = (usize, Option<u64>, usize, u64);
type Key = (usize, u64, u64, u64, Option<u64>, Option<HalfKey>);

/// The scan cut, the plane, the outlines fitted and the tolerance they were fitted within; or why not.
type Cut = Result<(String, Plane, Vec<Outline>, f64), String>;

/// The cut of the scan by one of [`PLANES`] at `offset`, fitted within `asked`.
#[cfg(test)]
fn cut_on(s: &solidcraft_engine::Session, plane: usize, offset: f64, asked: Option<f64>) -> Cut {
    section::standard_plane(PLANES[plane.min(PLANES.len() - 1)], offset)
        .ok_or_else(|| "no such plane".to_owned())
        .and_then(|plane| section::preview(s, None, plane, asked).map_err(|e| e.to_string()))
}

impl Default for SectionSketch {
    fn default() -> Self {
        SectionSketch {
            plane: 0,
            construction: None,
            half: false,
            axis: 2,
            construction_axis: None,
            side: 0,
            angle: 0.0,
            offset: 0.0,
            offset_set: false,
            tolerance: section::TOLERANCE,
            from_scan: false,
            shown: None,
            pending: None,
        }
    }
}

#[derive(Clone, Debug)]
struct Shown {
    key: Key,
    result: Result<(String, Plane, Vec<Outline>), String>,
}

pub fn start(app: &SolveApp, id: &str) -> Option<(Kind, Vec<crate::selection::SelInput>)> {
    let from_scan = app.preferences.section_tolerance_from_scan;
    (id == "scan.section_sketch").then(|| (Kind::ScanSection(SectionSketch { from_scan, ..SectionSketch::default() }), Vec::new()))
}

fn tr(id: &'static str) -> &'static str {
    solidcraft_ui_text::tr(id)
}

/// Whether a sketch is being edited: the cut is its plane.
fn in_sketch(app: &SolveApp) -> bool {
    app.session.active_sketch.is_some()
}

fn half_on(app: &SolveApp, k: &SectionSketch) -> bool {
    k.half && !in_sketch(app)
}

fn half_params(app: &SolveApp, k: &SectionSketch) -> Option<Value> {
    let (origin, dir) = match k.construction_axis {
        Some(id) => solidcraft_engine::view::construction_axes(&app.session)
            .into_iter()
            .find(|(feature, _, _, _)| *feature == id)
            .map(|(_, _, origin, dir)| (origin, dir))?,
        None => (Vec3::ZERO, [Vec3::X, Vec3::Y, Vec3::Z][k.axis.min(2)]),
    };
    Some(json!({
        "axis": {"origin": [origin.x, origin.y, origin.z], "dir": [dir.x, dir.y, dir.z]},
        "side": if k.side == 0 { "positive" } else { "negative" },
        "angle": k.angle,
    }))
}

fn cut_key(app: &SolveApp, k: &SectionSketch) -> Key {
    let tolerance = if k.from_scan { 0 } else { k.tolerance.to_bits() };
    let half = half_on(app, k).then_some((k.axis, k.construction_axis, k.side, k.angle.to_bits()));
    (k.plane, k.offset.to_bits(), tolerance, app.session.revision, k.construction, half)
}

/// Cut and fit again when the plane, the tolerance or the design has changed (beside the window on
/// a large scan, the last cut staying drawn until the new one is there); while the tolerance
/// follows the cut, it is the cut's.
fn cut(app: &SolveApp, k: &mut SectionSketch, construction: Option<Plane>) {
    if construction.is_none()
        && !half_on(app, k)
        && !k.offset_set
        && let Ok((_, lo, hi)) = solidcraft_engine::cmd::scan::scan_box(&app.session, None)
    {
        let middle = (lo + hi) / 2.0;
        // XY, XZ, YZ: across Z, Y, X.
        k.offset = [middle.z, middle.y, middle.x][k.plane.min(2)];
    }
    let key = cut_key(app, k);
    if k.shown.as_ref().is_some_and(|s| s.key == key) {
        k.pending = None;
        return;
    }
    let plane = construction.or_else(|| section::standard_plane(PLANES[k.plane.min(PLANES.len() - 1)], k.offset));
    let asked = (!k.from_scan).then_some(k.tolerance);
    let half = half_on(app, k).then(|| -> Result<Value, String> {
        let mut params = half_params(app, k).ok_or_else(|| tr("ui.scan_section_axis_missing").to_owned())?;
        if let Some(mm) = asked {
            params["tolerance"] = json!(format!("{mm} mm"));
        }
        Ok(params)
    });
    let Some(result) = crate::scan_job::fetch(app, &mut k.pending, &key, move |s| {
        if let Some(params) = &half {
            return section::preview_half(s, params.as_ref().map_err(Clone::clone)?).map_err(|e| e.to_string());
        }
        let plane = plane.ok_or_else(|| "no such plane".to_owned())?;
        section::preview(s, None, plane, asked).map_err(|e| e.to_string())
    }) else {
        return;
    };
    let result = result.map(|(body, plane, outlines, used)| {
        if k.from_scan {
            k.tolerance = used;
        }
        (body, plane, outlines)
    });
    k.shown = Some(Shown { key, result });
}

fn plane_rows(app: &SolveApp, host: &mut impl ToolBody, k: &mut SectionSketch) -> Option<Plane> {
    let planes = solidcraft_engine::view::construction_planes(&app.session);
    let options: Vec<&str> = PLANES.into_iter().chain(planes.iter().map(|(_, name, _)| name.as_str())).collect();
    let mut choice = planes.iter().position(|(id, _, _)| Some(*id) == k.construction).map_or(k.plane, |i| PLANES.len() + i);
    host.show([Field::choice("scan_section_plane", tr!("ui.scan_section_plane"), &mut choice, &options)]);
    if let Some((id, _, plane)) = choice.checked_sub(PLANES.len()).and_then(|i| planes.get(i)) {
        k.construction = Some(*id);
        Some(*plane)
    } else {
        k.construction = None;
        k.plane = choice.min(PLANES.len() - 1);
        let before = k.offset;
        let (units, decimals) = (app.session.doc.units.as_str(), app.preferences.length_decimals);
        let any = f64::NEG_INFINITY..=f64::INFINITY;
        let offset = Numeric::BoundedLength(tr!("ui.scan_section_offset"), &mut k.offset, units, decimals, any, 0.5);
        host.show([Field::numeric("scan_section_offset", offset)]);
        if k.offset != before {
            k.offset_set = true;
        }
        None
    }
}

fn half_rows(app: &SolveApp, host: &mut impl ToolBody, k: &mut SectionSketch) {
    let axes = solidcraft_engine::view::construction_axes(&app.session);
    let options: Vec<&str> = AXES.into_iter().chain(axes.iter().map(|(_, name, _, _)| name.as_str())).collect();
    let mut choice = axes.iter().position(|(id, _, _, _)| Some(*id) == k.construction_axis).map_or(k.axis, |i| AXES.len() + i);
    let sides = [tr!("ui.scan_section_positive"), tr!("ui.scan_section_negative")];
    host.show([
        Field::choice("scan_section_axis", tr!("ui.axis"), &mut choice, &options),
        Field::choice("scan_section_side", tr!("ui.scan_radius_side"), &mut k.side, &sides),
        Field::numeric("scan_section_angle", Numeric::Number(tr!("ui.angle"), &mut k.angle, -360.0..=360.0, 1.0, "°")),
    ]);
    if let Some((id, _, _, _)) = choice.checked_sub(AXES.len()).and_then(|i| axes.get(i)) {
        k.construction_axis = Some(*id);
    } else {
        k.construction_axis = None;
        k.axis = choice.min(2);
    }
}

/// The dialog's rows.
pub fn rows(app: &SolveApp, host: &mut impl ToolBody, k: &mut SectionSketch) -> bool {
    let mut construction = None;
    if in_sketch(app) {
        host.show([Field::content("scan_section_in_sketch", Content::Note(tr!("ui.scan_section_in_sketch")))]);
    } else {
        host.show([Field::toggle("scan_section_half", tr!("ui.scan_section_half"), &mut k.half)]);
        if k.half {
            half_rows(app, host, k);
        } else {
            construction = plane_rows(app, host, k);
        }
    }
    let before = k.tolerance;
    crate::scan_fidelity::fit_within(app, host, &mut k.tolerance);
    // A tolerance typed is kept; until then it follows the cut.
    if k.tolerance != before {
        k.from_scan = false;
        k.tolerance = k.tolerance.clamp(1e-3, 10.0);
    }
    cut(app, k, construction);
    match k.shown.as_ref().map(|s| &s.result) {
        Some(Ok((_, _, outlines))) if outlines.is_empty() => {
            host.show([Field::content("scan_section_nothing", Content::Error(tr!("ui.scan_section_nothing")))]);
        }
        Some(Ok((_, _, outlines))) => {
            let (lines, arcs, circles) = counts(outlines);
            let note = solidcraft_ui_text::format(
                "ui.scan_section_found",
                &[
                    ("outlines", &outlines.len().to_string()),
                    ("lines", &lines.to_string()),
                    ("arcs", &arcs.to_string()),
                    ("circles", &circles.to_string()),
                ],
            );
            host.show([Field::content("scan_section_found", Content::Note(&note))]);
        }
        Some(Err(why)) => {
            host.show([Field::content("scan_section_error", Content::Error(&crate::dialogs::shown_error(why)))]);
        }
        None => {}
    }
    let hint = if half_on(app, k) { tr!("ui.scan_section_half_hint") } else { tr!("ui.scan_section_hint") };
    host.show([Field::hint("scan_section_hint", hint)]);
    if k.pending.is_some() {
        crate::scan_job::refining(host, "scan_section_refining");
    }
    false
}

/// What OK runs: the cut sketched.
pub fn commands(app: &SolveApp, k: &SectionSketch) -> Result<Vec<(String, Value)>, String> {
    // The cut drawn is for a plane or tolerance since changed: OK waits for the one being worked out.
    if k.pending.is_some() {
        return Err(tr("ui.scan_refining").into());
    }
    let (body, _, outlines) = k
        .shown
        .as_ref()
        .filter(|s| s.key == cut_key(app, k))
        .ok_or_else(|| tr("ui.scan_refining").to_owned())?
        .result
        .as_ref()
        .map_err(Clone::clone)?;
    if outlines.is_empty() {
        return Err(tr("ui.scan_section_nothing").into());
    }
    let half = half_on(app, k);
    let mut p = if half { half_params(app, k).ok_or_else(|| tr("ui.scan_section_axis_missing").to_owned())? } else { json!({}) };
    p["body"] = json!(body);
    if !k.from_scan {
        p["tolerance"] = json!(format!("{} mm", k.tolerance));
    }
    if !in_sketch(app) && !half {
        if let Some(id) = k.construction {
            let (_, name, _) = solidcraft_engine::view::construction_planes(&app.session)
                .into_iter()
                .find(|(feature, _, _)| *feature == id)
                .ok_or_else(|| tr("ui.scan_refining").to_owned())?;
            p["plane"] = json!(solidcraft_engine::Sel::pick_key(&name, Some(id)));
        } else {
            p["plane"] = json!(PLANES[k.plane.min(PLANES.len() - 1)]);
            p["offset"] = json!(format!("{} mm", k.offset));
        }
    }
    Ok(vec![("scan.section_sketch".into(), p)])
}

/// Points along a piece, in the plane.
fn along(piece: &Piece) -> Vec<Vec2> {
    match *piece {
        Piece::Line { from, to } => vec![from, to],
        Piece::Arc { center, radius, from, to, ccw } => {
            let (a, b) = ((from - center).angle(), (to - center).angle());
            let sweep = if ccw { (b - a).rem_euclid(std::f64::consts::TAU) } else { -(a - b).rem_euclid(std::f64::consts::TAU) };
            (0..=ARC_SAMPLES).map(|i| center + Vec2::from_angle(a + sweep * i as f64 / ARC_SAMPLES as f64) * radius).collect()
        }
    }
}

/// The fitted cut over the picture while the dialog is open.
pub(crate) fn draw(app: &SolveApp, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    let Some(Kind::ScanSection(k)) = app.dialog.as_ref().map(|d| &d.kind) else { return };
    let Some(Ok((_, plane, outlines))) = k.shown.as_ref().map(|s| &s.result) else { return };
    paint(painter, proj, plane, outlines);
}

/// Outlines fitted in `plane` drawn over the picture as they will be sketched: lines in the
/// sketch colour, arcs and circles in the accent, the joints as dots.
pub(crate) fn paint(painter: &egui::Painter, proj: &crate::viewport::Proj, plane: &Plane, outlines: &[Outline]) {
    let t = solidcraft_theme::Tokens::get();
    let screen = |p: Vec2| proj.to_screen(plane.to_world(p));
    let line = |points: Vec<Vec2>, colour: egui::Color32| {
        let on: Vec<egui::Pos2> = points.into_iter().filter_map(screen).collect();
        painter.add(egui::Shape::line(on, egui::Stroke::new(2.0, colour)));
    };
    for outline in outlines {
        match outline {
            Outline::Circle { center, radius } => {
                line(
                    (0..=4 * ARC_SAMPLES)
                        .map(|i| *center + Vec2::from_angle(std::f64::consts::TAU * i as f64 / (4 * ARC_SAMPLES) as f64) * *radius)
                        .collect(),
                    t.accent,
                );
            }
            Outline::Chain(pieces) => {
                for piece in pieces {
                    line(along(piece), if matches!(piece, Piece::Arc { .. }) { t.accent } else { t.sketch_accent });
                    if let Some(p) = screen(piece.from()) {
                        painter.circle_filled(p, 2.5, t.text);
                    }
                }
            }
        }
    }
}

/// How many lines, arcs and circles the outlines are.
pub(crate) fn counts(outlines: &[Outline]) -> (usize, usize, usize) {
    let (mut lines, mut arcs, mut circles) = (0, 0, 0);
    for o in outlines {
        match o {
            Outline::Circle { .. } => circles += 1,
            Outline::Chain(pieces) => {
                for p in pieces {
                    match p {
                        Piece::Line { .. } => lines += 1,
                        Piece::Arc { .. } => arcs += 1,
                    }
                }
            }
        }
    }
    (lines, arcs, circles)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A round tube R 10, 20 tall, as an STL.
    fn tube(h: &mut crate::scenario::Harness) {
        round_scan(h, false);
    }

    fn round_scan(h: &mut crate::scenario::Harness, capped: bool) {
        let mut stl = String::from("solid b\n");
        let n = 96;
        let ring = |k: u32, z: f64| {
            let a = std::f64::consts::TAU * f64::from(k % n) / f64::from(n);
            [10.0 * a.det_cos(), 10.0 * a.det_sin(), z]
        };
        for k in 0..n {
            let low = ring(k, 0.0);
            let low_next = ring(k + 1, 0.0);
            let high = ring(k, 20.0);
            let high_next = ring(k + 1, 20.0);
            let walls = [[low, low_next, high], [low_next, high_next, high]];
            let caps = [[[0.0, 0.0, 0.0], low_next, low], [[0.0, 0.0, 20.0], high, high_next]];
            for tri in walls.into_iter().chain(caps.into_iter().filter(|_| capped)) {
                stl += "facet normal 0 0 0\nouter loop\n";
                for [x, y, z] in tri {
                    stl += &format!("vertex {x} {y} {z}\n");
                }
                stl += "endloop\nendfacet\n";
            }
        }
        let path = h.dir.join("tube.stl");
        std::fs::write(&path, stl + "endsolid b\n").unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
    }

    /// A slab with a round boss as an STL: cut through the boss the dialog shows one circle, and OK
    /// sketches it.
    #[test]
    fn the_cut_through_a_boss_is_one_circle_and_ok_sketches_it() {
        let mut h = crate::scenario::Harness::new();
        tube(&mut h);
        h.app.start("scan.section_sketch");
        if let Some(Kind::ScanSection(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
            k.offset = 10.0;
        }
        h.frames(2);
        let Some(Kind::ScanSection(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the dialog") };
        let Some(Ok((_, _, outlines))) = k.shown.as_ref().map(|s| &s.result) else { panic!("a cut: {:?}", k.shown) };
        assert!(matches!(outlines.as_slice(), [Outline::Circle { radius, .. }] if (radius - 10.0).abs() < 0.01), "{outlines:?}");
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().map(|d| d.error.clone()));
        assert!(h.app.session.doc.features.iter().any(|f| f.name == "Section"), "the sketch made");
    }

    /// Nothing typed, the first cut goes through the middle of the tube (Z 0 to 20), not along its
    /// bottom on the grid: one circle.
    #[test]
    fn the_first_cut_goes_through_the_middle_of_the_scan() {
        let mut h = crate::scenario::Harness::new();
        tube(&mut h);
        h.app.start("scan.section_sketch");
        h.frames(2);
        let Some(Kind::ScanSection(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the dialog") };
        assert!((k.offset - 10.0).abs() < 0.01, "{}", k.offset);
        let Some(Ok((_, _, outlines))) = k.shown.as_ref().map(|s| &s.result) else { panic!("a cut: {:?}", k.shown) };
        assert!(matches!(outlines.as_slice(), [Outline::Circle { .. }]), "{outlines:?}");
    }

    #[test]
    fn a_named_plane_is_used_for_both_the_preview_and_the_sketch() {
        let mut h = crate::scenario::Harness::new();
        tube(&mut h);
        let made = h.app.run("construct.plane.offset", json!({"base": "XY", "offset": 6, "name": "Fitted plane"})).unwrap();
        let id = made["feature"].as_u64().unwrap();
        h.app.start("scan.section_sketch");
        let Some(Kind::ScanSection(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) else { panic!("the dialog") };
        k.construction = Some(id);
        h.frames(2);
        let Some(Kind::ScanSection(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the dialog") };
        let Some(Ok((_, plane, _))) = k.shown.as_ref().map(|s| &s.result) else { panic!("a cut: {:?}", k.shown) };
        assert!((plane.origin.z - 6.0).abs() < 1e-9);
        let params = &commands(&h.app, k).unwrap()[0].1;
        assert_eq!(params["plane"], solidcraft_engine::Sel::pick_key("Fitted plane", Some(id)));
        assert!(params.get("offset").is_none());
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        let feature = h.app.session.doc.features.iter().find(|f| f.name == "Section").expect("the sketch was made");
        let state = h.app.session.model.state();
        let sketch = state.sketch(feature.id).unwrap();
        assert!((sketch.plane.origin.z - 6.0).abs() < 1e-9);
    }

    #[test]
    fn a_half_profile_previews_one_side_and_makes_a_revolvable_sketch() {
        let mut h = crate::scenario::Harness::new();
        round_scan(&mut h, true);
        h.app.start("scan.section_sketch");
        let Some(Kind::ScanSection(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) else { panic!("the dialog") };
        k.half = true;
        k.side = 1;
        k.angle = 30.0;
        h.frames(2);
        let Some(Kind::ScanSection(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the dialog") };
        let Some(Ok((_, plane, outlines))) = k.shown.as_ref().map(|s| &s.result) else { panic!("half profile: {:?}", k.shown) };
        assert_eq!(plane.x, Vec3::Z);
        assert_eq!(outlines.len(), 1);
        let Outline::Chain(pieces) = &outlines[0] else { panic!("a chain") };
        assert!(pieces.iter().flat_map(along).all(|p| p.y >= -1e-8), "the cut is normalized to positive sketch Y");
        assert!(pieces.iter().flat_map(along).any(|p| p.y > 9.9), "the profile reaches the cylinder wall");
        let params = &commands(&h.app, k).unwrap()[0].1;
        assert_eq!(params["axis"]["dir"], json!([0.0, 0.0, 1.0]));
        assert_eq!(params["side"], "negative");
        assert_eq!(params["angle"], 30.0);
        assert!(params.get("plane").is_none());
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        let sketch = h.app.session.doc.features.iter().find(|f| f.name.starts_with("Half Profile")).expect("the half-profile sketch").id;
        h.app.run("solid.revolve", json!({"sketch": sketch, "axis": "x", "operation": "new", "body_name": "Profile check"})).unwrap();
        let state = h.app.session.model.state();
        let volume = state.body("Profile check").unwrap().body.volume_at(0.01).unwrap();
        assert!((volume / (2000.0 * std::f64::consts::PI) - 1.0).abs() < 0.015, "{volume}");
    }

    /// With the preference on (the default) the tolerance starts at the cut's own (three times its
    /// noise, at least 0.1 mm), and OK leaves it to the cut; a tolerance typed is kept. With it off
    /// the dialog starts at 0.1 mm and OK says so, as before.
    #[test]
    fn the_tolerance_follows_the_cut_unless_the_preference_is_off() {
        let mut h = crate::scenario::Harness::new();
        tube(&mut h);
        let open = |h: &mut crate::scenario::Harness| -> (SectionSketch, Value) {
            h.app.dialog = None;
            h.app.start("scan.section_sketch");
            if let Some(Kind::ScanSection(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
                k.offset = 10.0;
            }
            h.frames(2);
            let Some(Kind::ScanSection(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the dialog") };
            let (_, p) = commands(&h.app, k).unwrap().remove(0);
            (k.clone(), p)
        };
        assert!(h.app.preferences.section_tolerance_from_scan, "on by default");
        let (k, p) = open(&mut h);
        assert!(k.from_scan && (k.tolerance - section::TOLERANCE).abs() < 1e-12, "a clean tube's cut: 0.1 mm");
        assert!(p.get("tolerance").is_none(), "left to the cut: {p}");
        h.app.preferences.section_tolerance_from_scan = false;
        let (k, p) = open(&mut h);
        assert!(!k.from_scan && k.tolerance == section::TOLERANCE);
        assert_eq!(p["tolerance"], "0.1 mm", "as before: {p}");
    }

    /// On a large scan the cut is worked out beside the window: the frame after the offset changes
    /// still draws the last cut and says it is working, the design untouched; once the worker hands
    /// back, the cut is the one worked out here.
    #[test]
    fn on_a_large_scan_the_cut_is_worked_out_beside_the_window() {
        let mut h = crate::scenario::Harness::new();
        tube(&mut h);
        h.app.start("scan.section_sketch");
        if let Some(Kind::ScanSection(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
            k.offset = 10.0;
            k.offset_set = true;
        }
        h.frames(2);
        let shown = |h: &crate::scenario::Harness| match h.app.dialog.as_ref().map(|d| &d.kind) {
            Some(Kind::ScanSection(k)) => (k.shown.clone(), k.pending.is_some(), k.clone()),
            _ => panic!("the dialog"),
        };
        let first = shown(&h).0.expect("a cut");
        let features = h.app.session.doc.features.len();
        crate::scan_job::force(true);
        let gate = crate::scan_job::hold();
        if let Some(Kind::ScanSection(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
            k.offset = 15.0;
        }
        h.frames(2);
        let (now, working, k) = shown(&h);
        assert!(working, "worked out beside the window");
        assert_eq!(now.map(|s| s.key), Some(first.key), "the last cut stays drawn meanwhile");
        assert!(commands(&h.app, &k).is_err(), "OK waits for the cut being worked out");
        assert_eq!(h.app.session.doc.features.len(), features, "nothing in the design changed");
        gate.open();
        for _ in 0..1000 {
            h.frames(1);
            if !shown(&h).1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        crate::scan_job::force(false);
        let (now, working, k) = shown(&h);
        assert!(!working, "worked out");
        let now = now.expect("the new cut");
        let Ok((body, plane, outlines, used)) = cut_on(&h.app.session, k.plane, 15.0, None) else { panic!("cut here") };
        let here: Result<_, String> = Ok((body, plane, outlines));
        assert_eq!(format!("{:?}", now.result), format!("{here:?}"), "as cut on the window thread");
        assert_eq!(k.tolerance, used, "the tolerance follows the new cut");
        assert_eq!(h.app.session.doc.features.len(), features);
    }
}
