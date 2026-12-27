//! Edit Surface's tools on several points at once: a ring round the choice turns it and a square
//! beside it scales it, in the view or typed; Line Up gives them all one X, Y or Z; and a point of
//! a shared edge is creased by itself. Also how far a drag goes for the pointer's travel (Fine
//! Drag, or Alt held once the drag has begun).

use super::*;
use edit::arrange::{self, Arrange};

/// The turn ring's radius, and how far the scale square is from the middle, in pixels.
const RING_PX: f64 = 92.0;
const SQUARE_PX: f32 = 124.0;

/// How near the ring, or the square's middle, the pointer must be to take it, in pixels.
const RING_GRAB: f32 = 6.0;
const SQUARE_GRAB: f32 = 9.0;

/// The ring is drawn with this many points.
const RING_POINTS: usize = 72;

/// How much of the pointer's travel a fine drag follows.
const FINE: f32 = 0.1;

/// What the typed tools hold: the axis to turn about (0 the way the surface faces, then X, Y, Z),
/// the angle in degrees and the scale in percent.
#[derive(Clone, Debug)]
pub(super) struct State {
    pub about: usize,
    pub angle: f64,
    pub percent: f64,
}

impl Default for State {
    fn default() -> Self {
        State { about: 0, angle: 15.0, percent: 110.0 }
    }
}

/// The pointer as a drag follows it: where it was last, where the drag is, and whether Alt was held
/// as the drag began (it chose a tool then, so it is not Fine Drag's until let go).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pace {
    last: egui::Pos2,
    at: egui::Pos2,
    alt_spent: bool,
}

/// A drag begins at `at`.
pub(super) fn begin_pace(k: &mut EditSurface, at: egui::Pos2, mods: egui::Modifiers) {
    k.pace = Pace { last: at, at, alt_spent: mods.alt };
}

/// Where the drag goes with the pointer at `to`: as far as the pointer went, or a tenth of it
/// while fine. Changing over midway does not make it jump.
pub(super) fn paced(k: &mut EditSurface, to: egui::Pos2, mods: egui::Modifiers) -> egui::Pos2 {
    k.pace.alt_spent &= mods.alt;
    let fine = k.fine || (mods.alt && !k.pace.alt_spent);
    k.pace.at += (to - k.pace.last) * if fine { FINE } else { 1.0 };
    k.pace.last = to;
    k.pace.at
}

/// What a press beside the choice takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grip {
    Turn,
    Scale,
}

/// A turn or a scale being dragged.
#[derive(Clone, Copy, Debug)]
pub(super) struct Held {
    grip: Grip,
    axis: Vec3,
    /// The pointer's angle round the axis when last read (Turn), or how far from the middle it was
    /// pressed, in pixels (Scale).
    last: f64,
    /// The angle turned, in radians, or the scale, so far.
    amount: f64,
}

/// The way the surface faces over the points chosen.
pub(super) fn facing(k: &EditSurface) -> Option<Vec3> {
    let normals: Vec<Vec3> = select::chosen_ids(k).into_iter().filter_map(|i| normal_of(k, i)).collect();
    arrange::facing(&normals)
}

/// The way `faces` face round handle `i`, from the points within two steps of it and not its own: a
/// point pulled up into a peak leans any way there, while those round it still face as the
/// surface did.
pub(super) fn faced_round(k: &EditSurface, faces: &[NurbsSurface], i: usize) -> Option<Vec3> {
    let mut round = select::next_to(k, &BTreeSet::from([i]));
    round.extend(select::next_to(k, &round));
    round.remove(&i);
    let normals: Vec<Vec3> = round.into_iter().filter_map(|n| normal_on(k, faces, n)).collect();
    arrange::facing(&normals).or_else(|| normal_on(k, faces, i))
}

/// The axis Turn turns about.
fn axis(k: &EditSurface) -> Option<Vec3> {
    match k.group.about.checked_sub(1) {
        Some(i) => guides::DIRS.get(i).copied(),
        None => facing(k),
    }
}

/// Two directions square to `axis`, which turns the first into the second.
fn across(axis: Vec3) -> Option<[Vec3; 2]> {
    let n = axis.normalized()?;
    let u = n.any_perp().normalized()?;
    Some([u, n.cross(u)])
}

/// Whether the ring and the square are shown: something to turn is chosen.
fn shown(k: &EditSurface) -> bool {
    k.picked.len() > 1 && guides::shown(k)
}

/// The ring on the screen; none seen (nearly) edge on, where it could not be followed round.
fn ring(proj: &crate::viewport::Proj, c: Vec3, axis: Vec3) -> Option<Vec<egui::Pos2>> {
    let [u, v] = across(axis)?;
    if proj.ray(proj.to_screen(c)?).1.dot(axis.normalized()?).abs() < 0.12 {
        return None;
    }
    let r = crate::gizmo::mm_per_px(proj, c)? * RING_PX;
    (0..=RING_POINTS)
        .map(|n| {
            let a = std::f64::consts::TAU * n as f64 / RING_POINTS as f64;
            proj.to_screen(c + (u * a.det_cos() + v * a.det_sin()) * r)
        })
        .collect()
}

/// The scale square's middle on the screen.
fn square(proj: &crate::viewport::Proj, c: Vec3) -> Option<egui::Pos2> {
    let side = SQUARE_PX * std::f32::consts::FRAC_1_SQRT_2;
    Some(proj.to_screen(c)? + egui::vec2(side, -side))
}

/// The ring or the square under `at` on the screen.
pub(super) fn grip_at(k: &EditSurface, proj: &crate::viewport::Proj, at: egui::Pos2) -> Option<Grip> {
    if !shown(k) {
        return None;
    }
    let c = select::centre(k)?;
    if square(proj, c).is_some_and(|s| s.distance(at) <= SQUARE_GRAB) {
        return Some(Grip::Scale);
    }
    let on = ring(proj, c, axis(k)?)?;
    on.windows(2).any(|w| distance_to_segment(at, w[0], w[1]) <= RING_GRAB).then_some(Grip::Turn)
}

/// The pointer's angle round `axis` through `c`.
fn angle_at(proj: &crate::viewport::Proj, at: egui::Pos2, c: Vec3, axis: Vec3) -> Option<f64> {
    let [u, v] = across(axis)?;
    let d = crate::gizmo::on_plane(proj, at, c, axis)? - c;
    (d.len() > 1e-9).then(|| d.dot(v).det_atan2(d.dot(u)))
}

/// A press at `at` on the ring or the square: the choice is turned or scaled from there.
pub(super) fn begin(k: &mut EditSurface, proj: &crate::viewport::Proj, at: egui::Pos2) -> bool {
    let (Some(grip), Some(c)) = (grip_at(k, proj, at), select::centre(k)) else { return false };
    let held = match grip {
        Grip::Turn => axis(k).and_then(|axis| Some(Held { grip, axis, last: angle_at(proj, at, c, axis)?, amount: 0.0 })),
        Grip::Scale => proj.to_screen(c).map(|s| Held { grip, axis: Vec3::Z, last: f64::from(s.distance(at)), amount: 1.0 }),
    };
    let Some(held) = held else { return false };
    if !begin_choice_drag(k, c, None, true) {
        return false;
    }
    if let Some(d) = k.drag.as_mut() {
        d.group = Some(held);
    }
    true
}

/// The turn or the scale going with the pointer at `to`: the faces shown as it leaves them. True
/// when one goes.
pub(super) fn drag(k: &mut EditSurface, proj: &crate::viewport::Proj, to: egui::Pos2) -> bool {
    let Some((mut held, c)) = k.drag.as_ref().and_then(|d| Some((d.group?, d.from))) else { return false };
    let change = match held.grip {
        Grip::Turn => {
            let Some(now) = angle_at(proj, to, c, held.axis) else { return true };
            // The short way round from where it was, so whole turns count.
            let half = std::f64::consts::PI;
            held.amount += (now - held.last + half).rem_euclid(2.0 * half) - half;
            held.last = now;
            Arrange::Turn { centre: c, axis: held.axis, angle: crate::gizmo::sticky_angle(held.amount) }
        }
        Grip::Scale => {
            let Some(s) = proj.to_screen(c) else { return true };
            held.amount = (f64::from(s.distance(to)) / held.last.max(1.0)).max(0.01);
            Arrange::Scale { centre: c, factor: held.amount }
        }
    };
    if let Some(d) = k.drag.as_mut() {
        d.group = Some(held);
    }
    let with = k.drag.as_ref().map(|d| d.with.clone()).unwrap_or_default();
    if let Some(moves) = arranged(&change, &with)
        && let Some(faces) = put(k, &moves)
    {
        let touched = touched_by(k, &moves.iter().map(|m| m.0).collect::<Vec<_>>());
        show_faces(k, faces, true, Some(&touched));
    }
    true
}

/// Where `change` takes the points `from`.
fn arranged(change: &Arrange, from: &[(usize, Vec3)]) -> Option<Vec<(usize, Vec3)>> {
    let places: Vec<Vec3> = from.iter().map(|m| m.1).collect();
    Some(from.iter().map(|m| m.0).zip(change.places(&places)?).collect())
}

/// The faces with the points `moves` exactly where they go: the others stay (as near as the
/// surface allows), but for those near them that a Falloff takes along.
fn put(k: &EditSurface, moves: &[(usize, Vec3)]) -> Option<Vec<NurbsSurface>> {
    let dots = k.handles == HANDLES_DOTS;
    if !dots && base(k).is_some() {
        return preview(k, moves).map(|s| vec![s]);
    }
    let start: Vec<Vec3> = if dots { network::dots(&k.faces, &k.joins).iter().map(|d| d.at).collect() } else { k.net.clone() };
    let from: Vec<(usize, Vec3)> = moves.iter().filter_map(|m| start.get(m.0).map(|p| (m.0, *p))).collect();
    let held: Vec<bool> = if dots { Vec::new() } else { k.moved.clone() };
    let moves = select::soft_moves(&start, &from, moves, k.falloff, &held);
    if !dots {
        return net_moved(k, &moves);
    }
    let moves = k.mirror.as_ref().map_or_else(|| moves.clone(), |pairs| pairs.moves(&moves));
    network::dots_put(&k.faces, &k.joins, &moves)
}

/// `change` made to the points chosen: one step of Undo Last Change.
pub(super) fn apply(k: &mut EditSurface, change: Arrange) {
    k.faces = k.shown.clone();
    k.net = k.shown_net.clone();
    let from: Vec<(usize, Vec3)> = select::chosen_ids(k).into_iter().filter_map(|i| Some((i, select::handle_place(k, i)?))).collect();
    match arranged(&change, &from).and_then(|moves| put(k, &moves)) {
        Some(faces) => {
            show_faces(k, faces, false, None);
            commit(k, &from.iter().map(|m| m.0).collect::<Vec<_>>());
            k.note = None;
        }
        None => k.note = Some(tr("ui.scan_edit_nothing").to_owned()),
    }
}

/// Line Up's choices in the right-click menu, by axis.
pub(super) const LINE_UP: [&str; 3] = ["ui.scan_edit_same_x", "ui.scan_edit_same_y", "ui.scan_edit_same_z"];

/// Line Up: the points chosen given the X, Y or Z (`axis` 0, 1, 2) of their middle.
pub(super) fn level(k: &mut EditSurface, axis: usize) {
    if let Some(at) = select::centre(k).and_then(|c| [c.x, c.y, c.z].get(axis).copied()) {
        apply(k, Arrange::LineUp { axis, at });
    }
}

/// The rows for several points chosen: Turn, Scale and Line Up.
pub(super) fn rows(ui: &mut egui::Ui, k: &mut EditSurface) {
    let Some(centre) = select::centre(k) else { return };
    let ways = [tr("ui.scan_edit_about_normal"), tr("ui.scan_edit_axis_x"), tr("ui.scan_edit_axis_y"), tr("ui.scan_edit_axis_z")];
    choice_row(ui, tr("ui.scan_edit_turn_about"), "scan_edit_turn_about", &mut k.group.about, &ways);
    form_row(ui, tr("ui.scan_edit_turn_angle"), |ui| ui_kit::angle_field(ui, &mut k.group.angle));
    let axis = axis(k).filter(|_| k.group.angle.is_finite());
    let style = ui_kit::Button::Enabled(axis.is_some());
    if ui_kit::row(ui, "", |ui| ui_kit::button(ui, tr("ui.scan_edit_turn"), style)).clicked()
        && let Some(axis) = axis
    {
        apply(k, Arrange::Turn { centre, axis, angle: k.group.angle.to_radians() });
    }
    form_row(ui, tr("ui.scan_edit_scale_by"), |ui| ui_kit::number_field(ui, &mut k.group.percent, 1.0..=10_000.0, 1.0, " %"));
    if ui_kit::row(ui, "", |ui| ui_kit::button(ui, tr("ui.scan_edit_scale"), ui_kit::Button::Normal)).clicked() {
        apply(k, Arrange::Scale { centre, factor: k.group.percent / 100.0 });
    }
    let mut line_up = None;
    ui_kit::row(ui, tr("ui.scan_edit_line_up"), |ui| {
        ui.horizontal(|ui| {
            for (axis, id) in ["ui.scan_edit_axis_x", "ui.scan_edit_axis_y", "ui.scan_edit_axis_z"].into_iter().enumerate() {
                if ui_kit::button(ui, tr(id), ui_kit::Button::Small).clicked() {
                    line_up = Some(axis);
                }
            }
        })
        .response
    });
    if let Some(axis) = line_up {
        level(k, axis);
    }
    ui_kit::text(ui, tr("ui.scan_edit_group_hint"), ui_kit::Text::Hint("scan_edit_group_hint"));
}

/// The ring and the square over the picture, the one under the pointer or dragged bold, and how
/// far a drag has gone.
pub(super) fn draw(k: &EditSurface, painter: &egui::Painter, proj: &crate::viewport::Proj, pointer: Option<egui::Pos2>) {
    let held = k.drag.as_ref().and_then(|d| Some((d.group?, d.from)));
    if !shown(k) || (k.drag.is_some() && held.is_none()) {
        return;
    }
    let t = solidcraft_theme::Tokens::get();
    let Some(c) = held.map(|h| h.1).or_else(|| select::centre(k)) else { return };
    let hot = held.map(|h| h.0.grip).or_else(|| pointer.filter(|p| handle_at(k, proj, *p).is_none()).and_then(|p| grip_at(k, proj, p)));
    let way = held.filter(|h| h.0.grip == Grip::Turn).map(|h| h.0.axis).or_else(|| axis(k));
    let colour = k.group.about.checked_sub(1).and_then(|i| t.axes().get(i).copied()).unwrap_or(t.text);
    if (hot != Some(Grip::Scale) || held.is_none())
        && let Some(on) = way.and_then(|way| ring(proj, c, way))
    {
        cased_line(painter, on, egui::Stroke::new(if hot == Some(Grip::Turn) { 4.0 } else { 2.0 }, colour));
    }
    let scaling = held.is_some_and(|h| h.0.grip == Grip::Scale);
    let at = if scaling { Some(k.pace.at) } else { square(proj, c) };
    if let (Some(at), Some(mid)) = (at.filter(|_| hot != Some(Grip::Turn) || held.is_none()), proj.to_screen(c)) {
        if scaling {
            cased_segment(painter, [mid, at], egui::Stroke::new(1.5, t.accent_soft));
        }
        let half = if hot == Some(Grip::Scale) { 7.0 } else { 5.0 };
        let rect = egui::Rect::from_center_size(at, egui::vec2(2.0 * half, 2.0 * half));
        painter.rect_filled(rect.expand(CASING / 2.0 + 0.5), 1.5, casing());
        painter.rect_filled(rect, 1.0, if hot == Some(Grip::Scale) { t.accent } else { t.text });
    }
    if let Some((h, _)) = held {
        let text = match h.grip {
            Grip::Turn => format!("{:.1}°", crate::gizmo::sticky_angle(h.amount).to_degrees()),
            Grip::Scale => format!("{:.0} %", 100.0 * h.amount),
        };
        crate::loft_handles::readout(painter, k.pace.last + egui::vec2(16.0, -16.0), text);
    }
}

/// What Crease at Point would do to the points chosen: crease them (`true`), or make them smooth
/// again (`false`, when every one that can be creased is); `None` when none lies on a smooth
/// shared edge.
pub(super) fn point_action(k: &EditSurface) -> Option<bool> {
    let states: Vec<bool> = select::chosen_ids(k).into_iter().filter_map(|p| network::point_crease(&k.joins, p)).collect();
    (!states.is_empty()).then(|| states.iter().any(|creased| !creased))
}

/// Each point chosen that lies on a smooth shared edge creased there alone (`crease`), or made
/// smooth again, with its mirror image while Symmetry is on, the points near it fitted to the scan
/// again. One step of Undo Last Change.
pub(super) fn crease_points(k: &mut EditSurface, crease: bool) {
    let mut points: Vec<usize> = select::chosen_ids(k).into_iter().filter(|p| network::point_crease(&k.joins, *p) == Some(!crease)).collect();
    if let Some(pairs) = &k.mirror {
        let twins: Vec<usize> = points.iter().filter_map(|p| pairs.twin.get(*p).copied()).collect();
        points.extend(twins);
        points.sort_unstable();
        points.dedup();
    }
    if points.is_empty() {
        return;
    }
    k.faces = k.shown.clone();
    k.net = k.shown_net.clone();
    let scan = loaded(k).and_then(|l| l.covered.as_ref()).map(|c| c.points.clone()).unwrap_or_default();
    let reach = k.faces.iter().map(edit::default_reach).fold(1.0, f64::max);
    let mut joins = (*k.joins).clone();
    let mut faces = k.faces.clone();
    for p in points {
        joins = if crease { network::without_point_tangency(&joins, p) } else { network::with_point_tangency(&faces, &joins, p) };
        if let Some(next) = network::refit_near_point(&faces, &joins, p, &scan, reach, &k.moved) {
            faces = next;
        }
    }
    k.joins = Arc::new(joins);
    show_faces(k, faces, false, None);
    commit(k, &[]);
    k.note = None;
}

/// The points creased on their own kept by where they are now, among the edges creased by hand:
/// for after they moved.
pub(super) fn keep_points(k: &mut EditSurface) {
    if k.joins.loose.is_empty() && !k.creases.iter().any(|(a, b)| a == b) {
        return;
    }
    let (faces, joins) = (&k.faces, &k.joins);
    let ring = |a: Vec3| (0..joins.seams.len()).filter_map(|i| network::seam_ends(faces, joins, i)).any(|(p, q)| same_edge(&(a, a), p, q));
    let mut creases: Vec<(Vec3, Vec3)> = k.creases.iter().copied().filter(|(a, b)| a != b || ring(*a)).collect();
    creases.extend(joins.loose.iter().filter_map(|p| k.net.get(*p)).map(|p| (*p, *p)));
    k.creases = creases;
}

/// A diamond round each point creased on its own.
pub(super) fn draw_creased(k: &EditSurface, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    let t = solidcraft_theme::Tokens::get();
    for s in k.joins.loose.iter().filter_map(|p| select::handle_place(k, *p)).filter_map(|p| proj.to_screen(p)) {
        let r = HANDLE + 5.0;
        let mark = vec![s + egui::vec2(0.0, -r), s + egui::vec2(r, 0.0), s + egui::vec2(0.0, r), s + egui::vec2(-r, 0.0), s + egui::vec2(0.0, -r)];
        cased_line(painter, mark, egui::Stroke::new(2.0, t.continuity[2]));
    }
}

/// How much of the scan See-through Scan leaves.
const SEE_THROUGH: f64 = 0.35;

/// How much of body `name` the view shows because of See-through Scan, 0 to 1.
pub(crate) fn see_through(app: &SolveApp, name: &str) -> f64 {
    if see_through_scan(app) == Some(name) { SEE_THROUGH } else { 1.0 }
}

/// The scan drawn see-through under the surface being edited, if any.
pub(crate) fn see_through_scan(app: &SolveApp) -> Option<&str> {
    match app.dialog.as_ref().map(|d| &d.kind) {
        Some(Kind::ScanEditSurface(k)) if k.see_through => loaded(k)?.covered.as_ref().map(|c| c.scan.as_str()),
        _ => None,
    }
}
