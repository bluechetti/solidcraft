//! Split Mesh (`scan.split`): pick what cuts the scan, a plane or a flat face, another body or
//! scan, a 3D sketch curve, a sketch's outline, or the scan itself where a shape is to be fitted,
//! and choose what to keep: both sides (the other a scan of its own), one side, or only the
//! crossing as 3D sketch curves. The cut is worked out before anything changes: the crossing is
//! drawn over the picture, the side that becomes a new scan, or goes, is marked on the scan, and
//! the dialog says how much is on each side; an envelope's slab is marked in its own colour. With
//! nothing picked, what is selected on the scan is parted from the rest along its edge. On a large
//! scan the cut is worked out beside the window, the last one staying drawn until the new one
//! arrives, so changing a value never stops the window.

use std::sync::Arc;

use serde_json::{Value, json};
use solidcraft_engine::Sel;
use solidcraft_engine::cmd::scan::split::{self, Keep, Planned};
use solidcraft_engine::geom::prelude::*;
use solidcraft_viewport_gpu::view::{CloudStyle, ColorMode, GpuCloud};

use crate::scan_job;

use crate::SolveApp;
use crate::dialogs::{Kind, check, form_row};
use crate::selection::{BODIES, FACES, PLANES, PROFILES, SKETCH_LINES, SelInput, items};
use crate::ui_kit::{self, choice_row};

/// The marks' id among the clouds the viewport draws.
const CLOUD_ID: u128 = crate::scan_overlay::Overlay::Split.id();

/// A mark's size on screen, in pixels.
const DOT_PIXELS: f32 = 3.0;

/// The shapes a click on the scan fits, in the dialog's order.
const KINDS: [&str; 5] = ["plane", "cylinder", "sphere", "cone", "torus"];

/// The painted triangles' version, one count for every thread: the marks are made on a worker thread (`scan_job::spawn`) and on the window thread, and a count kept by
/// each thread gave the same version twice, so the view kept the first colours it was given
/// (the renderer uploads a cloud again only for a new version; found by the Air session in Scan
/// Run's preview, 2026-11-30).
static VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The Split Mesh dialog's values (the cutter is its selection input).
#[derive(Clone, Debug, Default)]
pub struct SplitMesh {
    /// 0 both, 1 the positive side, 2 the negative side, 3 only the crossing as curves.
    pub keep: usize,
    /// The shape a click on the scan fits (index into [`KINDS`]).
    pub kind: usize,
    pub envelope: f64,
    pub offset: f64,
    /// Only the triangles facing the eye are cut.
    pub facing_only: bool,
    /// How far (mm) a plane cutter is moved along its normal from the one picked: dragged by its
    /// arrow ([`crate::plane_handle`]) or typed.
    pub shift: f64,
    /// Editing a Split step: the cutter it was saved with, in the world, used while nothing is
    /// picked (a plane moved by [`Self::shift`] as a picked one is).
    pub saved: Option<SavedCutter>,
    /// And the way its cut faced, in the world, used while Facing Only stays ticked.
    pub saved_facing: Option<cad_values::Vec3>,
    shown: Option<Box<Shown>>,
    pending: Option<Arc<scan_job::Job<String, Result<Marked, String>>>>,
}

/// A Split step's cutter as the dialog shows it again, in the world.
#[derive(Clone, Debug, PartialEq)]
pub enum SavedCutter {
    Plane { origin: cad_values::Vec3, normal: cad_values::Vec3 },
    Curve { points: Vec<cad_values::Vec3>, closed: bool },
}

impl SavedCutter {
    /// The cutter as `scan.split` takes it, a plane moved `shift` along its normal.
    fn param(&self, shift: f64) -> Value {
        match self {
            SavedCutter::Plane { origin, normal } => json!({"plane": crate::plane_handle::shifted(*origin, *normal, shift)}),
            SavedCutter::Curve { points, closed } => {
                json!({"curve": {"points": points.iter().map(|q| [q.x, q.y, q.z]).collect::<Vec<_>>(), "closed": closed}})
            }
        }
    }
}

/// The Split dialog set to the Split `step` being edited: its cutter and facing turned from the
/// scan's own frame into the world by `frame` (where the scan's component is placed, as the
/// command turned them the other way), the side it kept (Both when it made the other side a scan),
/// its envelope and its ribbon.
pub fn refill(k: &mut SplitMesh, step: &solidcraft_engine::doc::scan_clean::CleanStep, frame: Option<&solidcraft_engine::doc::Mat>) {
    use solidcraft_engine::doc::scan_clean::{CleanStep, SplitCutter};
    let CleanStep::Split { cutter, keep, envelope, facing, other, .. } = step else { return };
    let point = |q: &[f64; 3]| {
        let q = cad_values::Vec3::new(q[0], q[1], q[2]);
        frame.map_or(q, |m| solidcraft_engine::doc::apply_point(m, q))
    };
    let way = |v: &[f64; 3]| {
        let v = cad_values::Vec3::new(v[0], v[1], v[2]);
        let v = frame.map_or(v, |m| solidcraft_engine::doc::apply_vector(m, v));
        v.normalized().unwrap_or(v)
    };
    k.saved = Some(match cutter {
        SplitCutter::Plane { point: at, normal } => SavedCutter::Plane { origin: point(at), normal: way(normal) },
        SplitCutter::Curve { points, closed, ribbon, .. } => {
            k.offset = ribbon.unwrap_or(0.0);
            SavedCutter::Curve { points: points.iter().map(point).collect(), closed: *closed }
        }
    });
    // Both when the step made the other side a scan of its own.
    k.keep = match (*keep > 0, other.is_some()) {
        (true, true) => 0,
        (true, false) => 1,
        (false, _) => 2,
    };
    k.envelope = *envelope;
    k.saved_facing = facing.as_ref().map(way);
    k.facing_only = k.saved_facing.is_some();
    k.shift = 0.0;
}

#[derive(Clone, Debug)]
struct Shown {
    key: String,
    result: Result<Marked, String>,
}

#[derive(Clone, Debug)]
struct Marked {
    planned: Arc<Planned>,
    version: u64,
    /// The painted triangles, for `keep`.
    dots: Arc<Vec<u8>>,
    keep: usize,
}

pub fn start(_app: &SolveApp, id: &str) -> Option<(Kind, Vec<SelInput>)> {
    (id == "scan.split")
        .then(|| (Kind::ScanSplit(SplitMesh::default()), vec![SelInput::new("Cutter", PLANES | FACES | BODIES | SKETCH_LINES | PROFILES, false)]))
}

fn tr(id: &'static str) -> &'static str {
    solidcraft_ui_text::tr(id)
}

/// The scan the dialog cuts: the selected or only one.
fn target(app: &SolveApp) -> Option<String> {
    solidcraft_engine::cmd::scan::mesh_body_name(&app.session, None, "scan.split").ok()
}

/// Whether the pick is on the scan itself, so a shape is fitted there.
fn on_scan(app: &SolveApp, inputs: &[SelInput]) -> bool {
    matches!(items(inputs, 0).first(), Some(Sel::Face { body, .. }) if Some(body) == target(app).as_ref())
}

/// The cutter picked, as `scan.split` takes it.
fn cutter(app: &SolveApp, k: &SplitMesh, inputs: &[SelInput]) -> Option<Value> {
    let s = &app.session;
    // Nothing picked: what is selected on the scan, if anything.
    let Some(first) = items(inputs, 0).first() else {
        // Editing a Split step: the cutter it was saved with.
        if let Some(saved) = &k.saved {
            return Some(saved.param(k.shift));
        }
        return solidcraft_engine::cmd::scan::select::selected(s).filter(|k| k.count > 0).map(|_| json!({"selection": true}));
    };
    let scan = target(app)?;
    let sketch_is_3d = |id: u64| s.model.state().sketch(id).is_some_and(|sk| sk.sketch.view.three_d);
    // A plane moved by its arrow: the plane picked, as origin and normal, that far along.
    let flat_face = |body: &str| !s.model.state().body(body).is_some_and(|b| b.body.is_mesh());
    let moved = match first {
        Sel::Plane { .. } => true,
        Sel::Face { body, .. } => *body != scan && flat_face(body),
        _ => false,
    };
    if moved
        && k.shift != 0.0
        && let Some((origin, normal)) = crate::plane_handle::picked(app, first)
    {
        return Some(json!({"plane": crate::plane_handle::shifted(origin, normal, k.shift)}));
    }
    Some(match first {
        Sel::Plane { name, .. } => json!({"plane": name}),
        Sel::Face { body, point, .. } if *body == scan => {
            json!({"shape": {"kind": KINDS[k.kind.min(KINDS.len() - 1)], "at": [point.x, point.y, point.z]}})
        }
        Sel::Face { body, index, point } => match crate::dialogs::planar_face(s, body, *index) {
            Some((_, n)) if !s.model.state().body(body).is_some_and(|b| b.body.is_mesh()) => {
                json!({"plane": {"origin": [point.x, point.y, point.z], "normal": [n.x, n.y, n.z]}})
            }
            _ => json!({"cutter": body}),
        },
        Sel::Body { name } if *name != scan => json!({"cutter": name}),
        Sel::ExternalSketchCurve { sketch, id } if sketch_is_3d(*sketch) => json!({"curve": {"sketch": sketch, "curve": id}}),
        Sel::ExternalSketchCurve { sketch, .. } | Sel::Profile { sketch, .. } => json!({"sketch": sketch}),
        _ => return None,
    })
}

/// What OK sends, from the choices.
fn params(app: &SolveApp, k: &SplitMesh, inputs: &[SelInput]) -> Option<Value> {
    let mut p = cutter(app, k, inputs)?;
    if p.get("selection").is_none() {
        p["body"] = json!(target(app)?);
    }
    p["keep"] = json!(["both", "front", "back", "curves"][k.keep.min(3)]);
    if k.envelope > 0.0 && k.keep != 3 {
        p["envelope"] = json!(format!("{} mm", k.envelope));
    }
    let reaches = p.get("curve").is_some() || p.get("sketch").is_some();
    if reaches && k.offset > 0.0 {
        p["offset"] = json!(format!("{} mm", k.offset));
    }
    if k.facing_only {
        // To about 3°: a view turned a little does not cut again. A step edited keeps its own.
        let r = |x: f64| (x * 20.0).round() / 20.0;
        p["facing"] = match k.saved_facing {
            Some(f) => json!([f.x, f.y, f.z]),
            None => {
                let back = app.cam.back();
                json!([r(back.x), r(back.y), r(back.z)])
            }
        };
    }
    Some(p)
}

/// Work the cut out again when the choices or the design have changed.
fn look(app: &SolveApp, k: &mut SplitMesh, inputs: &[SelInput]) {
    let _span = solidcraft_profile::span("view", "split look");
    let Some(p) = params(app, k, inputs) else {
        k.shown = None;
        k.pending = None;
        return;
    };
    // The keep does not change the cut, only what is marked.
    let key = format!("{p}|{}|{}", app.session.revision, solidcraft_engine::cmd::scan::select::stamp(&app.session));
    if k.shown.as_ref().is_some_and(|s| s.key == key) {
        k.pending = None;
        return;
    }
    let (colours, keep) = (Colours::now(), k.keep);
    if scan_job::beside_window(app) {
        if let Some(job) = k.pending.clone() {
            match job.poll() {
                scan_job::Poll::Working if job.key == key => return,
                scan_job::Poll::Done(result) if job.key == key => {
                    k.pending = None;
                    // The keep may have changed while it worked.
                    let result = result.map(|mut m| {
                        if m.keep != k.keep {
                            remark(&mut m, k.keep, &Colours::now());
                        }
                        m
                    });
                    k.shown = Some(Box::new(Shown { key, result }));
                    return;
                }
                _ => k.pending = None,
            }
        }
        let given = p.clone();
        if let Some(job) = scan_job::spawn(app, key.clone(), move |s| compute(s, &given, keep, &colours)) {
            k.pending = Some(Arc::new(job));
            return;
        }
    }
    let result = compute(&app.session, &p, keep, &colours);
    k.shown = Some(Box::new(Shown { key, result }));
}

/// The cut `p` makes, and its marks for `keep`.
fn compute(s: &solidcraft_engine::Session, p: &Value, keep: usize, colours: &Colours) -> Result<Marked, String> {
    let _span = solidcraft_profile::span("view", "split compute");
    let planned = split::plan(s, p, "scan.split").map_err(|e| e.to_string())?;
    let mut m = Marked { planned: Arc::new(planned), version: 0, dots: crate::scan_dots::none(), keep };
    remark(&mut m, keep, colours);
    Ok(m)
}

/// The marks' colours, read on the window's thread (the theme is its own).
#[derive(Clone, Copy, Debug)]
struct Colours {
    accent: [u8; 3],
    goes: [u8; 3],
    slab: [u8; 3],
}

impl Colours {
    fn now() -> Colours {
        let t = solidcraft_theme::Tokens::get();
        let rgb = |c: [f32; 3]| c.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8);
        let accent = t.accent.to_array();
        Colours { accent: [accent[0], accent[1], accent[2]], goes: rgb(t.analysis.draft[2]), slab: rgb(t.analysis.draft[1]) }
    }
}

/// Paint the marks again for `keep`.
fn remark(m: &mut Marked, keep: usize, colours: &Colours) {
    m.keep = keep;
    m.dots = Arc::new(marks(&m.planned, keep, colours));
    m.version = VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
}

/// The triangles painted on the scan: the side a new scan takes (with both) or the side that goes
/// (with one side kept), and the envelope's slab.
fn marks(planned: &Planned, keep: usize, colours: &Colours) -> Vec<u8> {
    let (marked, colour) = match keep {
        0 => (-1, colours.accent),
        1 => (-1, colours.goes),
        2 => (1, colours.goes),
        _ => return Vec::new(),
    };
    let cut = &planned.cut;
    let painted = cut.side.iter().filter(|&&side| side == marked || side == 0).count();
    // At most the most a colouring paints: every so many triangles past that.
    let step = painted.div_ceil(crate::scan_dots::PAINT_MOST).max(1);
    let mut out = Vec::new();
    let lifts = crate::scan_dots::PaintLifts::of(&cut.positions, &cut.triangles);
    let sides = cut.triangles.iter().zip(&cut.side).filter(|(_, side)| **side == marked || **side == 0);
    for (tri, &side) in sides.step_by(step) {
        let rgb = if side == 0 { colours.slab } else { colour };
        lifts.paint(&mut out, &cut.positions, *tri, 0.0, rgb);
    }
    out
}

/// The dialog's rows (after the cutter input).
pub fn rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut SplitMesh, inputs: &[SelInput]) -> bool {
    if on_scan(app, inputs) {
        let kinds = [
            tr("ui.scan_split_plane"),
            tr("ui.scan_split_cylinder"),
            tr("ui.scan_split_sphere"),
            tr("ui.scan_split_cone"),
            tr("ui.scan_split_torus"),
        ];
        choice_row(ui, tr("ui.scan_split_fit"), "scan_split_fit", &mut k.kind, &kinds);
    }
    look(app, k, inputs);
    // Editing a Split step with nothing picked: say it cuts where it did.
    if items(inputs, 0).is_empty()
        && let Some(saved) = &k.saved
    {
        let note = match saved {
            SavedCutter::Plane { .. } => "ui.scan_split_saved_plane",
            SavedCutter::Curve { .. } => "ui.scan_split_saved_curve",
        };
        ui_kit::text(ui, tr(note), ui_kit::Text::Note("scan_split_saved"));
    }
    let names = k.shown.as_ref().and_then(|s| s.result.as_ref().ok()).map(|m| m.planned.sides.names());
    let side = |name: &str| {
        tr(match name {
            "behind" => "ui.scan_split_behind",
            "inside" => "ui.scan_split_inside",
            "outside" => "ui.scan_split_outside",
            "right" => "ui.scan_split_right",
            "left" => "ui.scan_split_left",
            "selected" => "ui.scan_split_selected",
            "rest" => "ui.scan_split_rest",
            _ => "ui.scan_split_in_front",
        })
    };
    let (negative, positive) = names.map_or((tr("ui.scan_split_behind"), tr("ui.scan_split_in_front")), |(n, p)| (side(n), side(p)));
    let keeps = [tr("ui.scan_split_both"), positive, negative, tr("ui.scan_split_curves")];
    let before = k.keep;
    choice_row(ui, tr("ui.scan_split_keep"), "scan_split_keep", &mut k.keep, &keeps);
    if k.keep != before {
        // The marks follow the keep; the cut stays.
        if let Some(Ok(m)) = k.shown.as_mut().map(|s| &mut s.result) {
            remark(m, k.keep, &Colours::now());
        }
    }
    let (units, decimals) = (app.session.doc.units.clone(), app.preferences.length_decimals);
    if k.keep != 3 {
        form_row(ui, tr("ui.scan_split_envelope"), |ui| ui_kit::length_field(ui, &mut k.envelope, &units, decimals));
        k.envelope = k.envelope.max(0.0);
    }
    if params(app, k, inputs).is_some_and(|p| p.get("curve").is_some() || p.get("sketch").is_some()) {
        form_row(ui, tr("ui.scan_split_offset"), |ui| ui_kit::length_field(ui, &mut k.offset, &units, decimals));
        k.offset = k.offset.max(0.0);
    }
    if params(app, k, inputs).is_some_and(|p| p.get("plane").is_some()) {
        form_row(ui, tr("ui.scan_slice_shift"), |ui| ui_kit::length_field(ui, &mut k.shift, &units, decimals));
    }
    form_row(ui, tr("ui.scan_split_facing"), |ui| check(ui, &mut k.facing_only));
    if k.pending.is_some() {
        scan_job::refining_note(ui, "scan_split_refining");
    }
    match k.shown.as_ref().map(|s| &s.result) {
        Some(Ok(m)) => {
            let cut = &m.planned.cut;
            let runs = cut.runs();
            let line = solidcraft_ui_text::format(
                "ui.scan_split_found",
                &[
                    ("negative", negative),
                    ("below", &cut.count(-1).to_string()),
                    ("positive", positive),
                    ("above", &cut.count(1).to_string()),
                    ("runs", &runs.len().to_string()),
                    ("length", &format!("{:.1}", cut.length)),
                ],
            );
            ui_kit::text(ui, &line, ui_kit::Text::Note("scan_split_found"));
            if cut.count(0) > 0 {
                let slab = solidcraft_ui_text::format("ui.scan_split_slab", &[("triangles", &cut.count(0).to_string())]);
                ui_kit::text(ui, &slab, ui_kit::Text::Note("scan_split_slab"));
            }
            if cut.carried_on {
                ui_kit::text(ui, tr("ui.scan_split_carried_on"), ui_kit::Text::Hint("scan_split_carried_on"));
            }
        }
        Some(Err(why)) => {
            ui_kit::text(ui, &crate::dialogs::shown_error(why), ui_kit::Text::Report("scan_split_error", true));
        }
        None => {
            ui_kit::text(ui, tr("ui.scan_split_hint"), ui_kit::Text::Hint("scan_split_hint"));
        }
    }
    false
}

/// What OK runs: the split as shown.
pub fn commands(app: &SolveApp, k: &SplitMesh, inputs: &[SelInput]) -> Result<Vec<(String, Value)>, String> {
    let p = params(app, k, inputs).ok_or_else(|| tr("ui.scan_split_hint").to_owned())?;
    k.shown.as_ref().ok_or("still cutting")?.result.as_ref().map_err(Clone::clone)?;
    Keep::parse(p.get("keep").and_then(Value::as_str), "scan.split").map_err(|e| e.to_string())?;
    Ok(vec![("scan.split".into(), p)])
}

/// The crossing, over the picture, while the dialog is open.
pub(crate) fn draw(app: &SolveApp, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    let Some(Kind::ScanSplit(k)) = app.dialog.as_ref().map(|d| &d.kind) else { return };
    let Some(Ok(m)) = k.shown.as_ref().map(|s| &s.result) else { return };
    let t = solidcraft_theme::Tokens::get();
    let stroke = egui::Stroke::new(2.0, t.accent);
    // At most some tens of thousands of pieces drawn: a long cut on a vast scan is thinned.
    let segments = &m.planned.cut.segments;
    let step = (segments.len() / 40_000).max(1);
    for [a, b] in segments.iter().step_by(step) {
        if let (Some(a), Some(b)) = (proj.to_screen(*a), proj.to_screen(*b)) {
            painter.line_segment([a, b], stroke);
        }
    }
}

/// The sides marked for the GPU viewport while the dialog is open.
pub(crate) fn gpu_marks(app: &SolveApp) -> Option<GpuCloud> {
    let Some(Kind::ScanSplit(k)) = app.dialog.as_ref().map(|d| &d.kind) else { return None };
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

/// A point the scan's cut runs through, for tests: its first run's first point.
/// The cutter plane's handle while the dialog is open: the plane picked, centred on the scan, with
/// the shift so far. Only for a plane cutter (a construction plane or a flat face of a part).
fn handle_plane(app: &SolveApp) -> Option<(crate::plane_handle::Plane, f64)> {
    let d = app.dialog.as_ref()?;
    let Kind::ScanSplit(k) = &d.kind else { return None };
    let scan = target(app)?;
    let (origin, normal) = match (items(&d.inputs, 0).first(), &k.saved) {
        (Some(Sel::Face { body, .. }), _) if *body == scan => return None,
        (Some(first), _) => crate::plane_handle::picked(app, first)?,
        // Editing a Split step cut by a plane: its plane.
        (None, Some(SavedCutter::Plane { origin, normal })) => (*origin, *normal),
        (None, _) => return None,
    };
    let b = scan_bounds(app, &scan)?;
    let middle = (b.min + b.max) * 0.5;
    let size = (b.max - b.min).len();
    let centred = solidcraft_engine::cmd::scan::plane_handle::Plane { origin, normal }.centred_on(middle)?;
    Some((crate::plane_handle::Plane { origin: centred.origin, normal: centred.normal, half: 0.4 * size }, k.shift))
}

thread_local! {
    /// The scan's box, by its mesh: read once, not every frame (on a 2.5 million triangle scan the
    /// handle's box walked 1.25 million points several times a frame).
    static BOUNDS: std::cell::RefCell<Option<(usize, usize, solidcraft_engine::geom::Aabb3)>> = const { std::cell::RefCell::new(None) };
}

/// The box of the scan `name` as shown, kept while its mesh is the same.
fn scan_bounds(app: &SolveApp, name: &str) -> Option<solidcraft_engine::geom::Aabb3> {
    let mesh = solidcraft_engine::cmd::scan::shown_mesh(&app.session, name)?;
    let key = (mesh.positions.as_ptr() as usize, mesh.positions.len());
    if let Some(b) = BOUNDS.with(|c| c.borrow().filter(|(p, n, _)| (*p, *n) == key).map(|(.., b)| b)) {
        return Some(b);
    }
    let mut b = solidcraft_engine::geom::Aabb3::EMPTY;
    for p in &mesh.positions {
        b.add(*p);
    }
    BOUNDS.with(|c| *c.borrow_mut() = Some((key.0, key.1, b)));
    Some(b)
}

/// The envelope's handle (scan audit X4: Split's envelope had none): a small square at the side of
/// the cutter plane, on the slab's face in front, its arrow dragging that face out or in, so the
/// envelope is half as far each side. Not while only the crossing is kept (no envelope then).
fn envelope_plane(app: &SolveApp) -> Option<(crate::plane_handle::Plane, f64)> {
    let (plane, shift) = handle_plane(app)?;
    let Some(Kind::ScanSplit(k)) = app.dialog.as_ref().map(|d| &d.kind) else { return None };
    if k.keep == 3 {
        return None;
    }
    let cutter = solidcraft_engine::cmd::scan::plane_handle::Plane { origin: plane.origin, normal: plane.normal };
    let at = cutter.shifted(shift)?.beside(ENVELOPE_AT * plane.half)?;
    Some((crate::plane_handle::Plane { origin: at.origin, normal: at.normal, half: ENVELOPE_HALF * plane.half }, k.envelope / 2.0))
}

/// Where the envelope's square sits from the plane's middle, and its half side, against the cutter
/// plane's half side: off the cutter's own arrow, so each is taken on its own.
const ENVELOPE_AT: f64 = 0.8;
const ENVELOPE_HALF: f64 = 0.2;

/// A press on the cutter plane's arrow, or the envelope's, drags it, not the view.
pub(crate) fn handle_contains(app: &SolveApp, proj: &crate::viewport::Proj, p: egui::Pos2) -> bool {
    handle_plane(app).is_some_and(|(plane, shift)| crate::plane_handle::contains_pointer(proj, &plane, shift, p))
        || envelope_plane(app).is_some_and(|(plane, half)| crate::plane_handle::contains_pointer(proj, &plane, half, p))
}

/// Draw the cutter plane and drag it along its normal; let go, the cut is worked out again there,
/// once (beside the window on a large scan, as any change of choice is).
pub(crate) fn handle(app: &mut SolveApp, ui: &mut egui::Ui, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    let Some((plane, shift)) = handle_plane(app) else { return };
    if let Some(moved) = crate::plane_handle::show(app, ui, painter, proj, "split", plane, shift)
        && let Some(Kind::ScanSplit(k)) = app.dialog.as_mut().map(|d| &mut d.kind)
    {
        k.shift = moved;
    }
    let Some((plane, half)) = envelope_plane(app) else { return };
    if let Some(moved) = crate::plane_handle::show(app, ui, painter, proj, "split_envelope", plane, half)
        && let Some(Kind::ScanSplit(k)) = app.dialog.as_mut().map(|d| &mut d.kind)
    {
        k.envelope = (2.0 * moved).max(0.0);
    }
}

#[cfg(test)]
fn first_crossing(app: &SolveApp) -> Option<cad_values::Vec3> {
    let Some(Kind::ScanSplit(k)) = app.dialog.as_ref().map(|d| &d.kind) else { return None };
    let m = k.shown.as_ref()?.result.as_ref().ok()?;
    m.planned.cut.segments.first().map(|s| s[0])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A box of 40 × 30 × 20 as an STL of 12 facets.
    fn box_stl() -> String {
        let p = |i: u32| [if i & 1 == 0 { 0.0 } else { 40.0 }, if i & 2 == 0 { 0.0 } else { 30.0 }, if i & 4 == 0 { 0.0 } else { 20.0 }];
        let tris =
            [[0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]];
        let mut out = String::from("solid b\n");
        for t in tris {
            out.push_str("facet normal 0 0 0\nouter loop\n");
            for i in t {
                let [x, y, z] = p(i);
                out.push_str(&format!("vertex {x} {y} {z}\n"));
            }
            out.push_str("endloop\nendfacet\n");
        }
        out.push_str("endsolid b\n");
        out
    }

    /// A box of 40 × 30 × 20 as an STL, each side cut into `n` × `n` squares: fine enough for a
    /// clean step to change it.
    fn grid_box_stl(n: u32) -> String {
        let size = [40.0f64, 30.0, 20.0];
        let mut out = String::from("solid b\n");
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for high in [false, true] {
                let at = |i: u32, j: u32| {
                    let mut c = [0.0; 3];
                    if high {
                        c[axis] = size[axis];
                    }
                    c[u] = size[u] * f64::from(i) / f64::from(n);
                    c[v] = size[v] * f64::from(j) / f64::from(n);
                    c
                };
                for i in 0..n {
                    for j in 0..n {
                        for tri in [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]] {
                            out.push_str("facet normal 0 0 0\nouter loop\n");
                            for [x, y, z] in tri {
                                out.push_str(&format!("vertex {x} {y} {z}\n"));
                            }
                            out.push_str("endloop\nendfacet\n");
                        }
                    }
                }
            }
        }
        out.push_str("endsolid b\n");
        out
    }

    /// The scans in the design, by name, and their triangles.
    fn scans(h: &crate::scenario::Harness) -> Vec<(String, usize)> {
        let state = h.app.session.model.state();
        state.bodies.iter().filter_map(|b| Some((b.name.clone(), b.body.triangle_mesh().filter(|_| b.body.is_mesh())?.1.len()))).collect()
    }

    /// Editing a Split step (a scan reduced, then cut) from the timeline opens Split Mesh on the
    /// plane and the side it was saved with, the crossing drawn there; OK unchanged makes the same
    /// scan again, still one step. It opened on nothing picked, so OK cut nothing (or what was
    /// selected) instead.
    #[test]
    fn editing_a_split_step_shows_its_plane_and_side_and_ok_unchanged_keeps_it() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("block.stl");
        std::fs::write(&path, grid_box_stl(8)).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.run("scan.reduce", json!({"ratio": 0.5})).unwrap();
        let r = h.app.run("scan.split", json!({"plane": {"origin": [0, 0, 8], "normal": [0, 0, 1]}, "keep": "back"})).unwrap();
        let step = r["feature"].as_u64().expect("a Split step");
        h.app.run("select.clear", json!({})).unwrap();
        let (features, before) = (h.app.session.doc.features.len(), scans(&h));
        assert_eq!(before.len(), 1, "{before:?}");

        h.app.edit_feature(step);
        h.frames(3);
        let Some(Kind::ScanSplit(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("Split Mesh opens") };
        let Some(SavedCutter::Plane { origin, normal }) = k.saved else { panic!("the plane saved: {:?}", k.saved) };
        assert!((origin.z - 8.0).abs() < 1e-9 && (normal.z - 1.0).abs() < 1e-9, "the plane Z = 8: {origin:?} {normal:?}");
        assert_eq!(k.keep, 2, "the side behind it kept");
        let at = first_crossing(&h.app).expect("the cut worked out");
        assert!((at.z - 8.0).abs() < 1e-6, "on the saved plane: {at:?}");
        assert!(crate::scenario::rect_of("dialog:note:scan_split_saved").is_some(), "the dialog says it cuts where it did");

        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().map(|d| d.error.clone()));
        assert_eq!(scans(&h), before, "the same scan, as many triangles");
        assert_eq!(h.app.session.doc.features.len(), features, "still one step");
        assert!(matches!(
            h.app.session.doc.feature(step).map(|f| &f.kind),
            Some(solidcraft_engine::doc::FeatureKind::ScanClean { step: solidcraft_engine::doc::scan_clean::CleanStep::Split { keep: -1, .. }, .. })
        ));
    }

    /// The lowest and highest Z of the scan `name`.
    fn heights(h: &crate::scenario::Harness, name: &str) -> (f64, f64) {
        let state = h.app.session.model.state();
        let (positions, _) = state.body(name).and_then(|b| b.body.triangle_mesh()).expect("the scan");
        positions.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.z), hi.max(p.z)))
    }

    /// Both sides kept of a cleaned scan: the scan keeps the side in front as a Split step, and the
    /// side behind becomes a scan of its own. Editing the step opens on Both; the plane moved up 4
    /// mm by its arrow's value and OK, both sides follow the new cut, still two scans and one step.
    /// The other side's scan was left as it was first cut (its top at Z = 8).
    #[test]
    fn editing_a_both_split_moves_both_sides() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("block.stl");
        std::fs::write(&path, grid_box_stl(8)).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.run("scan.reduce", json!({"ratio": 0.5})).unwrap();
        let r = h.app.run("scan.split", json!({"plane": {"origin": [0, 0, 8], "normal": [0, 0, 1]}, "keep": "both"})).unwrap();
        let step = r["feature"].as_u64().expect("a Split step");
        let scan = r["body"].as_str().unwrap().to_owned();
        let other = r["made"][0]["body"].as_str().expect("the other side, a scan of its own").to_owned();
        h.app.run("select.clear", json!({})).unwrap();
        assert!((heights(&h, &scan).0 - 8.0).abs() < 1e-6 && (heights(&h, &other).1 - 8.0).abs() < 1e-6, "cut at Z = 8");
        let features = h.app.session.doc.features.len();

        h.app.edit_feature(step);
        h.frames(3);
        if let Some(Kind::ScanSplit(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
            assert_eq!(k.keep, 0, "Both");
            k.shift = 4.0;
        }
        h.frames(3);
        let at = first_crossing(&h.app).expect("the cut worked out again");
        assert!((at.z - 12.0).abs() < 1e-6, "on the moved plane: {at:?}");
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().map(|d| d.error.clone()));
        let names: Vec<String> = scans(&h).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names.len(), 2, "the scan and the other side, no third: {names:?}");
        assert!((heights(&h, &scan).0 - 12.0).abs() < 1e-6, "the scan's side starts at the new cut: {:?}", heights(&h, &scan));
        assert!((heights(&h, &other).1 - 12.0).abs() < 1e-6, "the other side's scan reaches the new cut: {:?}", heights(&h, &other));
        assert_eq!(h.app.session.doc.features.len(), features, "still one step and one other scan");
    }

    /// A construction plane picked: the crossing is worked out and drawn before anything
    /// changes, the side a new scan takes is marked; OK splits the scan in two.
    #[test]
    fn a_plane_picked_shows_the_cut_and_ok_splits_the_scan() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("block.stl");
        std::fs::write(&path, box_stl()).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.run("construct.plane.offset", json!({"base": "XY", "offset": 8, "name": "Cut Here"})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
        h.app.start("scan.split");
        if let Some(d) = h.app.dialog.as_mut() {
            d.inputs[0].items.push(Sel::Plane { name: "Cut Here".into(), feature: None });
        }
        h.frames(3);
        let at = first_crossing(&h.app).expect("the cut is worked out");
        assert!((at.z - 8.0).abs() < 1e-6, "on the plane: {at:?}");
        assert!(gpu_marks(&h.app).is_some_and(|m| !m.triangles.is_empty()), "the side below is painted");
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().map(|d| d.error.clone()));
        let scans = h.app.session.model.state().bodies.iter().filter(|b| b.body.is_mesh()).count();
        assert_eq!(scans, 2, "the scan and the side behind the plane");
    }

    /// The envelope's arrow, at the side of the cutter plane, drags the slab's thickness: let go,
    /// the cut is worked out again with that envelope, a slab of its own painted between two cuts
    /// (scan audit X4: Split's envelope had no handle).
    #[test]
    fn the_envelopes_arrow_sets_its_thickness() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("block.stl");
        std::fs::write(&path, box_stl()).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.run("construct.plane.offset", json!({"base": "XY", "offset": 8, "name": "Cut Here"})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
        h.step(&json!({"view_anim": "front"})).unwrap();
        h.app.start("scan.split");
        if let Some(d) = h.app.dialog.as_mut() {
            d.inputs[0].items.push(Sel::Plane { name: "Cut Here".into(), feature: None });
        }
        h.frames(3);
        let (plane, half) = envelope_plane(&h.app).expect("the envelope's handle");
        assert_eq!(half, 0.0, "no envelope yet");
        let tip = plane.origin + plane.normal * (crate::plane_handle::ARROW * plane.half);
        let to = tip + plane.normal * 3.0;
        let cam = h.app.cam;
        h.step(&json!({"drag": [{"world": [tip.x, tip.y, tip.z]}, {"world": [to.x, to.y, to.z]}], "steps": 8})).unwrap();
        h.frames(3);
        assert_eq!(h.app.cam, cam, "dragging the arrow never moves the view");
        let Some(Kind::ScanSplit(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the dialog") };
        assert!((k.envelope - 6.0).abs() < 2.0, "about 3 mm each side: {}", k.envelope);
        assert_eq!(k.shift, 0.0, "the cut itself stays");
        let Some(Ok(m)) = k.shown.as_ref().map(|s| &s.result) else { panic!("worked out again") };
        assert!(m.planned.cut.side.contains(&0), "a slab between the two cuts");
    }

    /// The cutter plane's arrow drags the cut along the plane's normal: let go, the crossing is
    /// worked out again there and OK cuts there (scan audit X4: Split Mesh had no handle).
    #[test]
    fn the_cutter_planes_arrow_moves_the_cut() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("block.stl");
        std::fs::write(&path, box_stl()).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.run("construct.plane.offset", json!({"base": "XY", "offset": 8, "name": "Cut Here"})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
        h.step(&json!({"view_anim": "front"})).unwrap();
        h.app.start("scan.split");
        if let Some(d) = h.app.dialog.as_mut() {
            d.inputs[0].items.push(Sel::Plane { name: "Cut Here".into(), feature: None });
        }
        h.frames(3);
        let (plane, _) = handle_plane(&h.app).expect("the cutter plane's handle");
        let tip = plane.origin + plane.normal * (crate::plane_handle::ARROW * plane.half);
        let to = tip + plane.normal * 5.0;
        let cam = h.app.cam;
        h.step(&json!({"drag": [{"world": [tip.x, tip.y, tip.z]}, {"world": [to.x, to.y, to.z]}], "steps": 8})).unwrap();
        h.frames(3);
        assert_eq!(h.app.cam, cam, "dragging the arrow never moves the view");
        let Some(Kind::ScanSplit(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the dialog") };
        let shift = k.shift;
        assert!((shift - 5.0).abs() < 1.0, "moved up about 5 mm: {shift}");
        let at = first_crossing(&h.app).expect("the cut worked out again");
        assert!((at.z - (8.0 + shift)).abs() < 1e-6, "the crossing on the moved plane: {at:?}");
    }

    /// On a large scan the cut is worked out beside the window: the window goes on, the dialog says
    /// Refining…, and the cut arrives as it would have here.
    #[test]
    fn on_a_large_scan_the_cut_is_worked_out_beside_the_window() {
        crate::scan_job::force(true);
        let gate = crate::scan_job::hold();
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("block.stl");
        std::fs::write(&path, box_stl()).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.run("construct.plane.offset", json!({"base": "XY", "offset": 8, "name": "Cut Here"})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
        h.app.start("scan.split");
        if let Some(d) = h.app.dialog.as_mut() {
            d.inputs[0].items.push(Sel::Plane { name: "Cut Here".into(), feature: None });
        }
        h.frames(2);
        let under_way = matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanSplit(k)) if k.pending.is_some() && k.shown.is_none());
        gate.open();
        for _ in 0..500 {
            h.frames(1);
            if first_crossing(&h.app).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        crate::scan_job::force(false);
        assert!(under_way, "begun beside the window");
        let at = first_crossing(&h.app).expect("the cut arrives");
        assert!((at.z - 8.0).abs() < 1e-6, "on the plane: {at:?}");
    }
}
