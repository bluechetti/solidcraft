//! A fitted shape kept as a face trimmed to the region the scan has of it (`make: face`), built
//! from ordinary features so it stays editable and reopens anywhere:
//!
//! - a plane: the region's outline (its open edges, chained into loops and thinned) sketched on
//!   the plane and filled with Patch, the holes in it left open;
//! - a cylinder or a cone: the line of its wall across the height the region spans, sketched on
//!   a plane through the axis and turned with Surface Revolve through the angle the region spans
//!   (all the way round when it wraps);
//! - a sphere: the arc from the pole at the region's middle out to its farthest point, turned
//!   all the way round (a cap);
//! - a torus: the arc of the tube the region spans, turned through the angle it spans round the
//!   axis.

use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

use serde_json::{Value, json};
use solidcore_record::{Plane, Vec3};
use solidcraft_geom::prelude::*;
use solidcraft_scan::fit::{Fitted, Shape};

use super::Mesh;
use crate::params::bad;
use crate::schema::scan::ScanFitFace;
use crate::{EngineError, Result, Session};

/// The most region points read for the spans (the rest skipped evenly).
const SPAN_POINTS: usize = 60_000;
/// A gap round the axis narrower than this is no gap: the region goes all the way round.
const WRAPS_GAP: f64 = 12.0 * PI / 180.0;
/// The most corners an outline keeps after thinning.
const OUTLINE_MOST: usize = 400;
/// A hole in a plane's region smaller than this share of its outline's area is the scan's, not the
/// part's: it is filled.
const LEAST_HOLE: f64 = 0.005;

fn run(s: &mut Session, id: &str, p: Value) -> Result<Value> {
    super::super::find_command(id).ok_or_else(|| EngineError::UnknownCommand(id.into()))?.run_nested(s, &p)
}

fn at(p: Vec3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

fn in_plane(plane: &Plane, p: Vec3) -> [f64; 2] {
    let d = p - plane.origin;
    [d.dot(plane.x), d.dot(plane.y)]
}

/// A new sketch on `plane`, left open for drawing; its id.
fn open_sketch(s: &mut Session, plane: &Plane, name: &str) -> Result<u64> {
    let made = super::new_sketch(s, json!({"plane": {"origin": at(plane.origin), "x_dir": at(plane.x), "y_dir": at(plane.y)}, "name": name}))?;
    made.get("sketch").and_then(Value::as_u64).ok_or_else(|| EngineError::Other("the sketch was not made".into()))
}

/// The curve ids a draw command's reply lists.
fn curves(reply: &Value) -> Vec<Value> {
    let list = reply.get("curves").or_else(|| reply.get("created").and_then(|c| c.get("curves")));
    list.and_then(Value::as_array).cloned().unwrap_or_default()
}

/// Draws in the open sketch and finishes it, or cancels it when drawing fails.
fn drawing<T>(s: &mut Session, draw: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
    match draw(s) {
        Ok(done) => {
            run(s, "sketch.finish", json!({}))?;
            Ok(done)
        }
        Err(e) => {
            let _ = run(s, "sketch.cancel", json!({}));
            Err(e)
        }
    }
}

/// The surface body a feature command made.
fn made_body(reply: &Value) -> Option<String> {
    let named = reply.get("body").and_then(Value::as_str).map(str::to_owned);
    named.or_else(|| ["created_bodies", "bodies"].iter().find_map(|k| reply.get(*k).and_then(Value::as_array)?.first()?.as_str().map(str::to_owned)))
}

/// The region's points, each once, at most [`SPAN_POINTS`] of them.
fn region_points(mesh: &Mesh, triangles: &[usize]) -> Vec<Vec3> {
    let mut seen = vec![false; mesh.positions.len()];
    let mut out = Vec::new();
    for &t in triangles {
        for &v in mesh.triangles.get(t).into_iter().flatten() {
            if let (Some(slot), Some(p)) = (seen.get_mut(v as usize), mesh.positions.get(v as usize))
                && !*slot
            {
                *slot = true;
                out.push(*p);
            }
        }
    }
    let step = out.len().div_ceil(SPAN_POINTS).max(1);
    out.into_iter().step_by(step).collect()
}

/// The span of `angles` (radians) round a circle: where it starts and how far it turns, the
/// widest gap left out; all the way round (`TAU`) when no gap is wider than [`WRAPS_GAP`].
pub(crate) fn span(angles: &mut [f64]) -> (f64, f64) {
    if angles.len() < 2 {
        return (0.0, TAU);
    }
    angles.sort_by(f64::total_cmp);
    let (mut gap, mut after) = (angles[0] + TAU - angles[angles.len() - 1], 0usize);
    for (i, w) in angles.windows(2).enumerate() {
        if w[1] - w[0] > gap {
            gap = w[1] - w[0];
            after = i + 1;
        }
    }
    if gap < WRAPS_GAP { (0.0, TAU) } else { (angles[after], TAU - gap) }
}

/// Two directions square to `axis` and to each other, right-handed with it.
fn across(axis: Vec3) -> (Vec3, Vec3) {
    let e1 = axis.any_perp().normalized().unwrap_or(Vec3::X);
    (e1, axis.cross(e1))
}

/// The region's open edges chained into closed loops (vertex ids).
fn boundary_loops(mesh: &Mesh, triangles: &[usize]) -> Vec<Vec<u32>> {
    let mut count: HashMap<(u32, u32), u32> = HashMap::new();
    for &t in triangles {
        let Some(&[a, b, c]) = mesh.triangles.get(t) else { continue };
        for (p, q) in [(a, b), (b, c), (c, a)] {
            *count.entry((p.min(q), p.max(q))).or_default() += 1;
        }
    }
    let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
    for &t in triangles {
        let Some(&[a, b, c]) = mesh.triangles.get(t) else { continue };
        for (p, q) in [(a, b), (b, c), (c, a)] {
            if count.get(&(p.min(q), p.max(q))) == Some(&1) {
                next.entry(p).or_default().push(q);
            }
        }
    }
    let mut starts: Vec<u32> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut loops = Vec::new();
    for start in starts {
        while let Some(first) = next.get_mut(&start).and_then(Vec::pop) {
            let mut ring = vec![start];
            let mut at_v = first;
            let mut guard = 0usize;
            while at_v != start && guard <= count.len() {
                ring.push(at_v);
                guard += 1;
                match next.get_mut(&at_v).and_then(Vec::pop) {
                    Some(v) => at_v = v,
                    None => break,
                }
            }
            if at_v == start && ring.len() >= 3 {
                loops.push(ring);
            }
        }
    }
    loops
}

/// The signed area of a closed polygon.
fn area(ring: &[[f64; 2]]) -> f64 {
    let n = ring.len();
    (0..n).map(|i| ring[i][0] * ring[(i + 1) % n][1] - ring[(i + 1) % n][0] * ring[i][1]).sum::<f64>() / 2.0
}

fn off_line(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy);
    if len < 1e-12 { (p[0] - a[0]).hypot(p[1] - a[1]) } else { ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx).abs() / len }
}

/// The corners of the open polyline `pts` kept by Douglas-Peucker within `eps`, ends included.
fn thin_open(pts: &[[f64; 2]], eps: f64, out: &mut Vec<[f64; 2]>) {
    let mut keep = vec![false; pts.len()];
    if let Some(last) = pts.len().checked_sub(1) {
        keep[0] = true;
        keep[last] = true;
        let mut stack = vec![(0usize, last)];
        while let Some((i, j)) = stack.pop() {
            if j <= i + 1 {
                continue;
            }
            let (mut far, mut at_k) = (0.0, i);
            for k in i + 1..j {
                let d = off_line(pts[k], pts[i], pts[j]);
                if d > far {
                    far = d;
                    at_k = k;
                }
            }
            if far > eps {
                keep[at_k] = true;
                stack.push((i, at_k));
                stack.push((at_k, j));
            }
        }
    }
    out.extend(pts.iter().zip(&keep).filter(|(_, k)| **k).map(|(p, _)| *p));
}

/// A closed ring thinned within `eps`: split at its first corner and the corner farthest from it.
fn thin_ring(ring: &[[f64; 2]], eps: f64) -> Vec<[f64; 2]> {
    let Some(&first) = ring.first() else { return Vec::new() };
    let far = (0..ring.len()).max_by(|&a, &b| {
        let d = |k: usize| (ring[k][0] - first[0]).hypot(ring[k][1] - first[1]);
        d(a).total_cmp(&d(b))
    });
    let Some(far) = far.filter(|&f| f > 0) else { return ring.to_vec() };
    let mut out = Vec::new();
    thin_open(&ring[..=far], eps, &mut out);
    out.pop();
    let mut back: Vec<[f64; 2]> = ring[far..].to_vec();
    back.push(first);
    thin_open(&back, eps, &mut out);
    out.pop();
    out
}

/// A plane's region: its outline and the holes in it, in the plane's frame, thinned.
fn outlines(mesh: &Mesh, triangles: &[usize], plane: &Plane, tolerance: f64, close: f64) -> Vec<Vec<[f64; 2]>> {
    let mut rings: Vec<Vec<[f64; 2]>> = boundary_loops(mesh, triangles)
        .iter()
        .map(|l| l.iter().filter_map(|&v| mesh.positions.get(v as usize)).map(|p| in_plane(plane, *p)).collect())
        .collect();
    rings.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
    let Some(outer) = rings.first().cloned() else { return Vec::new() };
    let (lo, hi) =
        outer.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
    let size = (hi[0] - lo[0]).hypot(hi[1] - lo[1]);
    // Inlets narrower than `close` of the outline's size filled (a crest's gap in the area round a
    // click); the holes inside are kept as they are.
    if close > 0.0 {
        let shut = solidcraft_scan::wall_outline::closed_ring(&outer, close * size);
        match shut {
            Some(shut) => rings[0] = shut,
            None => return Vec::new(),
        }
    }
    let whole = area(&rings[0]).abs();
    // An outline of triangle edges steps in and out by about an edge: thinned within an edge's
    // length, the steps go and the corners (the points farthest out) stay where they are.
    let mut edges: Vec<f64> = outer.iter().zip(outer.iter().cycle().skip(1)).map(|(a, b)| (b[0] - a[0]).hypot(b[1] - a[1])).collect();
    edges.sort_by(f64::total_cmp);
    let edge = edges.get(edges.len() / 2).copied().unwrap_or(0.0);
    let mut eps = (2.0 * tolerance).max(0.004 * size).max(edge);
    let thin = |eps: f64| -> Vec<Vec<[f64; 2]>> {
        rings
            .iter()
            .enumerate()
            .filter(|(k, r)| *k == 0 || area(r).abs() > LEAST_HOLE * whole)
            .map(|(_, r)| thin_ring(r, eps))
            .filter(|r| r.len() >= 3 && area(r).abs() > 0.0)
            .collect()
    };
    let crosses = |rings: &[Vec<[f64; 2]>]| {
        rings
            .iter()
            .any(|r| solidcraft_scan::wall_outline::crosses_itself(&r.iter().map(|p| solidcore_record::Vec2::new(p[0], p[1])).collect::<Vec<_>>()))
    };
    loop {
        let thinned = thin(eps);
        if thinned.iter().map(Vec::len).sum::<usize>() <= OUTLINE_MOST || eps > size {
            // Thinning takes a corner away when it lies within `eps` of the line through its
            // neighbours, and nothing stops that line from passing the far side of another
            // stretch of the outline: where the area has a narrow neck the thinned ring crosses
            // itself, and the outline as read was refused for it (a helmet, 24 of 45 areas:
            // PRO-MEASUREMENTS.md of 2026-12-02). Thinned closer it keeps the corners that hold
            // the neck open: by halves, down to an eighth, as long as the corners stay few
            // enough. The ring as the scan gives it does not cross itself.
            if crosses(&thinned) {
                for closer in [0.5, 0.25, 0.125] {
                    let again = thin(eps * closer);
                    if again.iter().map(Vec::len).sum::<usize>() <= OUTLINE_MOST && !crosses(&again) {
                        return again;
                    }
                }
            }
            return thinned;
        }
        eps *= 1.5;
    }
}

/// A sketch on `plane` of the outline of the scan's `triangles` and the holes in it, seen square to
/// the plane and thinned; its id.
///
/// With `close` above 0, the outline's inlets narrower than that share of its size are filled
/// first ([`solidcraft_scan::wall_outline::closed_ring`]). Refused when a thinned outline crosses
/// itself: trimmed along it, the sheet would come out broken.
#[allow(clippy::too_many_arguments)]
pub(super) fn outline_sketch(
    s: &mut Session,
    mesh: &Mesh,
    triangles: &[usize],
    plane: &Plane,
    tolerance: f64,
    close: f64,
    name: &str,
    cmd: &str,
) -> Result<u64> {
    let rings = outlines(mesh, triangles, plane, tolerance, close);
    if close > 0.0 && rings.is_empty() {
        return Err(bad(cmd, "the area's outline could not be closed over its inlets"));
    }
    let crossing = |r: &[[f64; 2]]| {
        solidcraft_scan::wall_outline::crosses_itself(&r.iter().map(|p| solidcore_record::Vec2::new(p[0], p[1])).collect::<Vec<_>>())
    };
    if rings.iter().any(|r| crossing(r)) {
        return Err(bad(cmd, "the area's outline crosses itself once thinned"));
    }
    if rings.is_empty() {
        return Err(bad(cmd, "the region has no outline to make a face of: it closes round on itself"));
    }
    let sketch = open_sketch(s, plane, name)?;
    drawing(s, |s| {
        for ring in &rings {
            run(s, "sketch.line", json!({"points": ring, "closed": true}))?;
        }
        Ok(())
    })?;
    Ok(sketch)
}

/// The plane the scan's `triangles` lie across: through their middle, square to the way they face
/// (their normals weighted by area).
pub(super) fn region_plane(mesh: &Mesh, triangles: &[usize]) -> Option<Plane> {
    let (mut facing, mut middle, mut total) = (Vec3::ZERO, Vec3::ZERO, 0.0);
    for &t in triangles {
        let Some(&[a, b, c]) = mesh.triangles.get(t) else { continue };
        let (Some(&a), Some(&b), Some(&c)) = (mesh.positions.get(a as usize), mesh.positions.get(b as usize), mesh.positions.get(c as usize)) else {
            continue;
        };
        let cross = (b - a).cross(c - a);
        let area = cross.len() / 2.0;
        facing += cross;
        middle += (a + b + c) / 3.0 * area;
        total += area;
    }
    let normal = facing.normalized()?;
    if !(total > 0.0) {
        return None;
    }
    let x = normal.any_perp().normalized()?;
    Some(Plane { origin: middle / total, x, y: normal.cross(x) })
}

/// The fitted shape kept as a face trimmed to its region (see the module's note).
pub(super) fn keep_face(s: &mut Session, mesh: &Mesh, fitted: &Fitted, tolerance: f64, cmd: &str) -> Result<ScanFitFace> {
    let points = region_points(mesh, &fitted.triangles);
    if points.len() < 3 {
        return Err(bad(cmd, "the region is too small to make a face of"));
    }
    match fitted.shape {
        Shape::Plane { normal, .. } => {
            let x = normal.any_perp().normalized().unwrap_or(Vec3::X);
            let plane = Plane { origin: fitted.middle, x, y: normal.cross(x) };
            let sketch = outline_sketch(s, mesh, &fitted.triangles, &plane, tolerance, 0.0, "Fitted Face", cmd)?;
            let profiles = super::reconstruct::material_profiles(s, sketch);
            let mut p = json!({"sketch": sketch, "name": "Fitted Face"});
            if let Some(list) = profiles {
                p["profiles"] = json!(list);
            }
            let feature = run(s, "surface.patch", p)?;
            let surface = made_body(&feature).unwrap_or_default();
            Ok(ScanFitFace { surface, sketch, feature, sweep: None })
        }
        Shape::Cylinder { point, axis, radius } => turned(s, &points, point, axis, cmd, |_| radius),
        // From the apex, the radius grows by the half angle's tangent along the axis.
        Shape::Cone { apex, axis, half_angle } => turned(s, &points, apex, axis, cmd, |h| h.max(0.0) * half_angle.tan()),
        Shape::Sphere { center, radius } => {
            let pole = points.iter().fold(Vec3::ZERO, |sum, p| sum + (*p - center)).normalized().unwrap_or(Vec3::Z);
            let farthest = points.iter().filter_map(|p| (*p - center).normalized()).map(|d| d.dot(pole).clamp(-1.0, 1.0).acos()).fold(0.0, f64::max);
            let polar = if farthest > PI - WRAPS_GAP { PI } else { farthest.max(1e-3) };
            let (y, _) = across(pole);
            let plane = Plane { origin: center, x: pole, y };
            let sketch = open_sketch(s, &plane, "Fitted Face")?;
            let ids = drawing(s, |s| {
                let drawn = run(s, "sketch.arc.center_point", json!({"center": [0.0, 0.0], "start": [radius, 0.0], "sweep": polar.to_degrees()}))?;
                Ok(curves(&drawn))
            })?;
            let feature = run(s, "surface.revolve", json!({"sketch": sketch, "curves": ids, "axis": "x", "name": "Fitted Face"}))?;
            let surface = made_body(&feature).unwrap_or_default();
            Ok(ScanFitFace { surface, sketch, feature, sweep: Some(360.0) })
        }
        Shape::Torus { center, axis, major, minor } => {
            let (e1, e2) = across(axis);
            let mut round: Vec<f64> = Vec::with_capacity(points.len());
            let mut tube: Vec<f64> = Vec::with_capacity(points.len());
            for p in &points {
                let v = *p - center;
                let h = v.dot(axis);
                let out = v - axis * h;
                round.push(out.dot(e2).atan2(out.dot(e1)));
                tube.push(h.atan2(out.len() - major));
            }
            let (start, sweep) = span(&mut round);
            let (tube_start, tube_sweep) = span(&mut tube);
            let mid = start + sweep / 2.0;
            let plane = Plane { origin: center, x: axis, y: e1 * mid.cos() + e2 * mid.sin() };
            let sketch = open_sketch(s, &plane, "Fitted Face")?;
            let ids = drawing(s, |s| {
                // In the sketch, x along the axis and y out from it: the tube's middle at (0, major),
                // a point of the tube `psi` round from the outside at (minor sin, major + minor cos).
                let drawn = if tube_sweep >= TAU {
                    run(s, "sketch.circle.two_point", json!({"p0": [-minor, major], "p1": [minor, major]}))?
                } else {
                    let from = [minor * tube_start.sin(), major + minor * tube_start.cos()];
                    run(s, "sketch.arc.center_point", json!({"center": [0.0, major], "start": from, "sweep": -tube_sweep.to_degrees()}))?
                };
                Ok(curves(&drawn))
            })?;
            revolve(s, sketch, ids, sweep)
        }
    }
}

/// A cylinder or a cone: the wall's line across the region's height, at `radius_at` each height
/// along the axis from `origin`, turned through the angle the region spans.
fn turned(s: &mut Session, points: &[Vec3], origin: Vec3, axis: Vec3, cmd: &str, radius_at: impl Fn(f64) -> f64) -> Result<ScanFitFace> {
    let (e1, e2) = across(axis);
    let mut round: Vec<f64> = Vec::with_capacity(points.len());
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for p in points {
        let v = *p - origin;
        let h = v.dot(axis);
        lo = lo.min(h);
        hi = hi.max(h);
        round.push(v.dot(e2).atan2(v.dot(e1)));
    }
    if !(hi - lo > 1e-6) {
        return Err(bad(cmd, "the region has no height along the axis to make a face of"));
    }
    let (start, sweep) = span(&mut round);
    let mid = start + sweep / 2.0;
    let plane = Plane { origin, x: axis, y: e1 * mid.cos() + e2 * mid.sin() };
    let sketch = open_sketch(s, &plane, "Fitted Face")?;
    let lo = if radius_at(lo) <= 0.0 && radius_at(hi) > 0.0 { lo.max(0.0) } else { lo };
    let ids = drawing(s, |s| {
        let drawn = run(s, "sketch.line", json!({"points": [[lo, radius_at(lo)], [hi, radius_at(hi)]]}))?;
        Ok(curves(&drawn))
    })?;
    revolve(s, sketch, ids, sweep)
}

/// The profile turned about the sketch's x axis through `sweep` (radians) centred on the sketch,
/// or all the way round.
fn revolve(s: &mut Session, sketch: u64, ids: Vec<Value>, sweep: f64) -> Result<ScanFitFace> {
    let mut p = json!({"sketch": sketch, "curves": ids, "axis": "x", "name": "Fitted Face"});
    if sweep < TAU {
        p["angle"] = json!(format!("{} deg", sweep.to_degrees()));
        p["symmetric"] = json!(true);
    }
    let feature = run(s, "surface.revolve", p)?;
    let surface = made_body(&feature).unwrap_or_default();
    Ok(ScanFitFace { surface, sketch, feature, sweep: Some(sweep.to_degrees().min(360.0)) })
}

/// A fitted surface trimmed in its own (u, v) ([`trimmed_in_uv`]).
pub(super) struct UvTrim {
    /// Which try made it (from 1), how its outline was thinned (times the tolerance), and whether
    /// its loops are smooth curves or keep the outline's corners.
    pub attempt: usize,
    pub thinned: f64,
    pub smooth: bool,
    /// The outline's corners over all loops, its holes kept, and the holes too small to be the
    /// part's that were left filled.
    pub corners: usize,
    pub holes: usize,
    pub holes_filled: usize,
    /// The small loops the outline made over itself that were cut off, and the largest one's size
    /// across in mm ([`untangled`]).
    pub loops_cut: usize,
    pub largest_cut: f64,
    /// The record's tolerance: 2.001 times how far the trimmed sheet's edges lie from the surface.
    pub gap: f64,
    pub area: f64,
}

/// How [`trimmed_in_uv`] draws the outline, try after try: thinned within this many tolerances
/// (0: every point of the scan's edge), as one smooth curve a loop or with its corners kept.
const UV_TRIES: [(f64, bool); 5] = [(1.0, true), (1.0, false), (0.25, true), (0.25, false), (0.0, false)];
/// The most corners a try's outline may have (the scan's edge unthinned can have thousands).
const UV_MOST: usize = 4 * OUTLINE_MOST;

/// `surface` as the record holds a NURBS surface (a plain B-spline where every weight is 1).
fn surface_record(n: &solidcraft_geom::bspline::NurbsSurface) -> solidcore_record::brep::Surface {
    use solidcore_record::brep::Surface;
    let [nu, nv] = n.count();
    let [u_knots, v_knots] = n.knots().clone();
    let all = || (0..nu).map(move |i| (0..nv).map(move |j| n.point(i, j)));
    if all().flatten().all(|h| h.w == 1.0) {
        return Surface::Spline { u_knots, v_knots, points: all().map(|row| row.map(|h| [h.x, h.y, h.z]).collect()).collect() };
    }
    Surface::RationalSpline { u_knots, v_knots, homogeneous: all().map(|row| row.map(|h| [h.x, h.y, h.z, h.w]).collect()).collect() }
}

/// A closed cubic through `ring`, C1: at each point the tangent is half the step between its
/// neighbours (Catmull and Rom), a Bézier span between each two points.
fn smooth_loop(ring: &[[f64; 2]]) -> solidcore_record::brep::Curve2 {
    let n = ring.len();
    let at = |i: usize| ring[i % n];
    let tangent = |i: usize| {
        let (a, b) = (at(i + n - 1), at(i + 1));
        [(b[0] - a[0]) / 2.0, (b[1] - a[1]) / 2.0]
    };
    let mut knots = vec![0.0; 4];
    let mut points = vec![at(0)];
    for i in 0..n {
        let (p, q, tp, tq) = (at(i), at(i + 1), tangent(i), tangent(i + 1));
        points.push([p[0] + tp[0] / 3.0, p[1] + tp[1] / 3.0]);
        points.push([q[0] - tq[0] / 3.0, q[1] - tq[1] / 3.0]);
        points.push(q);
        knots.extend(std::iter::repeat_n((i + 1) as f64, if i + 1 == n { 4 } else { 3 }));
    }
    solidcore_record::brep::Curve2::Spline { knots, points }
}

/// `ring` with its corners kept: a straight piece between each two points.
fn cornered_loop(ring: &[[f64; 2]]) -> Vec<solidcore_record::brep::Curve2> {
    (0..ring.len())
        .map(|i| solidcore_record::brep::Curve2::Spline { knots: vec![0.0, 0.0, 1.0, 1.0], points: vec![ring[i], ring[(i + 1) % ring.len()]] })
        .collect()
}

/// `ring` with the small loops it makes over itself cut off: where two of its segments cross or
/// touch (a scan's jagged edge, carried to a smooth surface, folds over itself by a fraction of
/// a triangle, and an area's edge that pinches at one point passes it twice), the ring is in two
/// lobes; the smaller is dropped where it holds no more than `least` (mm²), and the ring goes on
/// through the crossing. A crossing whose lobes are both larger is left (the kernel refuses it).
/// Returns the ring, how many loops were cut and the largest one's size across (mm).
fn untangled(mut ring: Vec<[f64; 2]>, least: f64) -> (Vec<[f64; 2]>, usize, f64) {
    let side = |p: [f64; 2], q: [f64; 2], x: [f64; 2]| (q[0] - p[0]) * (x[1] - p[1]) - (q[1] - p[1]) * (x[0] - p[0]);
    let (mut cut, mut largest) = (0, 0.0f64);
    let mut left: std::collections::HashSet<(u64, u64, u64, u64)> = std::collections::HashSet::new();
    let key = |p: [f64; 2], q: [f64; 2]| (p[0].to_bits(), p[1].to_bits(), q[0].to_bits(), q[1].to_bits());
    'again: loop {
        let n = ring.len();
        if n < 4 {
            break;
        }
        // Boxes first: a ring of a thousand points has half a million pairs.
        let boxes: Vec<[f64; 4]> = (0..n)
            .map(|i| {
                let (p, q) = (ring[i], ring[(i + 1) % n]);
                [p[0].min(q[0]), p[1].min(q[1]), p[0].max(q[0]), p[1].max(q[1])]
            })
            .collect();
        for i in 0..n {
            for j in i + 2..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                let (x, y) = (boxes[i], boxes[j]);
                if x[0] > y[2] || y[0] > x[2] || x[1] > y[3] || y[1] > x[3] {
                    continue;
                }
                let (a, b, c, d) = (ring[i], ring[i + 1], ring[j], ring[(j + 1) % n]);
                let (s1, s2, s3, s4) = (side(a, b, c), side(a, b, d), side(c, d, a), side(c, d, b));
                if !(s1 * s2 <= 0.0 && s3 * s4 <= 0.0) || (s1 == 0.0 && s2 == 0.0) || left.contains(&key(a, c)) {
                    continue;
                }
                // Where they meet, and the two lobes: i+1 ..= j, and the rest.
                let t = if s3 == s4 { 0.5 } else { s3 / (s3 - s4) };
                let x = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                let mut inner: Vec<[f64; 2]> = ring[i + 1..=j].to_vec();
                inner.push(x);
                let mut outer: Vec<[f64; 2]> = ring[..=i].to_vec();
                outer.push(x);
                outer.extend_from_slice(&ring[j + 1..]);
                let (small, keep) = if area(&inner).abs() <= area(&outer).abs() { (inner, outer) } else { (outer, inner) };
                if area(&small).abs() > least {
                    left.insert(key(a, c));
                    continue;
                }
                let (lo, hi) = small
                    .iter()
                    .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
                largest = largest.max((hi[0] - lo[0]).hypot(hi[1] - lo[1]));
                cut += 1;
                ring = keep;
                ring.dedup();
                if ring.len() > 1 && ring.first() == ring.last() {
                    ring.pop();
                }
                continue 'again;
            }
        }
        break;
    }
    (ring, cut, largest)
}

/// The fitted `surface` trimmed to the scan's `triangles` in the surface's own (u, v): the
/// region's edge loops (its outline and the holes in it), each point carried to its foot on the
/// surface, thinned there within `tolerance` (measured in mm: u and v scaled by how far the
/// surface runs along each), and given to the kernel as the face's own trim loops
/// (`solidcraft_kernel::sheet_from_trimmed_surface`), which refuses a loop that crosses itself or
/// another. No sketch, no plane the outline is seen square to, no cut of the sheet. A hole
/// smaller than [`LEAST_HOLE`] of the outline's area is the scan's and left filled, as the
/// outline route leaves it; `keep` keeps a sheet in the design (a try it cannot keep is refused
/// like any other); a loop the outline makes over itself holding no more than that
/// is cut off ([`untangled`]). Tried as [`UV_TRIES`] says; each try refused comes back with the
/// kernel's own words, a try that worked with those before it.
pub(super) fn trimmed_in_uv(
    mesh: &Mesh,
    triangles: &[usize],
    surface: &solidcraft_geom::bspline::NurbsSurface,
    tolerance: f64,
    mut keep: impl FnMut(&solidcraft_kernel::Body) -> std::result::Result<(), String>,
) -> (Option<UvTrim>, Vec<(usize, f64, bool, String)>) {
    let mut refusals = Vec::new();
    let refuse_all = |why: String| (None, vec![(1usize, 1.0, true, why)]);
    let Ok(surface) = surface.clamped() else { return refuse_all("the surface's knots could not be clamped".into()) };
    let [[u0, u1], [v0, v1]] = surface.domain();
    // How far the surface runs for a unit of u and of v, on average: (u, v) scaled by these is in mm.
    let (mut su, mut sv, mut count) = (0.0, 0.0, 0usize);
    for i in 0..5 {
        for j in 0..5 {
            let uv = [u0 + (u1 - u0) * (i as f64 + 0.5) / 5.0, v0 + (v1 - v0) * (j as f64 + 0.5) / 5.0];
            if let Some((_, du, dv)) = surface.derivs(uv) {
                su += du.len();
                sv += dv.len();
                count += 1;
            }
        }
    }
    if count == 0 || !(su > 0.0 && sv > 0.0) {
        return refuse_all("the surface has no size along u or v".into());
    }
    let scale = [su / count as f64, sv / count as f64];
    // Each loop of the region's edge at its points' feet, in mm-scaled (u, v), largest first.
    let mut rings: Vec<Vec<[f64; 2]>> = Vec::new();
    for ring in boundary_loops(mesh, triangles) {
        let feet: Option<Vec<[f64; 2]>> = ring
            .iter()
            .map(|&v| {
                let p = mesh.positions.get(v as usize)?;
                let f = solidcraft_scan::surface_edit::foot(&surface, *p)?;
                Some([f.u * scale[0], f.v * scale[1]])
            })
            .collect();
        let Some(feet) = feet else { return refuse_all("a point of the area's edge has no foot on the surface".into()) };
        // The surface spans the area's bounding rectangle, so where the outline reaches the
        // surface's own edge the feet are held to it: a run of them along one edge steps back and
        // forth over itself (the scan's edge is jagged). There the outline is the surface's edge:
        // only the run's two ends are kept.
        let slack = 1e-9 * ((u1 - u0) * scale[0] + (v1 - v0) * scale[1]);
        let edges = |p: &[f64; 2]| {
            [
                (p[0] - u0 * scale[0]).abs() <= slack,
                (p[0] - u1 * scale[0]).abs() <= slack,
                (p[1] - v0 * scale[1]).abs() <= slack,
                (p[1] - v1 * scale[1]).abs() <= slack,
            ]
        };
        let n = feet.len();
        let kept: Vec<[f64; 2]> = (0..n)
            .filter(|&i| {
                let (a, b, c) = (edges(&feet[(i + n - 1) % n]), edges(&feet[i]), edges(&feet[(i + 1) % n]));
                !(0..4).any(|e| a[e] && b[e] && c[e])
            })
            .map(|i| feet[i])
            .collect();
        rings.push(kept);
    }
    rings.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
    let Some(whole) = rings.first().map(|r| area(r).abs()).filter(|a| *a > 0.0) else {
        return refuse_all("the area has no outline to trim to".into());
    };
    let holes_filled = rings.iter().skip(1).filter(|r| area(r).abs() <= LEAST_HOLE * whole).count();
    let (mut loops_cut, mut largest_cut) = (0, 0.0f64);
    let kept: Vec<Vec<[f64; 2]>> = rings
        .into_iter()
        .enumerate()
        .filter(|(k, r)| *k == 0 || area(r).abs() > LEAST_HOLE * whole)
        .map(|(_, r)| {
            let (r, cut, largest) = untangled(r, LEAST_HOLE * whole);
            loops_cut += cut;
            largest_cut = largest_cut.max(largest);
            r
        })
        .collect();
    let record = surface_record(&surface);
    for (k, (thinned, smooth)) in UV_TRIES.into_iter().enumerate() {
        let mut refuse = |why: String| refusals.push((k + 1, thinned, smooth, why));
        let loops: Vec<Vec<[f64; 2]>> = kept
            .iter()
            .map(|r| if thinned > 0.0 { untangled(thin_ring(r, thinned * tolerance), LEAST_HOLE * whole).0 } else { r.clone() })
            .map(|r| r.iter().map(|p| [(p[0] / scale[0]).clamp(u0, u1), (p[1] / scale[1]).clamp(v0, v1)]).collect())
            .collect();
        if loops.iter().any(|r: &Vec<[f64; 2]>| r.len() < 3) {
            refuse("a loop of the outline thins to fewer than three corners".into());
            continue;
        }
        let corners: usize = loops.iter().map(Vec::len).sum();
        if corners > UV_MOST {
            refuse(format!("the outline has {corners} corners, more than the {UV_MOST} a trim takes"));
            continue;
        }
        let curves: Vec<Vec<solidcore_record::brep::Curve2>> =
            loops.iter().map(|r| if smooth { vec![smooth_loop(r)] } else { cornered_loop(r) }).collect();
        let body = match solidcraft_kernel::sheet_from_trimmed_surface(&record, &curves, tolerance) {
            Ok(b) => b,
            Err(e) => {
                refuse(e.to_string());
                continue;
            }
        };
        // The sheet must be a valid body that draws and measures, as the rig asks of any.
        let validity = solidcraft_kernel::validity(&body);
        if let Err(e) = &validity.record {
            refuse(format!("the trimmed sheet fails the record's check: {e}"));
            continue;
        }
        if let Some(solidcraft_kernel::SmlibCheck::Invalid(e)) = &validity.smlib {
            refuse(format!("the trimmed sheet fails the kernel's check: {e}"));
            continue;
        }
        if let Err(e) = body.mesh(&solidcraft_kernel::MeshTolerance::chord(tolerance.max(0.01))) {
            refuse(format!("the trimmed sheet cannot be drawn: {e}"));
            continue;
        }
        let area = match solidcraft_kernel::measure(&body) {
            Ok(m) => m.area,
            Err(e) => {
                refuse(format!("the trimmed sheet cannot be measured: {e}"));
                continue;
            }
        };
        // Kept in the design, and read back from it: a sheet the design cannot keep is no trim.
        if let Err(e) = keep(&body) {
            refuse(format!("the trimmed sheet could not be kept: {e}"));
            continue;
        }
        let gap = solidcraft_kernel::brep_record(&body).map(|r| r.tolerance).unwrap_or(f64::NAN);
        let made = UvTrim { attempt: k + 1, thinned, smooth, corners, holes: loops.len() - 1, holes_filled, loops_cut, largest_cut, gap, area };
        return (Some(made), refusals);
    }
    (None, refusals)
}
