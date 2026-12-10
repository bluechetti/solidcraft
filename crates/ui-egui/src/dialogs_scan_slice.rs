//! Slice Surface (`scan.slice_surface`): choose the surface (or none, for the one made last) and
//! the plane, a construction plane such as a symmetry plane or a flat face. The plane is drawn
//! over the picture with an arrow to the side kept, and the dialog says how many loops of the cut
//! a cap closes before anything is changed; Keep turns the side round, Cap closes the cut with flat
//! faces sewn in, so that a part made round with free forms becomes a solid.

use serde_json::{Value, json};
use cad_values::Vec3;
use solidcraft_engine::Sel;
use solidcraft_engine::cmd::scan::slice::{self, Keep, Slice};
use solidcraft_engine::geom::prelude::*;

use crate::SolveApp;
use crate::dialogs::{Kind, check, form_row};
use crate::selection::{BODIES, FACES, PLANES, SelInput, SelectionExt as _, items};
use crate::ui_kit::{self, choice_row};

/// The Slice Surface dialog's values (the surface and the plane are its selection inputs).
#[derive(Clone, Debug)]
pub struct SliceSurface {
    /// 0: the side the plane faces; 1: the other.
    pub keep: usize,
    /// Cap the cut: until it is set by hand (`cap_set`), on when the cut closes round the surface
    /// and there is a loop to cap, off when it does not (an open Free Form, where capping could
    /// only be refused).
    pub cap: bool,
    pub cap_set: bool,
    /// How far (mm) the plane is moved along its normal from the one picked: dragged by its arrow
    /// ([`crate::plane_handle`]) or typed.
    pub shift: f64,
    shown: Option<Box<Shown>>,
    /// The slice being worked out beside the window (on a large design), the last one staying
    /// drawn meanwhile.
    pending: Option<std::sync::Arc<crate::scan_job::Job<Key, Sliced>>>,
}

impl Default for SliceSurface {
    fn default() -> Self {
        SliceSurface { keep: 0, cap: true, cap_set: false, shift: 0.0, shown: None, pending: None }
    }
}

/// What a slice was worked out for: the surface named, the plane, the side kept, the revision.
type Key = (Option<String>, String, usize, u64);

/// What the slice would do, and the surface's middle (to draw the plane at).
type Sliced = Result<(Slice, Vec3), String>;

#[derive(Clone, Debug)]
struct Shown {
    key: Key,
    result: Sliced,
}

pub fn start(_app: &SolveApp, id: &str) -> Option<(Kind, Vec<SelInput>)> {
    (id == "scan.slice_surface").then(|| {
        (
            Kind::ScanSliceSurface(SliceSurface::default()),
            vec![SelInput::new("Surface", BODIES, false), SelInput::new("Plane", PLANES | FACES, false)],
        )
    })
}

fn tr(id: &'static str) -> &'static str {
    solidcraft_ui_text::tr(id)
}

/// The surface chosen, if one is.
fn surface(inputs: &[SelInput]) -> Option<String> {
    items(inputs, 0).body_names().into_iter().next()
}

/// The plane chosen, as `scan.slice_surface` takes it: a plane by its name, or a flat face's.
fn plane(app: &SolveApp, shift: f64, inputs: &[SelInput]) -> Option<Value> {
    // Moved by its arrow: the plane picked, as origin and normal, that far along.
    if shift != 0.0 {
        let (origin, normal) = crate::plane_handle::picked(app, items(inputs, 1).first()?)?;
        return Some(crate::plane_handle::shifted(origin, normal, shift));
    }
    match items(inputs, 1).first()? {
        Sel::Plane { name, .. } => Some(json!(name)),
        Sel::Face { body, index, point } => {
            let (_, n) = crate::dialogs::planar_face(&app.session, body, *index)?;
            Some(json!({"origin": [point.x, point.y, point.z], "normal": [n.x, n.y, n.z]}))
        }
        _ => None,
    }
}

/// The slice of the surface `named` (else the one made last) by `plane`, keeping `keep`.
fn compute(s: &solidcraft_engine::Session, named: Option<&str>, plane: &Value, keep: Keep) -> Sliced {
    let cmd = "scan.slice_surface";
    slice::slice_target(s, named, cmd).and_then(|body| slice::sliced(s, &body, plane, keep, cmd)).map_err(|e| e.to_string()).map(|found| {
        let state = s.model.state();
        let b = state.body(&found.body).map(|b| b.body.outline_bounds());
        let middle = b.map_or(found.plane.origin, |b| (b.min + b.max) * 0.5);
        (found, middle)
    })
}

/// Work out the slice again when the choices or the design have changed: beside the window on a
/// large design (as Split does), the last slice staying drawn until the new one is there, so a
/// plane let go after a drag does not stop the window.
fn look(app: &SolveApp, k: &mut SliceSurface, inputs: &[SelInput]) {
    let Some(plane) = plane(app, k.shift, inputs) else {
        k.shown = None;
        k.pending = None;
        return;
    };
    let named = surface(inputs);
    let key = (named.clone(), plane.to_string(), k.keep, app.session.revision);
    if k.shown.as_ref().is_some_and(|s| s.key == key) {
        k.pending = None;
        return;
    }
    let keep = if k.keep == 1 { Keep::Back } else { Keep::Front };
    if crate::scan_job::beside_window(app) {
        if let Some(job) = k.pending.clone() {
            match job.poll() {
                crate::scan_job::Poll::Working if job.key == key => return,
                crate::scan_job::Poll::Done(result) if job.key == key => {
                    k.pending = None;
                    k.shown = Some(Box::new(Shown { key, result }));
                    return;
                }
                _ => k.pending = None,
            }
        }
        let (given, at) = (named.clone(), plane.clone());
        if let Some(job) = crate::scan_job::spawn(app, key.clone(), move |s| compute(s, given.as_deref(), &at, keep)) {
            k.pending = Some(std::sync::Arc::new(job));
            return;
        }
    }
    // A small design, or no thread to work on: here.
    let result = compute(&app.session, named.as_deref(), &plane, keep);
    k.shown = Some(Box::new(Shown { key, result }));
}

/// The dialog's rows (after the surface and plane inputs).
pub fn rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut SliceSurface, inputs: &[SelInput]) -> bool {
    look(app, k, inputs);
    let sides = [tr("ui.scan_slice_front"), tr("ui.scan_slice_back")];
    choice_row(ui, tr("ui.scan_slice_keep"), "scan_slice_keep", &mut k.keep, &sides);
    let (units, decimals) = (app.session.doc.units.clone(), app.preferences.length_decimals);
    form_row(ui, tr("ui.scan_slice_shift"), |ui| ui_kit::length_field(ui, &mut k.shift, &units, decimals));
    if !k.cap_set
        && let Some(Ok((found, _))) = k.shown.as_ref().map(|s| &s.result)
    {
        k.cap = !found.loops.is_empty();
    }
    let before = k.cap;
    form_row(ui, tr("ui.scan_slice_cap"), |ui| check(ui, &mut k.cap));
    if k.cap != before {
        k.cap_set = true;
    }
    match k.shown.as_ref().map(|s| &s.result) {
        Some(Ok((found, _))) => {
            let loops = found.loops.len().to_string();
            let line = format!("{} · {loops}", found.body);
            form_row(ui, tr("ui.scan_slice_loops"), |ui| ui_kit::text(ui, &line, ui_kit::Text::Cell));
            if k.cap && found.loops.is_empty() {
                ui_kit::text(ui, tr("ui.scan_slice_open"), ui_kit::Text::Report("scan_slice_open", true));
            }
        }
        Some(Err(why)) => {
            ui_kit::text(ui, &crate::dialogs::shown_error(why), ui_kit::Text::Report("scan_slice_error", true));
        }
        None => {}
    }
    ui_kit::text(ui, tr("ui.scan_slice_hint"), ui_kit::Text::Hint("scan_slice_hint"));
    if k.pending.is_some() {
        crate::scan_job::refining_note(ui, "scan_slice_refining");
    }
    false
}

/// What OK runs: the slice as shown.
pub fn commands(app: &SolveApp, k: &SliceSurface, inputs: &[SelInput]) -> Result<Vec<(String, Value)>, String> {
    let plane = plane(app, k.shift, inputs).ok_or_else(|| tr("ui.scan_slice_hint").to_owned())?;
    // The slice shown is for a plane since moved: OK waits for the one being worked out.
    if k.pending.is_some() {
        return Err(tr("ui.scan_refining").into());
    }
    let (found, _) = k.shown.as_ref().ok_or("still slicing")?.result.as_ref().map_err(Clone::clone)?;
    if k.cap && found.loops.is_empty() {
        return Err(tr("ui.scan_slice_open").into());
    }
    let keep = if k.keep == 1 { "back" } else { "front" };
    Ok(vec![("scan.slice_surface".into(), json!({"surface": found.body, "plane": plane, "keep": keep, "cap": k.cap}))])
}

/// The plane, square round the surface's middle, an arrow to the side kept, and the loops a cap
/// closes, over the picture.
pub(crate) fn draw(app: &SolveApp, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    let Some(Kind::ScanSliceSurface(k)) = app.dialog.as_ref().map(|d| &d.kind) else { return };
    let Some(Ok((found, middle))) = k.shown.as_ref().map(|s| &s.result) else { return };
    let t = solidcraft_theme::Tokens::get();
    let pl = &found.plane;
    let n = pl.normal();
    let centre = *middle - n * pl.height(*middle);
    // The plane itself, and its arrow to drag it along its normal: [`handle`].
    let side = if (found.keep - pl.origin).dot(n) >= 0.0 { n } else { -n };
    if let (Some(a), Some(b)) = (proj.to_screen(centre), proj.to_screen(centre + side * (0.25 * found.size))) {
        painter.arrow(a, b - a, egui::Stroke::new(2.0, t.accent));
    }
    for q in found.loops.iter().flatten().filter_map(|q| proj.to_screen(*q)) {
        painter.circle_filled(q, 3.0, t.accent);
    }
}

/// The plane's handle while the dialog is open: the plane picked, centred on the surface, with the
/// shift so far.
fn handle_plane(app: &SolveApp) -> Option<(crate::plane_handle::Plane, f64)> {
    let d = app.dialog.as_ref()?;
    let Kind::ScanSliceSurface(k) = &d.kind else { return None };
    let (origin, normal) = crate::plane_handle::picked(app, items(&d.inputs, 1).first()?)?;
    let Some(Ok((found, middle))) = k.shown.as_ref().map(|s| &s.result) else { return None };
    let centred = solidcraft_engine::cmd::scan::plane_handle::Plane { origin, normal }.centred_on(*middle)?;
    Some((crate::plane_handle::Plane { origin: centred.origin, normal: centred.normal, half: 0.6 * found.size }, k.shift))
}

/// A press on the plane's arrow drags the plane, not the view.
pub(crate) fn handle_contains(app: &SolveApp, proj: &crate::viewport::Proj, p: egui::Pos2) -> bool {
    handle_plane(app).is_some_and(|(plane, shift)| crate::plane_handle::contains_pointer(proj, &plane, shift, p))
}

/// Draw the plane and drag it along its normal; let go, the slice is worked out again there, once.
pub(crate) fn handle(app: &mut SolveApp, ui: &mut egui::Ui, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    let Some((plane, shift)) = handle_plane(app) else { return };
    if let Some(moved) = crate::plane_handle::show(app, ui, painter, proj, "slice", plane, shift)
        && let Some(Kind::ScanSliceSurface(k)) = app.dialog.as_mut().map(|d| &mut d.kind)
    {
        k.shift = moved;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A flat strip as an STL, so the design has a scan.
    fn strip_stl() -> String {
        "solid s\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 60 0 0\nvertex 60 60 0\nendloop\nendfacet\nendsolid s\n".into()
    }

    /// Four flat free forms round a square tube, merged: the XY plane picked, the dialog finds
    /// the one loop to cap before anything changes; OK caps the tube's end.
    #[test]
    fn the_plane_picked_shows_the_loop_to_cap_and_ok_caps_it() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("strip.stl");
        std::fs::write(&path, strip_stl()).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        for corners in [
            json!([[0, 0, -20], [20, 0, -20], [20, 0, 20], [0, 0, 20]]),
            json!([[20, 0, -20], [20, 20, -20], [20, 20, 20], [20, 0, 20]]),
            json!([[20, 20, -20], [0, 20, -20], [0, 20, 20], [20, 20, 20]]),
            json!([[0, 20, -20], [0, 0, -20], [0, 0, 20], [0, 20, 20]]),
        ] {
            h.app.run("scan.free_form", json!({"corners": corners, "fit": "off"})).unwrap();
        }
        h.app.run("scan.merge_surfaces", json!({})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
        h.app.start("scan.slice_surface");
        if let Some(d) = h.app.dialog.as_mut() {
            d.inputs[1].items.push(Sel::Plane { name: "XY".into(), feature: None });
        }
        h.frames(3);
        let Some(Kind::ScanSliceSurface(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the Slice Surface dialog") };
        let Some(Ok((found, _))) = k.shown.as_ref().map(|s| s.result.clone()) else {
            panic!("sliced: {:?}", k.shown.as_ref().map(|s| s.result.as_ref().err()))
        };
        assert_eq!((found.body.as_str(), found.loops.len()), ("FreeForm1", 1));
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().map(|d| d.error.clone()));
        let faces = h.app.session.model.state().body("FreeForm1").map(|b| b.body.face_count());
        assert_eq!(faces, Some(5), "four sides and a cap");
    }

    /// The plane's arrow drags it along its normal: let go, the slice is worked out again there,
    /// once; the plane sent is the one picked moved that far (scan audit X4: the plane could not
    /// be dragged).
    /// The merged square tube over a scan, seen from the front, with Slice Surface open on the XY
    /// plane: the arrow's tip, and 8 mm above it.
    fn tube_on_xy(h: &mut crate::scenario::Harness) -> (Vec3, Vec3) {
        let path = h.dir.join("strip.stl");
        std::fs::write(&path, strip_stl()).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        for corners in [
            json!([[0, 0, -20], [20, 0, -20], [20, 0, 20], [0, 0, 20]]),
            json!([[20, 0, -20], [20, 20, -20], [20, 20, 20], [20, 0, 20]]),
            json!([[20, 20, -20], [0, 20, -20], [0, 20, 20], [20, 20, 20]]),
            json!([[0, 20, -20], [0, 0, -20], [0, 0, 20], [0, 20, 20]]),
        ] {
            h.app.run("scan.free_form", json!({"corners": corners, "fit": "off"})).unwrap();
        }
        h.app.run("scan.merge_surfaces", json!({})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
        h.step(&json!({"view_anim": "front"})).unwrap();
        h.app.start("scan.slice_surface");
        if let Some(d) = h.app.dialog.as_mut() {
            d.inputs[1].items.push(Sel::Plane { name: "XY".into(), feature: None });
        }
        h.frames(3);
        let (plane, _) = handle_plane(&h.app).expect("the plane");
        let tip = plane.origin + plane.normal * (crate::plane_handle::ARROW * plane.half);
        (tip, tip + plane.normal * 8.0)
    }

    fn shown(h: &crate::scenario::Harness) -> (f64, Option<Slice>, bool) {
        let Some(Kind::ScanSliceSurface(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the dialog") };
        (k.shift, k.shown.as_ref().and_then(|s| s.result.as_ref().ok()).map(|(f, _)| f.clone()), k.pending.is_some())
    }

    #[test]
    fn the_planes_arrow_moves_the_slice() {
        let mut h = crate::scenario::Harness::new();
        let (tip, to) = tube_on_xy(&mut h);
        let handle = crate::plane_handle::handle_name("slice");
        assert!(crate::scenario::handle_at(&handle).is_some(), "the plane's arrow is drawn");
        // From the arrow's tip to 8 mm above it: the plane moves as far as the arrow is pulled.
        let cam = h.app.cam;
        h.step(&json!({"drag": [{"world": [tip.x, tip.y, tip.z]}, {"world": [to.x, to.y, to.z]}], "steps": 8})).unwrap();
        h.frames(3);
        assert_eq!(h.app.cam, cam, "dragging the arrow never moves the view");
        let (shift, found, _) = shown(&h);
        assert!((shift - 8.0).abs() < 1.0, "moved up about 8 mm: {shift}");
        let found = found.expect("sliced there");
        assert!((found.plane.origin.z - shift).abs() < 1e-6, "the plane sent is moved as far: {:?}", found.plane.origin);
        assert_eq!(found.loops.len(), 1, "still one loop round the strip");
    }

    /// Esc while the arrow is dragged ends the drag where it began: the plane is back at the shift
    /// it had, the dialog stays open (the drag takes the Esc before the dialog's Cancel), and the
    /// view never moved (scan audit #10).
    #[test]
    fn esc_during_the_arrows_drag_puts_the_plane_back() {
        let mut h = crate::scenario::Harness::new();
        let (tip, to) = tube_on_xy(&mut h);
        let cam = h.app.cam;
        let screen = |h: &mut crate::scenario::Harness, p: Vec3| {
            let at = h.at(&json!({"world": [p.x, p.y, p.z]})).unwrap();
            egui::pos2(at[0] as f32, at[1] as f32)
        };
        let (from, until) = (screen(&mut h, tip), screen(&mut h, to));
        let button =
            |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        h.frame_with(vec![egui::Event::PointerMoved(from)]);
        h.frame_with(vec![button(from, true)]);
        for i in 1..=8 {
            h.frame_with(vec![egui::Event::PointerMoved(from + (until - from) * (i as f32 / 8.0))]);
        }
        assert!(crate::plane_handle::dragging(), "the plane is being dragged");
        let escape = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        h.frame_with(vec![escape]);
        assert!(!crate::plane_handle::dragging(), "Esc ends the drag");
        h.frame_with(vec![button(until, false)]);
        h.frames(3);
        assert!(h.app.dialog.is_some(), "the dialog is still open: the drag took the Esc");
        let (shift, found, _) = shown(&h);
        assert_eq!(shift, 0.0, "the plane is back where the drag began");
        assert!(found.is_some_and(|f| f.plane.origin.z.abs() < 1e-9), "sliced where it was");
        assert_eq!(h.app.cam, cam, "the view never moved");
    }

    /// On a large design the slice is worked out beside the window once the arrow is let go: the
    /// last slice stays drawn (and OK waits) until the new one is there.
    #[test]
    fn on_a_large_design_the_slice_is_worked_out_beside_the_window() {
        let mut h = crate::scenario::Harness::new();
        let (tip, to) = tube_on_xy(&mut h);
        crate::scan_job::force(true);
        let gate = crate::scan_job::hold();
        h.step(&json!({"drag": [{"world": [tip.x, tip.y, tip.z]}, {"world": [to.x, to.y, to.z]}], "steps": 8})).unwrap();
        h.frames(2);
        let (shift, found, pending) = shown(&h);
        assert!((shift - 8.0).abs() < 1.0, "moved up about 8 mm: {shift}");
        assert!(pending, "worked out beside the window");
        assert!(found.is_some_and(|f| f.plane.origin.z.abs() < 1e-9), "the last slice stays drawn meanwhile");
        let inputs = h.app.dialog.as_ref().map(|d| d.inputs.clone()).unwrap();
        let Some(Kind::ScanSliceSurface(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the dialog") };
        assert!(commands(&h.app, k, &inputs).is_err(), "OK waits for the slice being worked out");
        gate.open();
        for _ in 0..400 {
            h.frames(1);
            if !shown(&h).2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        crate::scan_job::force(false);
        let (shift, found, pending) = shown(&h);
        assert!(!pending, "worked out");
        let found = found.expect("sliced there");
        assert!((found.plane.origin.z - shift).abs() < 1e-6, "the new slice is drawn: {:?}", found.plane.origin);
    }
}
