//! Edit Surface's Join Edges: two open edges clicked get a face between them. An edge's arrow let
//! go on another open edge does the same ([`super::pull`]), and a whole edge chosen and dragged onto
//! another is put on it, the two one shared edge from then on. Each is one step of Undo Last Change.

use solidcraft_engine::cmd::scan::free_form::pull::Edge;
use solidcraft_engine::cmd::scan::join;

use super::*;

/// Join Edges on or off: the next two clicks are then on the edges to join.
pub(super) fn begin(k: &mut EditSurface, on: bool) {
    k.adding = on.then(|| Adding { join: true, ..Adding::default() });
    k.deleting = false;
    k.creasing = None;
    k.brushing = false;
    k.keeping_half = false;
    select::clear(k);
    k.line = None;
}

/// How near another edge, in pixels, an edge is let go to join it: nearer than a click needs, so
/// that one can be let go short of it.
pub(super) const DROP: f32 = 12.0;

/// The open edge nearest `at`, within `reach` pixels, that `edge` could be joined to: another one that does not meet it.
pub(super) fn other_edge_at(k: &EditSurface, proj: &crate::viewport::Proj, at: egui::Pos2, edge: Edge, reach: f32) -> Option<Edge> {
    let own = k.joins.side(&k.shown, edge.0, edge.1);
    open_edge_among(k, proj, at, reach, |e| !k.joins.side(&k.shown, e.0, e.1).iter().any(|p| own.contains(p)))
}

/// Join Edges' click: the first edge, then the second, which joins them. It stays on for the next
/// two.
pub(super) fn click(app: &mut SolveApp, proj: &crate::viewport::Proj, at: egui::Pos2) {
    let Some(k) = dialog(app) else { return };
    let Some(first) = k.adding.as_ref().map(|a| a.side) else { return };
    let Some(taken) = open_edge_at(k, proj, at) else { return };
    match first {
        None => {
            if let Some(a) = k.adding.as_mut() {
                a.side = Some(taken);
            }
            k.note = None;
        }
        // The first edge clicked again: let go.
        Some(first) if first == taken => {
            drop_corners(k);
        }
        Some(first) => {
            drop_corners(k);
            between(app, first, taken);
        }
    }
}

/// A face put between the open edges `a` and `b`, on the scan where there is some, with its mirror
/// image while Symmetry is on.
pub(super) fn between(app: &mut SolveApp, a: Edge, b: Edge) {
    let Some(k) = dialog(app) else { return };
    let (scan, faces) = (pull::scan_of(k), k.shown.clone());
    let mirror = k.mirror.as_ref().map(|m| (m.plane, mirror_gap(k)));
    let reach = (k.snap_reach > 0.0).then_some(k.snap_reach);
    let made = join::face_between(&app.session, scan.as_deref(), &faces, [a, b], mirror, reach);
    let Some(k) = dialog(app) else { return };
    match made {
        Ok(made) => {
            reshaped_to(k, made.made.faces);
            k.note = None;
        }
        Err(e) => k.note = Some(e.to_string()),
    }
}

/// While a drag goes: the whole open edge being dragged (the one chosen, all its points going) and
/// the other one under the pointer, which it is put on when let go.
pub(super) fn dropping(k: &EditSurface, proj: &crate::viewport::Proj, at: egui::Pos2) -> Option<(Edge, Edge)> {
    let drag = k.drag.as_ref().filter(|d| d.axis.is_none() && d.pull.is_none())?;
    let [edge] = pull::chosen_edges(k)[..] else { return None };
    let goes = |p: &usize| drag.with.iter().any(|(i, _)| i == p);
    if !k.joins.side(&k.shown, edge.0, edge.1).iter().all(goes) {
        return None;
    }
    Some((edge, other_edge_at(k, proj, at, edge, DROP)?))
}

/// The open edge `a` put on `b` from where it was before the drag, the faces fitted to the scan
/// beside it and held tangent where they go on from each other.
pub(super) fn onto(app: &mut SolveApp, a: Edge, b: Edge) {
    let Some(k) = dialog(app) else { return };
    let scan = loaded(k).and_then(|l| l.covered.as_ref().map(|c| c.points.clone()));
    let mirror = k.mirror.as_ref().map(|m| (m.plane, mirror_gap(k)));
    let (body, faces, creases, smooths) = (pull::scan_of(k), k.faces.clone(), k.creases.clone(), k.smooths.clone());
    let points: &[Vec3] = scan.as_ref().map_or(&[], |p| p.as_slice());
    let made = join::edge_onto(&app.session, body.as_deref(), &faces, [a, b], mirror, points, &creases, &smooths);
    let Some(k) = dialog(app) else { return };
    match made {
        Ok((made, smooths)) => {
            let before = std::mem::replace(&mut k.smooths, smooths);
            reshaped_to(k, made.faces);
            if let Some(step) = k.history.last_mut() {
                step.smooths = before;
            }
            k.note = None;
            k.told = Some(tr("ui.scan_edit_sewn"));
        }
        Err(e) => {
            // The surface as it was before the drag.
            let faces = k.faces.clone();
            show_faces(k, faces, false, None);
            k.note = Some(e.to_string());
        }
    }
}

/// The edges being joined over the picture: in Join Edges the first one taken and the one under the
/// pointer, with a sketch of the face between; in a drag the edge it would be let go on.
pub(super) fn draw(k: &EditSurface, painter: &egui::Painter, proj: &crate::viewport::Proj, pointer: Option<egui::Pos2>) {
    let t = solidcraft_theme::Tokens::get();
    let line = |e: Edge, colour: egui::Color32| {
        if let Some(face) = k.shown.get(e.0) {
            cased_line(painter, side_on_screen(proj, face, e.1), egui::Stroke::new(4.0, colour));
        }
    };
    if let Some(a) = k.adding.as_ref().filter(|a| a.join) {
        let under = pointer.and_then(|at| match a.side {
            Some(first) => other_edge_at(k, proj, at, first, EDGE_GRAB),
            None => open_edge_at(k, proj, at),
        });
        if let (Some(first), Some(second)) = (a.side, under) {
            sketch(k, painter, proj, first, second);
        }
        under.into_iter().for_each(|e| line(e, t.accent));
        a.side.into_iter().for_each(|e| line(e, t.warning));
        return;
    }
    let Some(drag) = k.drag.as_ref() else { return };
    if let Some((_, to)) = drag.onto {
        line(to, t.accent);
    }
    if let Some((from, to)) = drag.pull.as_ref().and_then(|p| p.onto) {
        sketch(k, painter, proj, from, to);
        line(to, t.accent);
    }
}

/// Lines straight across between two edges, as the face between them will run.
fn sketch(k: &EditSurface, painter: &egui::Painter, proj: &crate::viewport::Proj, a: Edge, b: Edge) {
    const LINES: usize = 6;
    let on = |(f, side): Edge, t: f64| k.shown.get(f).and_then(|s| side.at(s, t));
    let Some((((a0, a1), b0), b1)) = on(a, 0.0).zip(on(a, 1.0)).zip(on(b, 0.0)).zip(on(b, 1.0)) else { return };
    let turned = a0.dist(b1) + a1.dist(b0) < a0.dist(b0) + a1.dist(b1);
    let stroke = egui::Stroke::new(1.5, solidcraft_theme::Tokens::get().accent);
    for t in (0..=LINES).map(|n| n as f64 / LINES as f64) {
        let ends = on(a, t).zip(on(b, if turned { 1.0 - t } else { t }));
        if let Some((p, q)) = ends.and_then(|(p, q)| proj.to_screen(p).zip(proj.to_screen(q))) {
            cased_segment(painter, [p, q], stroke);
        }
    }
}
