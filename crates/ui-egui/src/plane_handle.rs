//! The plane handle the scan tools share (scan audit X4: Split Mesh had none, Slice Surface's
//! plane could not be dragged): an arrow on the plane's normal that moves the plane along it.
//! While it is dragged only the plane's outline and the arrow move, drawn over the view, so the
//! drag keeps the frame rate on a MacBook Air; the tool works its result out again once, when it
//! is let go. Snaps to round steps at the view's zoom (Alt or Ctrl drags freely), as the Section
//! and Extrude arrows do; a press on it never orbits ([`contains_pointer`] in
//! `canvas::owns_pointer`).

use cad_values::Vec3;
use egui::{Pos2, Rect, Sense, Stroke, vec2};
use solidcraft_engine::cmd::scan::plane_handle as geometry;

use crate::SolveApp;
use crate::viewport::Proj;

/// A plane to drag: through `origin`, facing `normal`, drawn as a square `half` mm each way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plane {
    pub origin: Vec3,
    pub normal: Vec3,
    pub half: f64,
}

/// A drag under way: the shift it started from, where along the normal the arrow was taken, and
/// the shift it has reached.
#[derive(Clone, Copy, Debug)]
struct Drag {
    start: f64,
    grabbed: f64,
    live: f64,
}

/// The arrow's length against the square's half side.
pub(crate) const ARROW: f64 = 0.45;
/// How near the arrow (pixels) a press takes it.
const REACH: f32 = 8.0;

thread_local! {
    /// The drags under way (their keys in egui's memory), for Esc to end.
    static LIVE: std::cell::RefCell<Vec<egui::Id>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Esc while a plane is dragged ends the drag where it began (the plane goes back to the shift it
/// had) and is taken here, at the start of the frame, before the dialog's own Esc could cancel the
/// dialog. True when it took the Esc.
pub(crate) fn takes_esc(ctx: &egui::Context) -> bool {
    let live: Vec<egui::Id> = LIVE.with(|l| std::mem::take(&mut *l.borrow_mut()));
    let live: Vec<egui::Id> = live.into_iter().filter(|k| ctx.data(|d| d.get_temp::<Drag>(*k)).is_some()).collect();
    if live.is_empty() || !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        LIVE.with(|l| *l.borrow_mut() = live);
        return false;
    }
    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    ctx.data_mut(|d| {
        for k in &live {
            d.remove::<Drag>(*k);
        }
    });
    true
}

/// Whether a plane is being dragged now.
#[cfg(test)]
pub(crate) fn dragging() -> bool {
    LIVE.with(|l| !l.borrow().is_empty())
}

/// The handle's published name, for tests and the tours: `plane_handle:<id>`.
pub(crate) fn handle_name(id: &str) -> String {
    format!("plane_handle:{id}")
}

impl Plane {
    fn at(&self, shift: f64) -> Option<geometry::Plane> {
        geometry::Plane { origin: self.origin, normal: self.normal }.shifted(shift)
    }
}

/// The arrow's foot and tip on the screen, the plane moved `shift` along its normal.
fn arrow(proj: &Proj, plane: &Plane, shift: f64) -> Option<(Pos2, Pos2)> {
    let (foot, tip) = plane.at(shift)?.arrow(ARROW * plane.half)?;
    Some((proj.to_screen(foot)?, proj.to_screen(tip)?))
}

/// Whether `p` is on the arrow (its tip or its stem): a press there drags the plane, not the view.
pub(crate) fn contains_pointer(proj: &Proj, plane: &Plane, shift: f64, p: Pos2) -> bool {
    let Some((foot, tip)) = arrow(proj, plane, shift) else { return false };
    Rect::from_center_size(tip, vec2(2.0 * REACH, 2.0 * REACH)).contains(p) || solidcraft_ui_kit::pointer::near_segment(p, foot, tip, REACH)
}

/// Draw `plane` moved `shift` along its normal with its arrow, and drag it. `id` keeps its drag
/// apart from another handle's. Returns the new shift once, when a drag is let go; `None` while
/// nothing was let go (dragging included: only the outline follows then).
pub(crate) fn show(app: &SolveApp, ui: &mut egui::Ui, painter: &egui::Painter, proj: &Proj, id: &str, plane: Plane, shift: f64) -> Option<f64> {
    let n = plane.at(0.0)?.normal;
    let key = egui::Id::unique(("plane_handle", id));
    let drag: Option<Drag> = ui.data(|d| d.get_temp(key));
    let live = drag.map_or(shift, |d| d.live);
    let t = solidcraft_theme::Tokens::get();
    let corners: Vec<Pos2> = plane.at(live)?.square(plane.half)?.iter().filter_map(|c| proj.to_screen(*c)).collect();
    let width = if drag.is_some() { 2.0 } else { 1.5 };
    painter.add(egui::Shape::line(corners, Stroke::new(width, t.accent)));
    let (foot, tip) = arrow(proj, &plane, live)?;
    let hovered = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| contains_pointer(proj, &plane, live, p));
    let colour = if hovered || drag.is_some() { t.text } else { t.accent };
    painter.arrow(foot, tip - foot, Stroke::new(if hovered { 3.0 } else { 2.0 }, colour));
    painter.circle_filled(tip, 4.0, colour);
    crate::scenario::publish_handle(&handle_name(id), tip);
    let area = Rect::from_two_pos(foot, tip).expand(REACH);
    let response = ui.interact(area, key.with("area"), Sense::drag());
    let base = plane.origin;
    let at = |p: Pos2| crate::canvas::along(proj, p, base, n);
    if response.drag_started()
        && let Some(p) = response.interact_pointer_pos().filter(|p| contains_pointer(proj, &plane, shift, *p))
        && let Some(grabbed) = at(p)
    {
        ui.data_mut(|d| d.insert_temp(key, Drag { start: shift, grabbed, live: shift }));
        LIVE.with(|l| {
            let mut l = l.borrow_mut();
            if !l.contains(&key) {
                l.push(key);
            }
        });
        crate::tool_modifiers::set_manipulator_dragging(true);
        return None;
    }
    let drag = drag?;
    // The release's own place (#8265): the last frame may be behind where the pointer let go.
    let pointer = ui.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));
    let step = crate::canvas::snap_step(app.cam.half_height(), crate::canvas::grid_draw_context(app, proj));
    let reached = pointer.and_then(at).map(|g| {
        let raw = drag.start + (g - drag.grabbed);
        if crate::tool_modifiers::manipulator_free() { raw } else { (raw / step).round() * step }
    });
    let live = reached.unwrap_or(drag.live);
    if response.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
        ui.data_mut(|d| d.remove::<Drag>(key));
        LIVE.with(|l| l.borrow_mut().retain(|k| *k != key));
        return (live != drag.start).then_some(live);
    }
    ui.data_mut(|d| d.insert_temp(key, Drag { live, ..drag }));
    crate::tool_modifiers::set_manipulator_dragging(true);
    ui.ctx().request_repaint();
    None
}

/// The plane a picked cutter stands for, as origin and normal: a construction plane by name, or a
/// flat face at the point picked.
pub(crate) fn picked(app: &SolveApp, sel: &solidcraft_engine::Sel) -> Option<(Vec3, Vec3)> {
    match sel {
        solidcraft_engine::Sel::Plane { name, .. } => solidcraft_engine::cmd::scan::named_plane(&app.session, name),
        solidcraft_engine::Sel::Face { body, index, point } => crate::dialogs::planar_face(&app.session, body, *index).map(|(_, n)| (*point, n)),
        _ => None,
    }
}

/// `(origin, normal)` moved `shift` along the normal, as the scan commands take a plane.
pub(crate) fn shifted(origin: Vec3, normal: Vec3, shift: f64) -> serde_json::Value {
    let moved = geometry::Plane { origin, normal }.shifted(shift).unwrap_or(geometry::Plane { origin, normal });
    let (o, n) = (moved.origin, moved.normal);
    serde_json::json!({"origin": [o.x, o.y, o.z], "normal": [n.x, n.y, n.z]})
}
