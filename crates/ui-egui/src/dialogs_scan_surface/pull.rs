//! Edit Surface's edge grip: a small arrow just outside the open edge under the pointer, and
//! outside every open edge chosen. Dragged, it pulls a new face out of its edge, or out of the
//! whole run when the run is chosen, drawn as it goes and put on the scan when it is let go. With
//! Shift held the faces go straight on the way the surface runs, off the scan. After, the far
//! edges are chosen, so the next pull goes on from there.

pub(super) use solidcraft_engine::cmd::scan::free_form::pull::Edge;
use solidcraft_engine::cmd::scan::free_form::{self, Pull, pull};

use super::*;

/// How far outside its edge a grip is, and how near its middle the pointer takes it, in pixels.
const OFFSET: f32 = 26.0;
const REACH: f32 = 11.0;

/// Edges being pulled: the middle of the one whose grip was taken and the way out there, where
/// along that way the press was, how they are pulled now, and the faces that would come of it.
#[derive(Clone, Debug)]
pub(super) struct Pulling {
    edges: Vec<pull::Edge>,
    middle: Vec3,
    out: Vec3,
    pressed: Option<f64>,
    how: Option<Pull>,
    /// From the edge's middle to where the grip was taken, on the screen.
    grip: egui::Vec2,
    /// The edge pulled and the other open edge under the pointer: let go there, a face joins them.
    pub onto: Option<(Edge, Edge)>,
    pub draft: Vec<NurbsSurface>,
}

/// A grip on the screen: its edge, the edge's middle, and the grip's own place.
#[derive(Clone, Copy, Debug)]
pub(super) struct Grip {
    pub edge: pull::Edge,
    middle: egui::Pos2,
    pub at: egui::Pos2,
}

/// Whether grips are shown: no other tool has the pointer.
fn shown(k: &EditSurface) -> bool {
    k.adding.is_none()
        && !k.deleting
        && k.creasing.is_none()
        && !k.brushing
        && !k.stroke
        && !k.keeping_half
        && k.marquee.is_none()
        && k.drag.is_none()
}

/// The grip of the open edge `edge`: outside it, the way the surface would go on.
fn grip_of(k: &EditSurface, proj: &crate::viewport::Proj, edge: pull::Edge) -> Option<Grip> {
    let middle = edge.1.at(k.shown.get(edge.0)?, 0.5)?;
    let on = proj.to_screen(middle)?;
    let step = crate::gizmo::mm_per_px(proj, middle)? * f64::from(OFFSET);
    let way = proj.to_screen(middle + pull::outward(&k.shown, edge)? * step)? - on;
    // Seen (nearly) end on there is no way out on the screen to drag it along.
    (way.length() > OFFSET * 0.15).then(|| Grip { edge, middle: on, at: on + way.normalized() * OFFSET })
}

/// The open edges chosen: those with all their points chosen, when nothing else is (a run
/// double-clicked, say; a whole face chosen is not a run of edges).
pub(super) fn chosen_edges(k: &EditSurface) -> Vec<pull::Edge> {
    if k.picked.len() < 2 {
        return Vec::new();
    }
    let (mut edges, mut on) = (Vec::new(), BTreeSet::new());
    for &(f, side) in &k.joins.open {
        let ids = k.joins.side(&k.shown, f, side);
        if !ids.is_empty() && ids.iter().all(|p| k.picked.contains(p)) {
            edges.push((f, side));
            on.extend(ids);
        }
    }
    if on.len() == k.picked.len() { edges } else { Vec::new() }
}

/// The grips shown with the pointer at `pointer`: every chosen edge's, and that of the open edge
/// under it (or whose grip is).
pub(super) fn grips(k: &EditSurface, proj: &crate::viewport::Proj, pointer: Option<egui::Pos2>) -> Vec<Grip> {
    if !shown(k) {
        return Vec::new();
    }
    let mut edges = chosen_edges(k);
    if let Some(at) = pointer {
        let near = k
            .joins
            .open
            .iter()
            .filter_map(|e| grip_of(k, proj, *e))
            .map(|g| (g.edge, distance_to_segment(at, g.middle, g.at)))
            .filter(|(_, d)| *d <= REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(e, _)| e)
            .or_else(|| open_edge_at(k, proj, at));
        edges.extend(near.filter(|e| !edges.contains(e)));
    }
    edges.into_iter().filter_map(|e| grip_of(k, proj, e)).collect()
}

/// The grip under `at` on the screen, if any: a point of the surface nearer than it goes first.
pub(super) fn grip_at(k: &EditSurface, proj: &crate::viewport::Proj, at: egui::Pos2) -> Option<Grip> {
    if handle_at(k, proj, at).is_some() {
        return None;
    }
    grips(k, proj, Some(at)).into_iter().filter(|g| g.at.distance(at) <= REACH).min_by(|a, b| a.at.distance(at).total_cmp(&b.at.distance(at)))
}

/// Where the pointer at `at` is: on the scan under it, when points are snapped there and it is met
/// within reach of the plane of the screen through `level`; else in that plane.
fn place_at(app: &SolveApp, k: &EditSurface, proj: &crate::viewport::Proj, at: egui::Pos2, level: Vec3) -> Option<Vec3> {
    let (o, d) = proj.ray(at);
    let n = proj.cam.back();
    let den = d.dot(n);
    let in_plane = (den.abs() > 1e-12).then(|| o + d * ((level - o).dot(n) / den));
    let reach = if k.snap_reach > 0.0 { k.snap_reach } else { f64::INFINITY };
    let scan = scan_of(k).filter(|_| k.snap == SNAP_POINTER);
    let under = scan.and_then(|scan| crate::scan_snap::scan_hit(app, proj, at, Some(&scan))).map(|(_, p)| p);
    under.filter(|p| in_plane.is_none_or(|q| p.dist(q) <= reach)).or(in_plane)
}

/// The scan the faces are measured against.
pub(super) fn scan_of(k: &EditSurface) -> Option<String> {
    loaded(k).and_then(|l| l.covered.as_ref().map(|c| c.scan.clone()))
}

/// A press on the grip under `at`: its edge is taken, or the whole run chosen when it is in it.
pub(super) fn begin(app: &mut SolveApp, proj: &crate::viewport::Proj, at: egui::Pos2) -> bool {
    let Some(k) = dialog(app).map(|k| &*k) else { return false };
    let Some(grip) = grip_at(k, proj, at) else { return false };
    let (Some(middle), Some(out)) = (k.shown.get(grip.edge.0).and_then(|f| grip.edge.1.at(f, 0.5)), pull::outward(&k.shown, grip.edge)) else {
        return false;
    };
    let run = chosen_edges(k);
    let edges = if run.contains(&grip.edge) { run } else { vec![grip.edge] };
    let k = k.clone();
    let from = place_at(app, &k, proj, at, middle).unwrap_or(middle);
    let pressed = crate::gizmo::along(proj, at, middle, out);
    let Some(k) = dialog(app) else { return false };
    k.faces = k.shown.clone();
    k.net = k.shown_net.clone();
    k.note = None;
    let start = Arc::new(k.net.clone());
    let pulling = Pulling { edges, middle, out, pressed, how: None, grip: at - grip.middle, onto: None, draft: Vec::new() };
    k.drag = Some(Box::new(Drag {
        index: 0,
        from,
        with: Vec::new(),
        slide: None,
        dot: false,
        start,
        pull: Some(pulling),
        weld: None,
        onto: None,
        axis: None,
        group: None,
        on_line: false,
    }));
    true
}

/// The edges pulled with the pointer at `to`: onto the scan, or `straight` on.
pub(super) fn drag(app: &mut SolveApp, proj: &crate::viewport::Proj, to: egui::Pos2, straight: bool) {
    let _span = solidcraft_profile::span("view", "edit surface: pull");
    let Some(Kind::ScanEditSurface(k)) = app.dialog.as_ref().map(|d| &d.kind) else { return };
    let Some((drag, p)) = k.drag.as_ref().and_then(|d| Some((d, d.pull.as_ref()?))) else { return };
    // Over another open edge, by the pointer or by the edge pulled along with it: the two are joined,
    // when one edge is pulled.
    let onto = match p.edges.as_slice() {
        [edge] if !straight => {
            [to, to - p.grip].into_iter().find_map(|at| join::other_edge_at(k, proj, at, *edge, join::DROP)).map(|other| (*edge, other))
        }
        _ => None,
    };
    if onto.is_some() {
        if let Some(p) = dialog(app).and_then(|k| k.drag.as_mut()).and_then(|d| d.pull.as_mut()) {
            p.onto = onto;
            p.draft.clear();
        }
        return;
    }
    let how = if straight {
        crate::gizmo::along(proj, to, p.middle, p.out).zip(p.pressed).map(|(now, then)| now - then).filter(|l| *l > 1e-6).map(Pull::Straight)
    } else {
        place_at(app, k, proj, to, drag.from).map(|q| q - drag.from).filter(|d| d.is_finite() && d.len() > 1e-6).map(Pull::By)
    };
    let reach = (k.snap_reach > 0.0).then_some(k.snap_reach);
    let mut draft =
        how.map_or_else(Vec::new, |how| free_form::pulled_draft(&app.session, scan_of(k).as_deref(), &k.faces, &k.joins, &p.edges, how, reach));
    // With Symmetry on, the mirror images too.
    if let Some(pairs) = &k.mirror {
        let twins: Vec<NurbsSurface> = draft.iter().filter_map(|f| symmetric::mirror_face(f, pairs.plane)).collect();
        draft.extend(twins);
    }
    if let Some(p) = dialog(app).and_then(|k| k.drag.as_mut()).and_then(|d| d.pull.as_mut()) {
        (p.how, p.onto, p.draft) = (how, None, draft);
    }
}

/// The grip let go: the faces are added (one step of Undo Last Change), and their far edges
/// chosen. True when a pull was going.
pub(super) fn release(app: &mut SolveApp) -> bool {
    let Some(k) = dialog(app).filter(|k| k.drag.as_ref().is_some_and(|d| d.pull.is_some())) else { return false };
    let Some(p) = k.drag.take().and_then(|d| d.pull) else { return false };
    if let Some((edge, other)) = p.onto {
        join::between(app, edge, other);
        return true;
    }
    let Some(how) = p.how else { return true };
    let reach = (k.snap_reach > 0.0).then_some(k.snap_reach);
    let mirror = k.mirror.as_ref().map(|m| (m.plane, mirror_gap(k)));
    let (scan, faces) = (scan_of(k), k.faces.clone());
    let made = free_form::pulled_faces(&app.session, scan.as_deref(), &faces, &p.edges, how, mirror, reach);
    let Some(k) = dialog(app) else { return true };
    match made {
        Ok((_, made)) => {
            reshaped_to(k, made.faces);
            let far: BTreeSet<usize> = made
                .added
                .iter()
                .filter(|f| k.joins.open.contains(&(**f, Side::LastRow)))
                .flat_map(|f| k.joins.side(&k.shown, *f, Side::LastRow))
                .collect();
            select::pick_many(k, &far.into_iter().collect::<Vec<_>>(), select::How::Replace);
            k.note = None;
        }
        Err(e) => k.note = Some(e.to_string()),
    }
    true
}

/// The grips, and the faces being pulled out, over the picture.
pub(super) fn draw(k: &EditSurface, painter: &egui::Painter, proj: &crate::viewport::Proj, pointer: Option<egui::Pos2>) {
    let t = solidcraft_theme::Tokens::get();
    if let Some(p) = k.drag.as_ref().and_then(|d| d.pull.as_ref()) {
        for face in &p.draft {
            draw_grid(painter, proj, face, egui::Stroke::new(1.0, t.accent_soft), false);
            for side in [Side::FirstRow, Side::LastRow, Side::FirstColumn, Side::LastColumn] {
                cased_line(painter, side_on_screen(proj, face, side), egui::Stroke::new(2.0, t.accent));
            }
        }
        return;
    }
    let hot = pointer.and_then(|at| grip_at(k, proj, at)).map(|g| g.edge);
    let run = chosen_edges(k);
    for g in grips(k, proj, pointer) {
        let taken = hot == Some(g.edge) || hot.is_some_and(|h| run.contains(&h) && run.contains(&g.edge));
        if taken && let Some(face) = k.shown.get(g.edge.0) {
            cased_line(painter, side_on_screen(proj, face, g.edge.1), egui::Stroke::new(4.0, t.accent));
        }
        let colour = if taken { t.accent } else { t.text };
        let way = (g.at - g.middle).normalized();
        let across = egui::vec2(-way.y, way.x);
        cased_segment(painter, [g.middle + way * (HANDLE + 4.0), g.at], egui::Stroke::new(2.0, colour));
        let head = |grow: f32| {
            vec![g.at + way * (8.0 + grow), g.at - way * (2.0 + grow) + across * (6.0 + grow), g.at - way * (2.0 + grow) - across * (6.0 + grow)]
        };
        painter.add(egui::Shape::convex_polygon(head(CASING), casing(), egui::Stroke::NONE));
        painter.add(egui::Shape::convex_polygon(head(0.0), colour, egui::Stroke::NONE));
    }
}
