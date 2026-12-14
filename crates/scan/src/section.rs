//! Where a plane cuts the scan: each triangle the plane passes through gives a segment between the
//! two edges it crosses, and the segments are joined through those edges (points at one place
//! counted as one) into runs, closed where they come back round. The runs are in the plane's own
//! coordinates, to sketch from.
//!
//! Sections along a curve (SurfaceCraft's Sections Along Curve): planes square to a path at even
//! steps along it, from end to end of an open path or round a closed one, so a bent part (a
//! handle, a pipe, a rib) gets cross sections that follow it. Each plane's axes are carried along
//! the path from the one before (turned with the path, never spun about it), so sections lofted
//! in order do not twist. Of each cut the loop nearest the path is kept, with the loops inside it
//! (a pipe's bore), or every loop.

use std::collections::HashMap;

use solidcore_record::{Plane, Vec2, Vec3};
use solidcraft_geom::prelude::*;

use crate::{Scan, par, welded};

/// One run of the cut, in the plane's coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub points: Vec<Vec2>,
    /// For each point, a triangle of the scan the run passes through there (the one it comes in
    /// by, for the first point the one it leaves by): what part of the scan the point is on.
    pub triangles: Vec<usize>,
    /// It comes back round to where it began (the first point is not repeated).
    pub closed: bool,
}

/// How many steps the stretch of the axis that closes a half-section is walked in, so that a
/// fitter of the outline sees it as the straight run it is.
const AXIS_STEPS: usize = 12;

/// One side of a cut through a turned part's axis: the parts of `runs` (in a plane whose X runs
/// along the axis, Y the distance from it) with `side` × y at least 0, each as points and whether
/// it is closed. A loop that crosses the axis is cut there and closed along it, from where it
/// comes back to the axis to where it left (a solid part's half profile, ready to revolve); a loop
/// wholly on the side is kept as it is (a ring's section); an open run gives its stretches on the
/// side, closed along the axis when both ends come down to it (within `reach`: a scan's last
/// triangles stop short of it), else left open.
pub fn half(runs: &[Run], side: f64, reach: f64) -> Vec<(Vec<Vec2>, bool)> {
    let side = if side < 0.0 { -1.0 } else { 1.0 };
    let mut out = Vec::new();
    // A stretch closed along the axis: the axis walked from its last point back to its first.
    let along_axis = |mut points: Vec<Vec2>| {
        let (Some(&first), Some(&last)) = (points.first(), points.last()) else { return points };
        for i in 1..AXIS_STEPS {
            points.push(Vec2::new(last.x + (first.x - last.x) * i as f64 / AXIS_STEPS as f64, 0.0));
        }
        points
    };
    let crossing = |p: Vec2, q: Vec2| Vec2::new(p.x + (q.x - p.x) * (p.y / (p.y - q.y)), 0.0);
    for run in runs {
        let points: Vec<Vec2> = run.points.iter().map(|p| Vec2::new(p.x, side * p.y)).collect();
        let n = points.len();
        if n < 2 {
            continue;
        }
        if run.closed {
            if points.iter().all(|p| p.y >= 0.0) {
                out.push((points, true));
                continue;
            }
            // From a point below the axis, round once: each stretch above it, crossing to crossing.
            let Some(start) = points.iter().position(|p| p.y < 0.0) else { continue };
            let mut kept: Vec<Vec2> = Vec::new();
            for k in 0..n {
                let (p, q) = (points[(start + k) % n], points[(start + k + 1) % n]);
                if p.y >= 0.0 {
                    kept.push(p);
                }
                if (p.y >= 0.0) != (q.y >= 0.0) {
                    kept.push(crossing(p, q));
                    if p.y >= 0.0 {
                        if kept.len() >= 3 {
                            out.push((along_axis(std::mem::take(&mut kept)), true));
                        }
                        kept.clear();
                    }
                }
            }
            continue;
        }
        let mut kept: Vec<Vec2> = Vec::new();
        let mut finish = |mut kept: Vec<Vec2>| {
            if kept.len() < 2 {
                return;
            }
            // An end that stops within reach of the axis is taken down to it.
            let last = kept.len() - 1;
            for end in [0, last] {
                if kept[end].y > 0.0 && kept[end].y <= reach {
                    kept[end].y = 0.0;
                }
            }
            if kept[0].y == 0.0 && kept[last].y == 0.0 && kept.len() >= 3 {
                out.push((along_axis(kept), true));
            } else {
                out.push((kept, false));
            }
        };
        for k in 0..n {
            let p = points[k];
            if p.y >= 0.0 {
                kept.push(p);
            }
            let Some(&q) = points.get(k + 1) else { continue };
            if (p.y >= 0.0) != (q.y >= 0.0) {
                kept.push(crossing(p, q));
                if p.y >= 0.0 {
                    finish(std::mem::take(&mut kept));
                }
            }
        }
        finish(kept);
    }
    out
}

fn pair(a: u32, b: u32) -> u64 {
    (u64::from(a.min(b)) << 32) | u64::from(a.max(b))
}

/// The runs where `plane` cuts the scan, longest first: Section's loops to sketch from, joined
/// where a missing or folded triangle of the scan breaks them ([`joined_across_a_break`]).
pub fn section(scan: &Scan, plane: &Plane) -> Vec<Run> {
    let weld = welded(scan.positions);
    by_length(joined_across_a_break(cut(scan, &weld, plane), scan, &weld))
}

/// The cut of `plane` through the scan as its triangles have it, with the scan's points already
/// welded (`weld`, as [`crate::welded`] gives them), for many planes through one scan: a run
/// ends wherever the scan's triangles stop or fold, a hole of one triangle included. For the
/// tools that follow the scan's own topology (Stacked Extrudes from Scan's slices, a line on the surface, which
/// drapes across a hole); [`section`] joins the breaks.
pub(crate) fn section_welded(scan: &Scan, weld: &[u32], plane: &Plane) -> Vec<Run> {
    by_length(cut(scan, weld, plane).into_iter().map(|(r, _)| r).collect())
}

/// Longest first.
fn by_length(mut runs: Vec<Run>) -> Vec<Run> {
    let length = |r: &Run| r.points.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>();
    runs.sort_by(|a, b| length(b).total_cmp(&length(a)));
    runs
}

/// [`section`] with the scan's points already welded.
/// The runs where `plane` cuts the scan, each with the keys of the crossed edges its first and
/// last points are on, unsorted.
fn cut(scan: &Scan, weld: &[u32], plane: &Plane) -> Vec<(Run, (u64, u64))> {
    let height = |v: u32| {
        let h = plane.height(scan.positions[v as usize]);
        // A point on the plane counts as just above it, so each crossing is on an edge between sides.
        if h == 0.0 { f64::MIN_POSITIVE } else { h }
    };
    let crossing = |a: u32, b: u32| -> Vec3 {
        let (ha, hb) = (height(a), height(b));
        let (pa, pb) = (scan.positions[a as usize], scan.positions[b as usize]);
        pa + (pb - pa) * (ha / (ha - hb))
    };
    // Each crossed edge, where it is crossed; each crossing triangle is a segment between the two
    // edges it crosses; each edge's segments, in the order its triangles come.
    let mut at: HashMap<u64, Vec3> = HashMap::new();
    let mut segments: Vec<(u64, u64, usize)> = Vec::new();
    let mut on: HashMap<u64, Vec<usize>> = HashMap::new();
    // The triangles the plane crosses and the two edges it crosses on each, found in runs side by
    // side and taken in the triangles' order: a water pump's Reconstruct cut its 8 million
    // triangles one after another for every slice, most of its 14 s (2026-12-13).
    let count = scan.triangle_count();
    let runs = crate::par::threads().max(1) * 4;
    let size = count.div_ceil(runs).max(1);
    let crossing_triangles: Vec<(usize, [(u32, u32); 2])> = crate::par::map(count.div_ceil(size), |r| {
        let mut found = Vec::new();
        for t in r * size..((r + 1) * size).min(count) {
            if scan.corners(t).is_none() {
                continue;
            }
            let [a, b, c] = scan.triangles[t].map(|i| weld[i as usize]);
            if a == b || b == c || c == a {
                continue;
            }
            let above = [a, b, c].map(|v| height(v) > 0.0);
            let mut crossed = [(0u32, 0u32); 2];
            let mut n = 0;
            for (k, (p, q)) in [(a, b), (b, c), (c, a)].into_iter().enumerate() {
                if above[k] != above[(k + 1) % 3] {
                    if n < 2 {
                        crossed[n] = (p, q);
                    }
                    n += 1;
                }
            }
            if n == 2 {
                found.push((t, crossed));
            }
        }
        found
    })
    .into_iter()
    .flatten()
    .collect();
    for (t, [(p1, q1), (p2, q2)]) in crossing_triangles {
        let (k1, k2) = (pair(p1, q1), pair(p2, q2));
        at.entry(k1).or_insert_with(|| crossing(p1.min(q1), p1.max(q1)));
        at.entry(k2).or_insert_with(|| crossing(p2.min(q2), p2.max(q2)));
        on.entry(k1).or_default().push(segments.len());
        on.entry(k2).or_default().push(segments.len());
        segments.push((k1, k2, t));
    }
    let other = |seg: usize, edge: u64| if segments[seg].0 == edge { segments[seg].1 } else { segments[seg].0 };
    // Which segment a run goes on by, having come to an edge by another. An edge two triangles
    // share: the one to the other. An edge three or more share (a triangle folded over, two
    // sheets through one edge, two blocks standing wall to wall): the segments are paired
    // straightest on first (the most opposite ways from the crossing), then the next straightest
    // of what is left, so a run passes through as the surface does, an outline still turns its
    // own corner there, and the odd one out (a folded flap) ends there by itself. Taking the
    // first free segment instead sent a run up the flap and stranded the surface's own next
    // piece on a sound edge, a loop left open where the scan has no hole.
    let mut onward: HashMap<(u64, usize), usize> = HashMap::new();
    for (&edge, segs) in &on {
        match segs[..] {
            [_] => {}
            [a, b] => {
                onward.insert((edge, a), b);
                onward.insert((edge, b), a);
            }
            _ => {
                let Some(&here) = at.get(&edge) else { continue };
                let way = |seg: usize| at.get(&other(seg, edge)).and_then(|p| (*p - here).normalized());
                let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
                for (i, &a) in segs.iter().enumerate() {
                    for &b in &segs[i + 1..] {
                        if let (Some(da), Some(db)) = (way(a), way(b)) {
                            pairs.push((da.dot(db), a, b));
                        }
                    }
                }
                pairs.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
                for (_, a, b) in pairs {
                    if !onward.contains_key(&(edge, a)) && !onward.contains_key(&(edge, b)) {
                        onward.insert((edge, a), b);
                        onward.insert((edge, b), a);
                    }
                }
            }
        }
    }
    // Walk the segments: from where a run ends (a segment nothing goes on from at its edge)
    // first, so open runs come out whole, then round what is left, which closes.
    let mut edges: Vec<u64> = on.keys().copied().collect();
    edges.sort_unstable();
    let mut starts: Vec<(u64, usize)> = Vec::new();
    for &e in &edges {
        starts.extend(on[&e].iter().filter(|&&g| !onward.contains_key(&(e, g))).map(|&g| (e, g)));
    }
    for &e in &edges {
        starts.extend(on[&e].iter().map(|&g| (e, g)));
    }
    let mut used = vec![false; segments.len()];
    let mut runs = Vec::new();
    for (first, first_segment) in starts {
        if used[first_segment] {
            continue;
        }
        let mut keys = vec![(first, segments[first_segment].2)];
        let (mut edge, mut segment) = (first, first_segment);
        let closed = loop {
            used[segment] = true;
            edge = other(segment, edge);
            keys.push((edge, segments[segment].2));
            match onward.get(&(edge, segment)) {
                Some(&next) if !used[next] => segment = next,
                // Back where it began, to go on by the segment it left by: round once.
                Some(&next) if next == first_segment && edge == first => {
                    keys.pop();
                    break keys.len() > 2;
                }
                _ => break false,
            }
        };
        let (points, triangles): (Vec<Vec2>, Vec<usize>) = keys.iter().filter_map(|(k, t)| at.get(k).map(|p| (plane.to_local(*p), *t))).unzip();
        if points.len() >= 2 {
            let ends = (keys.first().map_or(0, |k| k.0), keys.last().map_or(0, |k| k.0));
            runs.push((Run { points, triangles, closed }, ends));
        }
    }
    runs
}

/// The open runs of a cut joined where a scan's triangles break them: an edge with one triangle
/// (a triangle the scanner missed) or with three (a triangle folded over, as gathering a scan's
/// points into cells leaves some) stops the walk, and the loop comes back in pieces whose ends
/// are a triangle or two apart. Two ends are joined when their crossed edges are one edge, share
/// a vertex, or have vertices one mesh edge apart, nearest first, each end once; a chain of
/// pieces that comes back round is closed. A gap wider than that (a real hole in the scan, more
/// than two triangles across) stays open. Each run comes with the keys of the edges its first
/// and last points are on.
fn joined_across_a_break(runs: Vec<(Run, (u64, u64))>, scan: &Scan, weld: &[u32]) -> Vec<Run> {
    let (mut out, open): (Vec<Run>, Vec<(Run, (u64, u64))>) = {
        let (closed, open): (Vec<_>, Vec<_>) = runs.into_iter().partition(|(r, _)| r.closed);
        (closed.into_iter().map(|(r, _)| r).collect(), open)
    };
    if open.is_empty() {
        return out;
    }
    let verts = |k: u64| [(k >> 32) as u32, k as u32];
    // The open ends' vertices, each with the vertices one mesh edge from it (and itself).
    let mut ring: HashMap<u32, Vec<u32>> = HashMap::new();
    for (_, (a, b)) in &open {
        for v in verts(*a).into_iter().chain(verts(*b)) {
            ring.entry(v).or_insert_with(|| vec![v]);
        }
    }
    for t in scan.triangles {
        let c = t.map(|i| weld[i as usize]);
        for v in c {
            if let Some(r) = ring.get_mut(&v) {
                r.extend(c.iter().copied().filter(|w| *w != v));
            }
        }
    }
    let near = |a: u64, b: u64| a == b || verts(a).iter().any(|v| ring.get(v).is_some_and(|r| verts(b).iter().any(|w| r.contains(w))));
    // End e = 2·run + side (0 its first point, 1 its last).
    let end_key = |e: usize| if e.is_multiple_of(2) { open[e / 2].1.0 } else { open[e / 2].1.1 };
    let end_point = |e: usize| {
        let r = &open[e / 2].0;
        if e.is_multiple_of(2) { r.points[0] } else { r.points[r.points.len() - 1] }
    };
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for a in 0..2 * open.len() {
        for b in a + 1..2 * open.len() {
            // A piece's own two ends are joined (it closes) only where it is a loop all but for
            // the break: a piece across one or two triangles is a folded flap's, not a loop.
            if a / 2 == b / 2 && open[a / 2].0.points.len() < 4 {
                continue;
            }
            if near(end_key(a), end_key(b)) {
                pairs.push((end_point(a).dist(end_point(b)), a, b));
            }
        }
    }
    pairs.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    let mut mate: Vec<Option<usize>> = vec![None; 2 * open.len()];
    for (_, a, b) in pairs {
        if mate[a].is_none() && mate[b].is_none() {
            mate[a] = Some(b);
            mate[b] = Some(a);
        }
    }
    // Follow the joins: from a run end no join reaches first, so chains come out whole, then
    // round what is left, which closes.
    let mut done = vec![false; open.len()];
    let firsts: Vec<usize> = (0..2 * open.len()).filter(|&e| mate[e].is_none()).chain(0..2 * open.len()).collect();
    for start in firsts {
        if done[start / 2] {
            continue;
        }
        let mut run = Run { points: Vec::new(), triangles: Vec::new(), closed: false };
        let mut e = start;
        loop {
            let (r, _) = &open[e / 2];
            done[e / 2] = true;
            // Enter at end e, leave at the other end of the same run.
            let forward = e.is_multiple_of(2);
            let n = r.points.len();
            for i in 0..n {
                let j = if forward { i } else { n - 1 - i };
                run.points.push(r.points[j]);
                run.triangles.push(r.triangles[j]);
            }
            let leave = e ^ 1;
            match mate[leave] {
                Some(next) if next == start => {
                    run.closed = true;
                    break;
                }
                Some(next) if !done[next / 2] => e = next,
                _ => break,
            }
        }
        out.push(run);
    }
    out
}

/// A place along a path where a section is cut: the plane square to the path there, its origin
/// on the path and its axes carried along from the station before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Station {
    pub plane: Plane,
    /// How far along the path, in mm.
    pub along: f64,
}

impl Station {
    /// The way the path goes here: the plane's normal.
    pub fn tangent(&self) -> Vec3 {
        self.plane.normal()
    }
}

/// Whether a path comes back round to where it began.
pub fn is_closed(path: &[Vec3]) -> bool {
    let length: f64 = path.windows(2).map(|w| w[0].dist(w[1])).sum();
    path.len() >= 4 && path.first().zip(path.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-6 * length.max(1.0))
}

/// `count` stations evenly along `path` by length: from end to end of an open path (its middle
/// for one), round a closed one from its start. None for a path with no length.
pub fn stations(path: &[Vec3], count: usize) -> Vec<Station> {
    let mut along = vec![0.0];
    for w in path.windows(2) {
        along.push(along[along.len() - 1] + w[0].dist(w[1]));
    }
    let length = along[along.len() - 1];
    if !(length > 0.0) || count == 0 || path.len() < 2 {
        return Vec::new();
    }
    let closed = is_closed(path);
    // The direction at a distance along: the segment's there, or across a joint, both sides'.
    let tangent_at = |k: usize| -> Option<Vec3> {
        let d = path[k + 1] - path[k];
        d.normalized()
    };
    let mut stations: Vec<Station> = Vec::with_capacity(count);
    let mut x: Option<Vec3> = None;
    let mut segment = 0;
    for i in 0..count {
        let s = if closed {
            length * i as f64 / count as f64
        } else if count == 1 {
            length / 2.0
        } else {
            length * i as f64 / (count - 1) as f64
        };
        while segment + 2 < along.len() && along[segment + 1] < s {
            segment += 1;
        }
        let span = along[segment + 1] - along[segment];
        let t = if span > 0.0 { ((s - along[segment]) / span).clamp(0.0, 1.0) } else { 0.0 };
        let point = path[segment] + (path[segment + 1] - path[segment]) * t;
        // On a joint, square to the segments either side.
        let here = (segment..path.len() - 1).find_map(tangent_at).or_else(|| (0..segment).rev().find_map(tangent_at));
        let beside = if t >= 1.0 && segment + 2 < path.len() {
            (segment + 1..path.len() - 1).find_map(tangent_at)
        } else if t <= 0.0 && segment > 0 {
            (0..segment).rev().find_map(tangent_at)
        } else if t <= 0.0 && closed {
            (0..path.len() - 1).rev().find_map(tangent_at)
        } else {
            None
        };
        let tangent = match (here, beside) {
            (Some(h), Some(b)) => (h + b).normalized().unwrap_or(h),
            (Some(h), None) => h,
            (None, _) => continue,
        };
        // The x axis: the last one with its part along the new tangent taken away, else any
        // direction square to the tangent.
        let carried = x.and_then(|x| (x - tangent * x.dot(tangent)).normalized());
        let any = || {
            let pick = if tangent.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
            (pick - tangent * pick.dot(tangent)).normalized()
        };
        let Some(axis) = carried.or_else(any) else { continue };
        let Some(y) = tangent.cross(axis).normalized() else { continue };
        x = Some(axis);
        stations.push(Station { plane: Plane { origin: point, x: axis, y }, along: s });
    }
    stations
}

/// One section along a path: its station and the runs of the cut kept, in its plane's
/// coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Along {
    pub station: Station,
    pub runs: Vec<Run>,
}

/// Whether `q` is inside the closed `ring` (even-odd).
fn inside(q: Vec2, ring: &[Vec2]) -> bool {
    let mut odd = false;
    for k in 0..ring.len() {
        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
        if (a.y > q.y) != (b.y > q.y) && q.x < a.x + (b.x - a.x) * (q.y - a.y) / (b.y - a.y) {
            odd = !odd;
        }
    }
    odd
}

fn area(r: &Run) -> f64 {
    let n = r.points.len();
    (0..n).map(|k| r.points[k].x * r.points[(k + 1) % n].y - r.points[(k + 1) % n].x * r.points[k].y).sum::<f64>().abs() / 2.0
}

/// Of a section's runs, the loop round the path's point (the plane's origin) with the loops inside
/// it: inside an odd number of loops the point is in the material and the innermost is its
/// outline; inside an even number it is in a hole (a pipe's bore), whose outline is the next one
/// out. Round none, the run nearest the point within `reach`.
fn nearest(runs: Vec<Run>, reach: f64) -> Vec<Run> {
    let centre = Vec2::new(0.0, 0.0);
    let mut round: Vec<usize> = (0..runs.len()).filter(|&k| runs[k].closed && inside(centre, &runs[k].points)).collect();
    round.sort_by(|&a, &b| area(&runs[a]).total_cmp(&area(&runs[b])));
    let outline = match round.len() {
        0 => {
            let away = |r: &Run| r.points.iter().map(|p| p.dist(centre)).fold(f64::INFINITY, f64::min);
            let near = (0..runs.len()).map(|k| (k, away(&runs[k]))).filter(|(_, d)| *d <= reach).min_by(|a, b| a.1.total_cmp(&b.1));
            match near {
                Some((k, _)) => k,
                None => return Vec::new(),
            }
        }
        n if n % 2 == 1 => round[0],
        _ => round[1],
    };
    let outer = &runs[outline];
    let holes = (0..runs.len())
        .filter(|&k| k != outline && outer.closed && runs[k].closed && runs[k].points.first().is_some_and(|q| inside(*q, &outer.points)));
    std::iter::once(outline).chain(holes).map(|k| runs[k].clone()).collect()
}

/// The sections of the scan square to `path` at `count` stations along it: of each cut the loop
/// round the path, with the loops inside it, or the run nearest the path within `reach`
/// ([`nearest`]); or, with `every`, every run the plane cuts. A station whose plane cuts nothing
/// kept has no runs.
pub fn along(scan: &Scan, path: &[Vec3], count: usize, every: bool, reach: f64) -> Vec<Along> {
    let stations = stations(path, count);
    if stations.is_empty() {
        return Vec::new();
    }
    let weld = welded(scan.positions);
    par::map(stations.len(), |i| {
        let station = stations[i];
        let mut runs = by_length(joined_across_a_break(cut(scan, &weld, &station.plane), scan, &weld));
        if !every {
            runs = nearest(runs, reach);
        }
        Along { station, runs }
    })
}

#[cfg(test)]
mod tests {
    use cad_geom::det::DetMath as _;
    /// A sphere of radius `r` as a UV mesh, made into a scan by `degraded` (triangles `edge` long,
    /// noise `sigma`, seed fixed): its points and triangles.
    fn scanned_sphere(r: f64, edge: f64, sigma: f64, seed: u64) -> (Vec<solidcore_record::Vec3>, Vec<[u32; 3]>) {
        use solidcraft_testkit::scan_degrade::{Degrade, Scan, degraded};
        let (nu, nv) = (240usize, 120usize);
        let mut points = vec![[0.0, 0.0, -r]];
        for j in 1..nv {
            let lat = -std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * j as f64 / nv as f64;
            for i in 0..nu {
                let lon = 2.0 * std::f64::consts::PI * i as f64 / nu as f64;
                points.push([r * lat.det_cos() * lon.det_cos(), r * lat.det_cos() * lon.det_sin(), r * lat.det_sin()]);
            }
        }
        points.push([0.0, 0.0, r]);
        let ring = |j: usize, i: usize| (1 + (j - 1) * nu + i % nu) as u32;
        let top = (points.len() - 1) as u32;
        let mut triangles = Vec::new();
        for i in 0..nu {
            triangles.push([0, ring(1, i + 1), ring(1, i)]);
            triangles.push([top, ring(nv - 1, i), ring(nv - 1, i + 1)]);
        }
        for j in 1..nv - 1 {
            for i in 0..nu {
                triangles.push([ring(j, i), ring(j, i + 1), ring(j + 1, i + 1)]);
                triangles.push([ring(j, i), ring(j + 1, i + 1), ring(j + 1, i)]);
            }
        }
        let scan = degraded(&Scan { points, triangles }, &Degrade { seed, edge, sigma, ..Degrade::default() });
        (scan.points.iter().map(|p| solidcore_record::Vec3::new(p[0], p[1], p[2])).collect(), scan.triangles)
    }

    /// A noisy scan of a sphere (1 mm triangles, σ 0.03 mm; 324 of its edges have one triangle
    /// and 304 three, where gathering points into cells folds triangles over): each plane cuts
    /// it in one closed loop, as it cuts the sphere, and the folded triangles' crossings beside it. Before the ends a triangle or two apart were joined
    /// the cut at z −12 came back as 8 or 9 open pieces and at z 17.5 as 3. The loop lies on the
    /// circle of radius √(30² − z²) within the noise and the triangles' chords.
    #[test]
    fn a_noisy_scans_section_is_one_closed_loop_where_the_part_is_cut_once() {
        use super::*;
        for seed in [1u64, 2, 3] {
            let (p, t) = scanned_sphere(30.0, 1.0, 0.03, seed);
            let scan = Scan::new(&p, &t);
            for z in [-12.0, 3.0, 17.5] {
                let plane = Plane { origin: Vec3::new(0.0, 0.0, z), x: Vec3::new(1.0, 0.0, 0.0), y: Vec3::new(0.0, 1.0, 0.0) };
                let runs = section(&scan, &plane);
                let shape: Vec<(usize, bool)> = runs.iter().map(|r| (r.points.len(), r.closed)).collect();
                // One closed loop round the sphere; what else there is are the folded triangles'
                // own crossings (a flap's two points, two flaps' four closed on each other), each
                // no longer than a triangle or two (under 3 mm), lying by the loop.
                assert!(runs[0].closed && runs[0].points.len() > 300, "seed {seed} z {z}: {shape:?}");
                let length = |r: &Run| r.points.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>();
                assert!(runs[1..].iter().all(|r| length(r) < 3.0), "seed {seed} z {z}: {shape:?}");
                // Noise σ along the normal moves a cut point σ / cos(latitude) in the plane; the
                // triangles' chords sag e²/8R inside; the worst of a few hundred points within 5σ.
                let rho = (900.0f64 - z * z).sqrt();
                let bound = 5.0 * 0.03 / (rho / 30.0) + 1.0 / (8.0 * 30.0);
                let worst = runs[0].points.iter().map(|q| (q.x.det_hypot(q.y) - rho).abs()).fold(0.0f64, f64::max);
                assert!(worst < bound, "seed {seed} z {z}: {worst} mm off the circle, bound {bound}");
            }
        }
    }

    /// A hole wider than one triangle (a band of the sphere 6 mm wide taken away where the plane
    /// cuts it) is a real gap: the cut stays one open run, its ends the band's width apart.
    #[test]
    fn a_hole_wider_than_a_triangle_leaves_the_section_open() {
        use super::*;
        let (p, t) = scanned_sphere(30.0, 1.0, 0.0, 1);
        let kept: Vec<[u32; 3]> =
            t.iter().copied().filter(|tri| !tri.iter().all(|&i| p[i as usize].x > 0.0 && p[i as usize].y.abs() < 3.0)).collect();
        let scan = Scan::new(&p, &kept);
        let plane = Plane { origin: Vec3::new(0.0, 0.0, 3.0), x: Vec3::new(1.0, 0.0, 0.0), y: Vec3::new(0.0, 1.0, 0.0) };
        let runs = section(&scan, &plane);
        assert_eq!(runs.len(), 1, "{:?}", runs.iter().map(|r| (r.points.len(), r.closed)).collect::<Vec<_>>());
        assert!(!runs[0].closed);
        let (a, b) = (runs[0].points[0], *runs[0].points.last().unwrap());
        assert!(a.dist(b) > 4.0, "ends {} apart", a.dist(b));
    }

    /// A flat strip of triangles (x 0…10, two rows) with a flap folded up from one of its inner
    /// edges, the edge three triangles then share, cut across by the plane y = 0.5: the cut goes
    /// straight through the fold, one run from side to side of the strip (x 0 to 10), and the
    /// flap's crossing is a piece by itself. Whichever order the scan lists the triangles in:
    /// taking the first free triangle at that edge, one of the two orders sent the run up the
    /// flap and left the strip's far half a second piece.
    #[test]
    fn a_cut_goes_straight_through_an_edge_three_triangles_share() {
        use super::*;
        let mut strip: Vec<[Vec3; 3]> = Vec::new();
        for i in 0..10 {
            let (x0, x1) = (f64::from(i), f64::from(i + 1));
            strip.push([Vec3::new(x0, 0.0, 0.0), Vec3::new(x1, 0.0, 0.0), Vec3::new(x1, 1.0, 0.0)]);
            strip.push([Vec3::new(x0, 0.0, 0.0), Vec3::new(x1, 1.0, 0.0), Vec3::new(x0, 1.0, 0.0)]);
        }
        // The flap: on the edge x = 5 between (5, 0) and (5, 1), leaning back over the strip.
        let flap = [Vec3::new(5.0, 0.0, 0.0), Vec3::new(5.0, 1.0, 0.0), Vec3::new(4.2, 0.5, 0.6)];
        for flap_first in [true, false] {
            let mut all = strip.clone();
            if flap_first {
                all.insert(0, flap);
            } else {
                all.push(flap);
            }
            let positions: Vec<Vec3> = all.iter().flatten().copied().collect();
            let triangles: Vec<[u32; 3]> = (0..all.len() as u32).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
            let scan = Scan::new(&positions, &triangles);
            let plane = Plane { origin: Vec3::new(0.0, 0.5, 0.0), x: Vec3::X, y: Vec3::Z };
            let runs = section_welded(&scan, &crate::welded(scan.positions), &plane);
            let spans: Vec<(f64, f64, usize)> = runs
                .iter()
                .map(|r| {
                    let (lo, hi) = r.points.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.x), hi.max(p.x)));
                    (lo, hi, r.points.len())
                })
                .collect();
            assert_eq!(runs.len(), 2, "flap first {flap_first}: {spans:?}");
            assert!(spans[0].0.abs() < 1e-12 && (spans[0].1 - 10.0).abs() < 1e-12, "flap first {flap_first}: the strip's cut runs {spans:?}");
            assert!(runs[0].points.iter().all(|p| p.y.abs() < 1e-12), "the strip's cut stays in the strip");
            assert_eq!(spans[1].2, 2, "the flap's piece: {spans:?}");
        }
    }

    /// Two flat sheets through one line (four triangles on each edge of it), cut across: two
    /// straight runs that pass through each other, not two bent ones or four halves.
    #[test]
    fn a_cut_of_two_sheets_through_one_edge_is_two_straight_runs() {
        use super::*;
        let quad = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| [[a, b, c], [a, c, d]];
        let mut all: Vec<[Vec3; 3]> = Vec::new();
        // The line they share: x = 0, z = 0, y from 0 to 1. One sheet lies in z = 0, the other in x = 0.
        for side in [-1.0, 1.0] {
            all.extend(quad(Vec3::new(0.0, 0.0, 0.0), Vec3::new(side, 0.0, 0.0), Vec3::new(side, 1.0, 0.0), Vec3::new(0.0, 1.0, 0.0)));
            all.extend(quad(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, side), Vec3::new(0.0, 1.0, side), Vec3::new(0.0, 1.0, 0.0)));
        }
        let positions: Vec<Vec3> = all.iter().flatten().copied().collect();
        let triangles: Vec<[u32; 3]> = (0..all.len() as u32).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
        let scan = Scan::new(&positions, &triangles);
        // Cut by y = 0.5, seen in (x, z).
        let plane = Plane { origin: Vec3::new(0.0, 0.5, 0.0), x: Vec3::X, y: Vec3::Z };
        let runs = section_welded(&scan, &crate::welded(scan.positions), &plane);
        assert_eq!(runs.len(), 2, "{runs:?}");
        for r in &runs {
            let (a, z) = (r.points[0], r.points[r.points.len() - 1]);
            let along = Vec2::new(z.x - a.x, z.y - a.y);
            assert!((a.dist(z) - 2.0).abs() < 1e-12, "each runs the whole of its sheet: {r:?}");
            assert!(r.points.iter().all(|p| ((p.x - a.x) * along.y - (p.y - a.y) * along.x).abs() < 1e-12), "straight: {r:?}");
        }
    }

    /// A cup's section through its axis (one loop round the thickness of its wall and bottom,
    /// crossing the axis twice): one side of it is the wall's half, closed along the axis through
    /// the bottom's thickness. A ring's section (two loops, neither on the axis) keeps the loop on
    /// that side. An open run that comes down to the axis at both ends is closed along it; one
    /// that does not is left open.
    #[test]
    fn one_side_of_a_cut_through_an_axis_is_closed_along_it() {
        use super::*;
        let loop_of = |points: &[[f64; 2]]| Run {
            points: points.iter().map(|p| Vec2::new(p[0], p[1])).collect(),
            triangles: vec![0; points.len()],
            closed: true,
        };
        // Height along x, radius y: bottom from x 0 to 3 thick, wall from radius 27 to 30, 60 high.
        let cup = loop_of(&[[0.0, -30.0], [0.0, 30.0], [60.0, 30.0], [60.0, 27.0], [3.0, 27.0], [3.0, -27.0], [60.0, -27.0], [60.0, -30.0]]);
        for side in [1.0, -1.0] {
            let found = half(std::slice::from_ref(&cup), side, 0.1);
            assert_eq!(found.len(), 1, "{found:?}");
            let (points, closed) = &found[0];
            assert!(*closed && points.iter().all(|p| p.y >= 0.0), "{points:?}");
            // The wall's corners are all there, and the axis from the inside of the bottom to its outside.
            for corner in [[0.0, 30.0], [60.0, 30.0], [60.0, 27.0], [3.0, 27.0], [3.0, 0.0], [0.0, 0.0]] {
                assert!(points.iter().any(|p| p.dist(Vec2::new(corner[0], corner[1])) < 1e-9), "{corner:?} of {points:?}");
            }
            let on_axis = points.iter().filter(|p| p.y == 0.0).count();
            assert!(on_axis > 2, "the axis is walked, not jumped: {points:?}");
            let twice_area: f64 = (0..points.len()).map(|i| points[i].cross(points[(i + 1) % points.len()])).sum();
            assert!((twice_area.abs() / 2.0 - (60.0 * 3.0 + 3.0 * 27.0)).abs() < 1e-9, "the wall's half section: {twice_area}");
        }
        let ring =
            [loop_of(&[[0.0, 10.0], [5.0, 10.0], [5.0, 14.0], [0.0, 14.0]]), loop_of(&[[0.0, -10.0], [0.0, -14.0], [5.0, -14.0], [5.0, -10.0]])];
        let found = half(&ring, 1.0, 0.1);
        assert!(found.len() == 1 && found[0].1 && found[0].0.len() == 4 && found[0].0.iter().all(|p| p.y >= 10.0), "{found:?}");
        // A cone's open skin: from near the axis out and back down to near it.
        let open = |points: &[[f64; 2]]| Run {
            points: points.iter().map(|p| Vec2::new(p[0], p[1])).collect(),
            triangles: vec![0; points.len()],
            closed: false,
        };
        let skin = open(&[[0.0, 0.05], [0.0, 20.0], [30.0, 10.0], [30.0, 0.02]]);
        let found = half(std::slice::from_ref(&skin), 1.0, 0.1);
        assert!(found.len() == 1 && found[0].1 && found[0].0[0] == Vec2::new(0.0, 0.0), "taken down to the axis and closed: {found:?}");
        let short = open(&[[0.0, 5.0], [0.0, 20.0], [30.0, 10.0]]);
        let found = half(std::slice::from_ref(&short), 1.0, 0.1);
        assert!(found.len() == 1 && !found[0].1 && found[0].0.len() == 3, "{found:?}");
    }

    use super::*;
    use crate::test_meshes::{fine_cuboid, revolved};

    /// A ring (torus) about Z: its core a circle of radius 30, its tube of radius 5.
    fn ring() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let tube: Vec<[f64; 2]> = (0..48)
            .map(|k| {
                let a = std::f64::consts::TAU * f64::from(k) / 48.0;
                [5.0 * a.det_sin(), 30.0 + 5.0 * a.det_cos()]
            })
            .collect();
        revolved(&tube, 96, true)
    }

    fn core(n: usize) -> Vec<Vec3> {
        (0..=n)
            .map(|k| {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                Vec3::new(30.0 * a.det_cos(), 30.0 * a.det_sin(), 0.0)
            })
            .collect()
    }

    /// A box cut half way up is one closed run round its four sides, in the plane's coordinates.
    /// The noisy sphere's scan (folded triangles and three-face edges among them) cut at 21
    /// heights on one thread and on eight: the same runs, point for point, in the same order. The
    /// triangles a plane crosses are found side by side and taken in their own order.
    #[test]
    fn cuts_on_one_thread_or_many_are_the_same() {
        let (positions, triangles) = scanned_sphere(20.0, 1.0, 0.03, 7);
        let scan = Scan::new(&positions, &triangles);
        let at = |threads: usize| {
            rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("a pool").install(|| {
                (0..21)
                    .map(|k| {
                        let plane = Plane::from_normal(Vec3::new(0.3, -0.2, -19.0 + 1.9 * f64::from(k)), Vec3::new(0.1, 0.2, 1.0)).expect("a plane");
                        section(&scan, &plane)
                            .into_iter()
                            .map(|r| (r.closed, r.points.iter().map(|p| [p.x.to_bits(), p.y.to_bits()]).collect::<Vec<_>>()))
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>()
            })
        };
        let (one, many) = (at(1), at(8));
        assert!(one.iter().filter(|runs| !runs.is_empty()).count() >= 19);
        assert_eq!(one, many);
    }

    #[test]
    fn a_box_cut_across_is_one_closed_square() {
        let (positions, triangles) = fine_cuboid(Vec3::ZERO, Vec3::new(30.0, 20.0, 10.0), 4);
        let plane = Plane::from_normal(Vec3::new(0.0, 0.0, 5.0), Vec3::Z).unwrap();
        let runs = section(&Scan::new(&positions, &triangles), &plane);
        assert_eq!(runs.len(), 1);
        assert!(runs[0].closed);
        let length: f64 = runs[0].points.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() + runs[0].points[0].dist(*runs[0].points.last().unwrap());
        assert!((length - 100.0).abs() < 1e-9, "the box's perimeter: {length}");
        let (lo, hi) = runs[0].points.iter().fold((Vec2::new(f64::MAX, f64::MAX), Vec2::new(f64::MIN, f64::MIN)), |(lo, hi), p| {
            (Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y)))
        });
        assert!(lo.dist(Vec2::new(0.0, 0.0)) < 1e-9 && hi.dist(Vec2::new(30.0, 20.0)) < 1e-9, "{lo:?} {hi:?}");
        let above = Plane::from_normal(Vec3::new(0.0, 0.0, 50.0), Vec3::Z).unwrap();
        assert!(section(&Scan::new(&positions, &triangles), &above).is_empty());
    }

    /// Sections along the core of a ring are each the tube's circle, round the core, in a plane
    /// through the ring's axis; the planes' axes turn with the core, never about it.
    #[test]
    fn sections_along_a_rings_core_are_its_tube() {
        let (positions, triangles) = ring();
        let path = core(200);
        assert!(is_closed(&path));
        let made = along(&Scan::new(&positions, &triangles), &path, 8, false, 10.0);
        assert_eq!(made.len(), 8, "round the closed core");
        for a in &made {
            assert_eq!(a.runs.len(), 1, "one loop at {}", a.station.along);
            let run = &a.runs[0];
            assert!(run.closed);
            let worst = run.points.iter().map(|p| (p.len() - 5.0).abs()).fold(0.0, f64::max);
            assert!(worst < 0.1, "a circle of radius 5 round the core: {worst}");
            // The plane holds the axis: its normal is square to Z, its x stays level or upright.
            assert!(a.station.tangent().z.abs() < 1e-9);
            assert!(a.station.plane.origin.dist(Vec3::new(a.station.plane.origin.x, a.station.plane.origin.y, 0.0)) < 1e-9);
            assert!(a.station.plane.x.z.abs() < 1e-6 || a.station.plane.x.z.abs() > 1.0 - 1e-6, "no twist: {:?}", a.station.plane.x);
        }
    }

    /// A pipe cut along its bore keeps the wall and the bore as one section; a path off to the
    /// side within reach keeps the nearest wall; a path far away cuts nothing kept, but every
    /// loop is still there to ask for.
    #[test]
    fn a_pipe_keeps_its_bore_and_a_far_path_keeps_nothing() {
        // A pipe up Z: outside radius 10, bore 6, from 0 to 40.
        let profile = [[0.0, 6.0], [0.0, 10.0], [40.0, 10.0], [40.0, 6.0]];
        let (positions, triangles) = revolved(&profile, 64, true);
        let scan = Scan::new(&positions, &triangles);
        let up: Vec<Vec3> = vec![Vec3::new(0.0, 0.0, -5.0), Vec3::new(0.0, 0.0, 45.0)];
        let made = along(&scan, &up, 4, false, 5.0);
        let cut: Vec<&Along> = made.iter().filter(|a| !a.runs.is_empty()).collect();
        assert_eq!(cut.len(), 2, "the two stations inside the pipe's length");
        for a in cut {
            let mut radii: Vec<f64> = a.runs.iter().map(|r| r.points.iter().map(|p| p.len()).sum::<f64>() / r.points.len() as f64).collect();
            radii.sort_by(f64::total_cmp);
            assert_eq!(radii.len(), 2, "the wall and its bore");
            assert!((radii[0] - 6.0).abs() < 0.1 && (radii[1] - 10.0).abs() < 0.1, "{radii:?}");
        }
        let far: Vec<Vec3> = vec![Vec3::new(100.0, 0.0, 10.0), Vec3::new(100.0, 0.0, 30.0)];
        assert!(along(&scan, &far, 3, false, 5.0).iter().all(|a| a.runs.is_empty()));
        // Square to Z beside the pipe, every loop.
        let beside: Vec<Vec3> = vec![Vec3::new(30.0, 0.0, 10.0), Vec3::new(30.0, 0.0, 30.0)];
        assert!(along(&scan, &beside, 3, true, 5.0).iter().all(|a| a.runs.len() == 2));
    }

    /// A path with no length, or no stations asked for, gives none; a bent path's stations are
    /// square to it either side of the bend and their axes carried round it.
    #[test]
    fn stations_follow_a_bent_path() {
        assert!(stations(&[Vec3::ZERO, Vec3::ZERO], 4).is_empty());
        assert!(stations(&[Vec3::ZERO, Vec3::X], 0).is_empty());
        let bent = [Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0), Vec3::new(10.0, 10.0, 0.0)];
        let made = stations(&bent, 5);
        assert_eq!(made.len(), 5);
        assert!(made[0].tangent().dist(Vec3::X) < 1e-9 && made[4].tangent().dist(Vec3::Y) < 1e-9);
        assert!(made[2].tangent().dist(Vec3::new(1.0, 1.0, 0.0).normalized().unwrap()) < 1e-9, "square to both at the bend");
        for st in &made {
            assert!(st.plane.x.dot(st.tangent()).abs() < 1e-9 && (st.plane.x.len() - 1.0).abs() < 1e-9);
            assert!(st.plane.x.z.abs() < 1e-9 || st.plane.x.z.abs() > 1.0 - 1e-9, "turned with the path in its plane");
        }
        assert!((made[4].along - 20.0).abs() < 1e-9 && made[0].along == 0.0);
    }
}
