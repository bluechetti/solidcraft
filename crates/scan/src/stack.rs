//! A part read as a stack of slabs along one direction, from the scan's own sections: sliced
//! square to the direction from end to end, the slices whose outlines are alike grouped into a
//! slab, each slab to be built as its middle slice's outline extruded over its height. The way a
//! part is read when the shapes Find All fits make no prism and no turned profile Revolve from Scan can
//! build: a cast flange whose walls are not planes, a wheel's hub, a part with a bore through a
//! square plate (2026-11-29: sections read each of these exactly, holes and all, where the shapes
//! read nothing).

use cad_geom::det::DetMath as _;
use solidcore_record::{Plane, Vec2, Vec3};
use solidcraft_geom::prelude::*;

use crate::Scan;
use crate::budget::Measures;
use crate::profile::{area, contains};
use crate::section::section_welded;

/// One slab: from `low` to `high` along the stack's direction, its outline the slice at `middle`.
#[derive(Clone, Debug, PartialEq)]
pub struct Slab {
    pub low: f64,
    pub high: f64,
    pub middle: f64,
    /// The material's area in the middle slice (holes taken out), mm².
    pub area: f64,
    /// The closed loops of the middle slice (outlines and holes).
    pub loops: usize,
    /// The height of its first slice, the one nearest `low`.
    pub first: f64,
    /// Each closed loop of the first slice and how it leans up the slab.
    pub leans: Vec<Lean>,
    /// The heights of the slices it was read from, low to high.
    pub slices: Vec<f64>,
    /// The box of the scan's loops in its lowest slice and in its highest, in the stack's plane
    /// (along `x` and `y` from its origin): what the scan has at the slab's two ends. What is
    /// built for the slab should stand past neither ([`Slab::straight_past`]).
    pub low_box: (Vec2, Vec2),
    pub high_box: (Vec2, Vec2),
    /// The box of each of those loops by itself, in the lowest slice and in the highest.
    pub low_loops: Vec<(Vec2, Vec2)>,
    pub high_loops: Vec<(Vec2, Vec2)>,
}

impl Slab {
    /// Whether any loop leans more over the slab's height than `tolerance`: then it is built
    /// tapered, loop by loop, not as one straight extrude of its middle.
    pub fn leans(&self, tolerance: f64) -> bool {
        self.leans.iter().any(|l| (l.slope * (self.high - self.low)).abs() > tolerance)
    }

    /// How far a straight slab whose outline's box is `built` (in the stack's plane) would
    /// stand past what the scan has at the slab's lowest slice or at its highest: a straight slab
    /// is its middle slice's outline all the way, and on a wall that leans steeply that is past
    /// the scan at one end by half the slab's height times the lean.
    pub fn straight_past(&self, built: (Vec2, Vec2)) -> f64 {
        past(built, self.low_box).max(past(built, self.high_box))
    }

    /// How far one loop built for the slab, boxed `built` where it meets the slab's low end
    /// (`high` false) or its high end, stands past the scan's own loop there: the loop of that
    /// slice most like it (the nearest by its box's middle and size). A slab's loops together can
    /// lie inside the slice's whole box while one of them stands well past its own loop (a
    /// wheel's spoke tapered out 8 mm inside the barrel's ring).
    pub fn loop_past(&self, built: (Vec2, Vec2), high: bool) -> f64 {
        let loops = if high { &self.high_loops } else { &self.low_loops };
        let middle = |b: &(Vec2, Vec2)| (b.0 + b.1) / 2.0;
        let unlike = |b: &(Vec2, Vec2)| middle(b).dist(middle(&built)) + 0.5 * (b.0.dist(b.1) - built.0.dist(built.1)).abs();
        loops.iter().min_by(|a, b| unlike(a).total_cmp(&unlike(b))).map_or(0.0, |has| past(built, *has))
    }

    /// The slab as a step for each of its slices, for when no one outline holds it: each from
    /// halfway to the slice below to halfway to the slice above, the first from the slab's low
    /// end and the last to its high end; (low, high, the slice's height).
    pub fn steps(&self) -> Vec<(f64, f64, f64)> {
        let n = self.slices.len();
        (0..n)
            .map(|k| {
                let low = if k == 0 { self.low } else { 0.5 * (self.slices[k - 1] + self.slices[k]) };
                let high = if k + 1 == n { self.high } else { 0.5 * (self.slices[k] + self.slices[k + 1]) };
                (low, high, self.slices[k])
            })
            .collect()
    }
}

/// How far the box `built` stands out past the box `has` on its worst side; 0 when it is inside.
pub fn past(built: (Vec2, Vec2), has: (Vec2, Vec2)) -> f64 {
    (has.0.x - built.0.x).max(has.0.y - built.0.y).max(built.1.x - has.1.x).max(built.1.y - has.1.y).max(0.0)
}

/// One closed loop of a slab's first slice, and how it leans.
#[derive(Clone, Debug, PartialEq)]
pub struct Lean {
    /// Its middle (the mean of its points) and the area it encloses, mm².
    pub centre: Vec2,
    pub area: f64,
    /// How far it moves out (the area it encloses growing: a wider outline or a wider hole) for
    /// each mm up the stack: the tangent of its draft; 0 for a wall square to the slices.
    pub slope: f64,
}

/// The slabs along `direction`, heights measured from `origin`; slices lie in planes with axes
/// `x` and `y`.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub origin: Vec3,
    pub direction: Vec3,
    pub x: Vec3,
    pub y: Vec3,
    pub slabs: Vec<Slab>,
    /// The distance between slices.
    pub step: f64,
}

impl Stack {
    /// The plane square to the direction at height `at`.
    pub fn plane_at(&self, at: f64) -> Plane {
        Plane { origin: self.origin + self.direction * at, x: self.x, y: self.y }
    }
}

/// Most slices from end to end; fewer on a short part, never closer than two tolerances.
const MOST_SLICES: usize = 240;
/// Fewest slices from end to end.
const LEAST_SLICES: usize = 8;
/// A loop may lean at most this much (the tangent of its draft) and still be one slab.
const MOST_SLOPE: f64 = 1.0;
/// A slab of fewer slices is a transition (a round, a chamfer between two steps): joined to the
/// neighbour whose area is nearer.
const LEAST_SLAB: usize = 2;

#[derive(Clone, Debug)]
struct Slice {
    at: f64,
    area: f64,
    loops: usize,
    rings: Vec<Ring>,
}

/// One closed loop of a slice: its middle, the area it encloses, its length and its box.
#[derive(Clone, Debug)]
struct Ring {
    centre: Vec2,
    area: f64,
    length: f64,
    low: Vec2,
    high: Vec2,
}

impl Ring {
    fn of(points: &[Vec2]) -> Option<Ring> {
        let n = points.len();
        if n < 3 {
            return None;
        }
        let (mut low, mut high, mut sum) =
            (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), Vec2::new(0.0, 0.0));
        for p in points {
            low = Vec2::new(low.x.min(p.x), low.y.min(p.y));
            high = Vec2::new(high.x.max(p.x), high.y.max(p.y));
            sum += *p;
        }
        let length = (0..n).map(|k| points[k].dist(points[(k + 1) % n])).sum::<f64>();
        let ring = Ring { centre: sum / n as f64, area: 0.5 * area(points).abs(), length, low, high };
        (ring.area.is_finite() && ring.length > 0.0).then_some(ring)
    }
}

/// Which ring of `b` each ring of `a` is: the nearest by middle and by size, each taken once;
/// `None` when they are not as many.
fn matched(a: &[Ring], b: &[Ring]) -> Option<Vec<usize>> {
    if a.len() != b.len() {
        return None;
    }
    let mut order: Vec<usize> = (0..a.len()).collect();
    order.sort_by(|&i, &j| a[j].area.total_cmp(&a[i].area));
    let mut taken = vec![false; b.len()];
    let mut to = vec![0usize; a.len()];
    for i in order {
        let cost = |j: usize| a[i].centre.dist(b[j].centre) + (a[i].area.sqrt() - b[j].area.sqrt()).abs();
        let j = (0..b.len()).filter(|&j| !taken[j]).min_by(|&x, &y| cost(x).total_cmp(&cost(y)))?;
        taken[j] = true;
        to[i] = j;
    }
    Some(to)
}

/// How far ring `b` lies out from ring `a` (the area between them over their mean length: the
/// radii's difference for two circles).
fn moved_out(a: &Ring, b: &Ring) -> f64 {
    (b.area - a.area) / (0.5 * (a.length + b.length))
}

/// Each ring of `run`'s first slice leaning up the run in a line: the line's (offset at the
/// first, slope) fitted to how far the ring lies out in each slice, and how far the worst slice
/// lies off it, out of line or off the box the line gives it. `None` when the slices' loops do
/// not match.
fn leaning(run: &[&Slice]) -> Option<(Vec<(f64, f64)>, f64)> {
    let first = run.first()?;
    let maps: Vec<Vec<usize>> = run.iter().map(|s| matched(&first.rings, &s.rings)).collect::<Option<_>>()?;
    let mut lines = Vec::with_capacity(first.rings.len());
    let mut worst = 0.0f64;
    for (i, ring) in first.rings.iter().enumerate() {
        let points: Vec<(f64, f64, &Ring)> =
            run.iter().zip(&maps).map(|(s, m)| (s.at - first.at, moved_out(ring, &s.rings[m[i]]), &s.rings[m[i]])).collect();
        let n = points.len() as f64;
        let (st, sd) = points.iter().fold((0.0, 0.0), |(st, sd), (t, d, _)| (st + t, sd + d));
        let (mt, md) = (st / n, sd / n);
        let (stt, std) = points.iter().fold((0.0, 0.0), |(stt, std), (t, d, _)| (stt + (t - mt) * (t - mt), std + (t - mt) * (d - md)));
        let slope = if stt > 0.0 { std / stt } else { 0.0 };
        let offset = md - slope * mt;
        for (t, d, other) in &points {
            let out = offset + slope * t;
            let off_box = other.low.dist(ring.low - Vec2::new(out, out)).max(other.high.dist(ring.high + Vec2::new(out, out)));
            worst = worst.max(2.0 * (d - out).abs()).max(off_box / 2.0);
        }
        lines.push((offset, slope));
    }
    Some((lines, worst))
}

/// The material's area of the closed loops a plane cuts (each loop inside an even number of the
/// others adds, inside an odd number takes away), how many loops, and each loop's middle, size
/// and box; `None` where the plane cuts no closed loop.
fn slice(rings: &[Vec<Vec2>]) -> Option<(f64, usize, Vec<Ring>)> {
    if rings.is_empty() {
        return None;
    }
    let mut total = 0.0;
    for (k, ring) in rings.iter().enumerate() {
        let inside = rings.iter().enumerate().filter(|&(j, other)| j != k && ring.first().is_some_and(|p| contains(other, *p))).count();
        let a = 0.5 * area(ring).abs(); // area() is twice the area
        total += if inside % 2 == 0 { a } else { -a };
    }
    let stats: Vec<Ring> = rings.iter().filter_map(|r| Ring::of(r)).collect();
    (total > 0.0 && stats.len() == rings.len()).then_some((total, rings.len(), stats))
}

/// Whether slice `s` belongs to the slab `run` began: as many loops, each loop of the slices
/// leaning up them in a line within `tolerance` (its draft, the same all the way), its box where
/// that line puts it within two tolerances, and no steeper than [`MOST_SLOPE`]. A cone's slices
/// are one slab, built tapered: compared by a share of the part's size (1 %), a wheel's 8°
/// barrel was cut into slabs 4.6 mm apart in radius and built as straight steps (2026-11-29).
fn alike(run: &[Slice], s: &Slice, tolerance: f64) -> bool {
    let Some(first) = run.first() else { return true };
    if first.loops != s.loops {
        return false;
    }
    let all: Vec<&Slice> = run.iter().chain(std::iter::once(s)).collect();
    leaning(&all).is_some_and(|(lines, worst)| worst <= tolerance && lines.iter().all(|(_, slope)| slope.abs() <= MOST_SLOPE))
}

/// The scan read as slabs along `direction` (any length; through `origin`), sliced every two
/// `tolerance`s or [`MOST_SLICES`] from end to end. An error says why there is no stack: the scan
/// too short along the direction, or no slice of it closed.
pub fn read(scan: &Scan, origin: Vec3, direction: Vec3, measures: &Measures) -> Result<Stack, String> {
    let tolerance = measures.form;
    let d = direction.normalized().ok_or_else(|| "the direction has no length".to_string())?;
    if !(tolerance > 0.0) {
        return Err("the tolerance must be above 0".into());
    }
    let x = d.any_perp().normalized().ok_or_else(|| "the direction has no square".to_string())?;
    let y = d.cross(x);
    let (lo, hi) = scan
        .positions
        .iter()
        .map(|p| (*p - origin).dot(d))
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(v), h.max(v)));
    let length = hi - lo;
    if !(length > 4.0 * measures.step) {
        return Err(format!("the scan is only {length:.3} mm long along the direction"));
    }
    let count = ((length / (2.0 * measures.step)) as usize).clamp(LEAST_SLICES, MOST_SLICES);
    let step = length / count as f64;
    let weld = crate::welded(scan.positions);
    let least = measures.speck;
    let slice_at = |at: f64| {
        let plane = Plane { origin: origin + d * at, x, y };
        let rings: Vec<Vec<Vec2>> = section_welded(scan, &weld, &plane)
            .into_iter()
            .filter(|r| r.closed && r.points.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() > least)
            .map(|r| r.points)
            .collect();
        slice(&rings).map(|(area, loops, rings)| Slice { at, area, loops, rings })
    };
    let slices: Vec<Option<Slice>> = (0..count).map(|k| slice_at(lo + (k as f64 + 0.5) * step)).collect();
    // Runs of alike slices; a gap (no closed slice) ends a slab.
    let mut groups: Vec<Vec<Slice>> = Vec::new();
    for s in slices {
        match s {
            None => groups.push(Vec::new()),
            Some(s) => match groups.last_mut() {
                Some(g) if alike(g, &s, tolerance) => g.push(s),
                _ => groups.push(vec![s]),
            },
        }
    }
    groups.retain(|g| !g.is_empty());
    // A short run between two others is a transition: into its neighbour of nearer area, when it touches one.
    let mut k = 0;
    while k < groups.len() {
        if groups[k].len() >= LEAST_SLAB || groups.len() == 1 {
            k += 1;
            continue;
        }
        let area = |g: &Vec<Slice>| g.first().map_or(0.0, |s| s.area);
        let touches = |a: &Vec<Slice>, b: &Vec<Slice>| match (a.last(), b.first()) {
            (Some(x), Some(y)) => (y.at - x.at) <= 1.5 * step,
            _ => false,
        };
        let mine = area(&groups[k]);
        let before = (k > 0 && touches(&groups[k - 1], &groups[k])).then(|| (area(&groups[k - 1]) - mine).abs());
        let after = (k + 1 < groups.len() && touches(&groups[k], &groups[k + 1])).then(|| (area(&groups[k + 1]) - mine).abs());
        let run = groups.remove(k);
        match (before, after) {
            (Some(b), Some(a)) if a < b => {
                let tail = std::mem::take(&mut groups[k]);
                groups[k] = run.into_iter().chain(tail).collect();
            }
            (Some(_), _) => groups[k - 1].extend(run),
            (None, Some(_)) => {
                let tail = std::mem::take(&mut groups[k]);
                groups[k] = run.into_iter().chain(tail).collect();
            }
            // A lone short run: a slab after all.
            (None, None) => {
                groups.insert(k, run);
                k += 1;
            }
        }
    }
    // Where each slab ends: half a step past its last slice, or, where that is further from the
    // end than a body may stand past the scan, found between the slices by halving ([`end_of`]).
    let within =
        |run: &[&Slice]| leaning(run).is_some_and(|(lines, worst)| worst <= tolerance && lines.iter().all(|(_, slope)| slope.abs() <= MOST_SLOPE));
    let ends: Vec<(f64, f64)> = (0..groups.len())
        .map(|k| {
            let g = &groups[k];
            let (Some(first), Some(last)) = (g.first(), g.last()) else { return (lo, hi) };
            let own: Vec<&Slice> = g.iter().filter(|s| s.loops == first.loops).collect();
            let whole = own.len() == g.len() && within(&own);
            let belongs = |s: &Slice| {
                whole && s.loops == first.loops && {
                    let mut run = own.clone();
                    run.push(s);
                    run.sort_by(|a, b| a.at.total_cmp(&b.at));
                    within(&run)
                }
            };
            let low = end_of(first.at, first.at - step, measures.guard, &slice_at, &belongs).max(lo);
            let high = end_of(last.at, last.at + step, measures.guard, &slice_at, &belongs).min(hi);
            (low, high)
        })
        .collect();
    // Two slabs that touch share one end: where the lower one was found to stop.
    let touching =
        |k: usize| k + 1 < groups.len() && matches!((groups[k].last(), groups[k + 1].first()), (Some(a), Some(b)) if (b.at - a.at) <= 1.5 * step);
    let ends: Vec<(f64, f64)> = (0..ends.len())
        .map(|k| {
            let low = if k > 0 && touching(k - 1) {
                shared(ends[k - 1].1, ends[k].0, groups[k - 1].last().map(|s| s.at), groups[k].first().map(|s| s.at))
            } else {
                ends[k].0
            };
            let high = if touching(k) {
                shared(ends[k].1, ends[k + 1].0, groups[k].last().map(|s| s.at), groups[k + 1].first().map(|s| s.at))
            } else {
                ends[k].1
            };
            (low, high)
        })
        .collect();
    let slabs: Vec<Slab> = groups
        .iter()
        .zip(&ends)
        .filter_map(|(g, &(low, high))| {
            let (first, last) = (g.first()?, g.last()?);
            let mid = &g[g.len() / 2];
            // A transition joined to it may have other loops: the lean is read on the slices
            // that match the first.
            let like: Vec<&Slice> = g.iter().filter(|s| s.loops == first.loops).collect();
            // Held to the rule that joined them ([`alike`]): slices a merge put together that lie
            // in no line within the tolerance, or in one steeper than a draft, are a slab with
            // straight walls, not one leaning by whatever line was fitted through them.
            let lines = leaning(&like)
                .filter(|(lines, worst)| *worst <= tolerance && lines.iter().all(|(_, slope)| slope.abs() <= MOST_SLOPE))
                .map(|(lines, _)| lines)
                .unwrap_or_default();
            let leans = first
                .rings
                .iter()
                .enumerate()
                .map(|(i, r)| Lean { centre: r.centre, area: r.area, slope: lines.get(i).map_or(0.0, |l| l.1) })
                .collect();
            let boxed = |s: &Slice| {
                s.rings.iter().fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(low, high), r| {
                    (Vec2::new(low.x.min(r.low.x), low.y.min(r.low.y)), Vec2::new(high.x.max(r.high.x), high.y.max(r.high.y)))
                })
            };
            Some(Slab {
                low,
                high,
                middle: mid.at,
                area: mid.area,
                loops: mid.loops,
                first: first.at,
                leans,
                slices: g.iter().map(|s| s.at).collect(),
                low_box: boxed(first),
                high_box: boxed(last),
                low_loops: first.rings.iter().map(|r| (r.low, r.high)).collect(),
                high_loops: last.rings.iter().map(|r| (r.low, r.high)).collect(),
            })
        })
        .collect();
    if slabs.is_empty() {
        return Err("no slice square to the direction is a closed outline".into());
    }
    Ok(Stack { origin, direction: d, x, y, slabs, step })
}

/// Where a slab ends between `inside` (the height of its last slice) and `outside` (a step past
/// it, where the next slice is another slab's, or none): the middle of the two when that is no
/// further from either than `guard` (a body may stand that far past the scan), else found by
/// halving, slicing the scan between them and asking whether each slice still `belongs`, until
/// the two are within two `guard`s. Half a step was up to 0.75 mm past a wheel's flange at each
/// slab's end, where the model is judged at 0.2 mm.
fn end_of(inside: f64, outside: f64, guard: f64, slice_at: &dyn Fn(f64) -> Option<Slice>, belongs: &dyn Fn(&Slice) -> bool) -> f64 {
    let (mut inside, mut outside) = (inside, outside);
    // At most this many halvings: a thousandth of a step.
    for _ in 0..10 {
        if !((outside - inside).abs() > 2.0 * guard) || !(guard > 0.0) {
            break;
        }
        let middle = 0.5 * (inside + outside);
        if slice_at(middle).is_some_and(|s| belongs(&s)) {
            inside = middle;
        } else {
            outside = middle;
        }
    }
    0.5 * (inside + outside)
}

/// The end two touching slabs share: where the lower was found to stop (`lower_high`) and the
/// upper to start (`upper_low`) when those agree or cross, else the middle of what lies between
/// them (a transition neither holds), kept between their slices.
fn shared(lower_high: f64, upper_low: f64, lower_last: Option<f64>, upper_first: Option<f64>) -> f64 {
    let at = 0.5 * (lower_high + upper_low);
    match (lower_last, upper_first) {
        (Some(a), Some(b)) if a <= b => at.clamp(a, b),
        _ => at,
    }
}

/// A direction asked for to stack along, made unit length; `None` for zero.
pub fn direction(asked: Vec3) -> Option<Vec3> {
    asked.normalized()
}

/// The ways a part with no axis might be stacked, each once (either way round is one): the
/// direction its walls stand along (the one most square to its normals, the normals facing within
/// [`CAP_ANGLE`] of it, its ends, left out and the direction read again), then each way its
/// normals spread (a block's three faces' ways), then any given (`also`: the normals of its
/// largest planes). Read on a sample of [`DIRECTION_SAMPLE`] triangles.
pub fn directions(scan: &Scan, also: &[Vec3]) -> Vec<Vec3> {
    let count = scan.triangle_count();
    let step = (count / DIRECTION_SAMPLE).max(1);
    let normals: Vec<(Vec3, f64)> = (0..count)
        .step_by(step)
        .filter_map(|t| scan.corners(t))
        .filter_map(|[a, b, c]| {
            let cross = (b - a).cross(c - a);
            let twice = cross.len();
            (twice > 0.0 && twice.is_finite()).then(|| (cross / twice, twice / 2.0))
        })
        .collect();
    let least = |keep: &dyn Fn(Vec3) -> bool| -> Option<([f64; 3], [Vec3; 3])> {
        let mut spread = [[0.0f64; 3]; 3];
        for &(n, w) in normals.iter().filter(|(n, _)| keep(*n)) {
            let n = [n.x, n.y, n.z];
            for (row, ni) in spread.iter_mut().zip(n) {
                for (cell, nj) in row.iter_mut().zip(n) {
                    *cell += w * ni * nj;
                }
            }
        }
        solidcraft_geom::inertia::principal(&spread, 0.0)
    };
    let mut found: Vec<Vec3> = Vec::new();
    let mut add = |d: Vec3| {
        if let Some(d) = d.normalized()
            && !found.iter().any(|f| f.dot(d).abs() > SAME_DIRECTION)
        {
            found.push(d);
        }
    };
    if let Some((_, axes)) = least(&|_| true) {
        let mut along = axes[0];
        for _ in 0..3 {
            let cap = CAP_ANGLE.det_cos();
            match least(&|n: Vec3| n.dot(along).abs() < cap) {
                Some((_, axes)) => along = axes[0],
                None => break,
            }
        }
        add(along);
        for axis in axes {
            add(axis);
        }
    }
    for d in also {
        add(*d);
    }
    found
}

/// Normals within this of a direction (radians) are its ends, not its walls.
const CAP_ANGLE: f64 = 30.0 * std::f64::consts::PI / 180.0;
/// Two directions within about 3° (either way round) are one.
const SAME_DIRECTION: f64 = 0.9986;
/// Triangles [`directions`] reads, at most.
const DIRECTION_SAMPLE: usize = 100_000;

/// The stack along whichever of `directions` reads the part in fewest slabs for the length it
/// holds (a prism is one slab along its walls, many across them), through `origin`; the errors
/// of each direction tried when none reads. Slabs of more slices count for more than slabs of
/// one: a direction whose slices are mostly transitions is a poor stack.
/// `direction` levelled to the scan's flats square to it: the area-weighted mean of the normals
/// of the triangles facing within [`LEVEL_FACING`] of it (either way, each turned to face the
/// way it does), where they hold [`LEVEL_LEAST`] of the scan's area or more. `None` when there
/// are too few, or the mean lies farther than [`LEVEL_MOST`] from `direction`. A direction found
/// among the scan's own (`directions`) is the average of a cone of normals; a cast bracket's lay
/// 0.13° off its plate, 0.2 mm over its 90 mm (2026-12-10), so every cap came out tilted.
pub fn levelled(scan: &Scan, direction: Vec3) -> Option<Vec3> {
    let d = direction.normalized()?;
    let (mut sum, mut flat, mut all) = (Vec3::ZERO, 0.0, 0.0);
    for t in 0..scan.triangle_count() {
        let Some([a, b, c]) = scan.corners(t) else { continue };
        let cross = (b - a).cross(c - a);
        let twice = cross.len();
        if !(twice > 0.0 && twice.is_finite()) {
            continue;
        }
        all += 0.5 * twice;
        let facing = cross.dot(d) / twice;
        if facing.abs() >= LEVEL_FACING {
            sum += cross * (0.5 * facing.signum());
            flat += 0.5 * twice;
        }
    }
    if !(all > 0.0 && flat >= LEVEL_LEAST * all) {
        return None;
    }
    sum.normalized().filter(|n| n.dot(d) >= LEVEL_MOST.det_cos())
}

/// [`levelled`] reads the flats facing within this of the direction (a cosine: about 2.5°).
const LEVEL_FACING: f64 = 0.999;
/// ... where they are this share of the scan's area or more ...
const LEVEL_LEAST: f64 = 0.05;
/// ... and levels the direction by no more than this (radians, 1°).
const LEVEL_MOST: f64 = std::f64::consts::PI / 180.0;

pub fn best(scan: &Scan, origin: Vec3, directions: &[Vec3], measures: &Measures) -> Result<Stack, String> {
    let mut chosen: Option<(f64, Stack)> = None;
    let mut why = Vec::new();
    for d in directions {
        match read(scan, origin, *d, measures) {
            Ok(stack) => {
                let held: f64 = stack.slabs.iter().map(|s| s.high - s.low).sum();
                let length = stack.slabs.iter().map(|s| s.high).fold(f64::NEG_INFINITY, f64::max)
                    - stack.slabs.iter().map(|s| s.low).fold(f64::INFINITY, f64::min);
                // Slabs for each step held, worse where the stack holds less of its length.
                let score = stack.slabs.len() as f64 * stack.step / held.max(stack.step) * (length / held.max(stack.step)).max(1.0);
                if chosen.as_ref().is_none_or(|(best, _)| score < *best) {
                    chosen = Some((score, stack));
                }
            }
            Err(e) => why.push(e),
        }
    }
    chosen.map(|(_, stack)| stack).ok_or_else(|| if why.is_empty() { "no direction to stack along".to_string() } else { why.join("; ") })
}

/// The stack's axis in words: through which point, along which direction.
pub fn describe(stack: &Stack) -> String {
    let (o, d) = (stack.origin, stack.direction);
    format!("through [{:.2}, {:.2}, {:.2}] along [{:.4}, {:.4}, {:.4}], a slice every {:.2} mm", o.x, o.y, o.z, d.x, d.y, d.z, stack.step)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed cone frustum about Z from `low` to `high`, its radius from `foot` to `top`, 64
    /// sides, a point of them along X and along Y.
    fn frustum(low: f64, high: f64, foot: f64, top: f64, positions: &mut Vec<Vec3>, triangles: &mut Vec<[u32; 3]>) {
        let (base, n) = (positions.len() as u32, 64u32);
        for (z, r) in [(low, foot), (high, top)] {
            for k in 0..n {
                let a = std::f64::consts::TAU * f64::from(k) / f64::from(n);
                positions.push(Vec3::new(r * a.det_cos(), r * a.det_sin(), z));
            }
        }
        positions.push(Vec3::new(0.0, 0.0, low));
        positions.push(Vec3::new(0.0, 0.0, high));
        for k in 0..n {
            let (a, b) = (base + k, base + (k + 1) % n);
            triangles.push([a, b, a + n]);
            triangles.push([b, b + n, a + n]);
            triangles.push([base + 2 * n, b, a]);
            triangles.push([base + 2 * n + 1, a + n, b + n]);
        }
    }

    /// A slab keeps what the scan has at its two ends: a cone from r 20 to r 30 over 20 mm reads
    /// as one leaning slab whose lowest slice's box is the cone's foot and whose highest its top,
    /// half a slice in from each end. One straight slab of its middle (r 25) would stand 5 mm
    /// past the scan at its foot; its steps run end to end, one for each slice.
    #[test]
    fn a_slab_keeps_the_scans_box_at_its_two_ends() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        frustum(0.0, 20.0, 20.0, 30.0, &mut positions, &mut triangles);
        let scan = Scan::new(&positions, &triangles);
        let stack = read(&scan, Vec3::ZERO, Vec3::Z, &Measures::one(0.1)).unwrap();
        assert_eq!(stack.slabs.len(), 1, "{:?}", stack.slabs);
        let slab = &stack.slabs[0];
        assert!(slab.leans(0.1));
        let (first, last) = (slab.slices[0], slab.slices[slab.slices.len() - 1]);
        assert!((first - 0.5 * stack.step).abs() < 1e-9 && (last - (20.0 - 0.5 * stack.step)).abs() < 1e-9, "{first} {last}");
        let (foot, top) = (20.0 + 0.5 * first, 20.0 + 0.5 * last);
        for (boxed, r) in [(slab.low_box, foot), (slab.high_box, top)] {
            for side in [-boxed.0.x, -boxed.0.y, boxed.1.x, boxed.1.y] {
                assert!((side - r).abs() < 1e-6, "{side} against {r}");
            }
        }
        let middle = (Vec2::new(-25.0, -25.0), Vec2::new(25.0, 25.0));
        assert!((slab.straight_past(middle) - (25.0 - foot)).abs() < 1e-6);
        assert_eq!(slab.straight_past(slab.low_box), 0.0);
        let steps = slab.steps();
        assert_eq!(steps.len(), slab.slices.len());
        assert!((steps[0].0 - slab.low).abs() < 1e-12 && (steps[steps.len() - 1].1 - slab.high).abs() < 1e-12);
        assert!(steps.windows(2).all(|w| (w[0].1 - w[1].0).abs() < 1e-12 && w[0].2 < w[1].2), "end to end, in order");
        assert_eq!(past(middle, (Vec2::new(-26.0, -30.0), Vec2::new(24.0, 30.0))), 1.0);
        // One loop against its own: a loop of r 22 at the foot stands 2 mm less half a slice's
        // lean past the cone's foot loop, and a small loop off to one side is held to it too.
        assert_eq!((slab.low_loops.len(), slab.high_loops.len()), (1, 1));
        assert!((slab.loop_past((Vec2::new(-22.0, -22.0), Vec2::new(22.0, 22.0)), false) - (22.0 - foot)).abs() < 1e-6);
        assert_eq!(slab.loop_past((Vec2::new(5.0, 5.0), Vec2::new(8.0, 8.0)), true), 0.0);
    }

    /// A closed mesh of a box from `low` to `high`.
    fn block(low: Vec3, high: Vec3, positions: &mut Vec<Vec3>, triangles: &mut Vec<[u32; 3]>) {
        let base = positions.len() as u32;
        for k in 0..8 {
            positions.push(Vec3::new(
                if k & 1 == 0 { low.x } else { high.x },
                if k & 2 == 0 { low.y } else { high.y },
                if k & 4 == 0 { low.z } else { high.z },
            ));
        }
        for t in [[0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]]
        {
            triangles.push([base + t[0], base + t[1], base + t[2]]);
        }
    }

    /// A plate 60 × 40 × 6 with a 20 × 20 × 14 boss on top reads as two slabs: the plate's 6 mm
    /// and the boss's 14, each with its own area. The scan is two closed boxes, the boss's
    /// bottom on the plate's top.
    #[test]
    fn a_plate_with_a_boss_is_two_slabs() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        block(Vec3::new(-30.0, -20.0, 0.0), Vec3::new(30.0, 20.0, 6.0), &mut positions, &mut triangles);
        block(Vec3::new(-10.0, -10.0, 6.0), Vec3::new(10.0, 10.0, 20.0), &mut positions, &mut triangles);
        let scan = Scan::new(&positions, &triangles);
        let stack = read(&scan, Vec3::ZERO, Vec3::Z, &Measures::one(0.1)).expect("a stack");
        let heights: Vec<(f64, f64)> = stack.slabs.iter().map(|s| (s.low, s.high)).collect();
        assert_eq!(stack.slabs.len(), 2, "{heights:?}");
        assert!((stack.slabs[0].high - 6.0).abs() <= stack.step && stack.slabs[0].low.abs() < 1e-9, "{heights:?}");
        assert!((stack.slabs[1].high - 20.0).abs() < 1e-9, "{heights:?}");
        assert!((stack.slabs[1].area - 400.0).abs() < 1.0, "{:?}", stack.slabs[1]);
    }

    /// A slab ends where the scan's does, however far apart the slices: a plate 6.3 mm thick under
    /// a boss, sliced every 2 mm, ends within the guard (0.1 mm) of 6.3 with the end found between
    /// the slices; taken as half a step past its last slice it ended at 6 or 8.
    #[test]
    fn a_slabs_end_is_found_between_the_slices() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        block(Vec3::new(-30.0, -20.0, 0.0), Vec3::new(30.0, 20.0, 6.3), &mut positions, &mut triangles);
        block(Vec3::new(-10.0, -10.0, 6.3), Vec3::new(10.0, 10.0, 20.0), &mut positions, &mut triangles);
        let scan = Scan::new(&positions, &triangles);
        let coarse = Measures { step: 1.0, ..Measures::one(0.1) };
        let stack = read(&scan, Vec3::ZERO, Vec3::Z, &coarse).expect("a stack");
        let heights: Vec<(f64, f64)> = stack.slabs.iter().map(|s| (s.low, s.high)).collect();
        assert!((stack.step - 2.0).abs() < 1e-9, "{}", stack.step);
        assert_eq!(stack.slabs.len(), 2, "{heights:?}");
        assert!((stack.slabs[0].high - 6.3).abs() <= 0.1, "{heights:?}");
        assert_eq!(stack.slabs[0].high, stack.slabs[1].low, "they share the end: {heights:?}");
        assert!(stack.slabs[0].low.abs() <= 0.1 && (stack.slabs[1].high - 20.0).abs() <= 0.1, "{heights:?}");
        // With the guard as wide as the slices are apart, the end is the middle between them.
        let loose = Measures { step: 1.0, guard: 1.0, ..Measures::one(0.1) };
        let stack = read(&scan, Vec3::ZERO, Vec3::Z, &loose).expect("a stack");
        assert!((stack.slabs[0].high - 6.0).abs() < 1e-9, "{:?}", stack.slabs[0].high);
    }

    /// A closed mesh of the closed profile `profile` ((radius, height) corners, no radius 0)
    /// turned about Z in `segments` steps.
    fn turned(profile: &[(f64, f64)], segments: u32, positions: &mut Vec<Vec3>, triangles: &mut Vec<[u32; 3]>) {
        let base = positions.len() as u32;
        let n = profile.len() as u32;
        for k in 0..segments {
            let a = std::f64::consts::TAU * f64::from(k) / f64::from(segments);
            for &(r, z) in profile {
                positions.push(Vec3::new(r * a.det_cos(), r * a.det_sin(), z));
            }
        }
        let at = |k: u32, i: u32| base + (k % segments) * n + (i % n);
        for k in 0..segments {
            for i in 0..n {
                let (a, b, c, d) = (at(k, i), at(k, i + 1), at(k + 1, i + 1), at(k + 1, i));
                triangles.push([a, b, c]);
                triangles.push([a, c, d]);
            }
        }
    }

    /// A tube whose outside narrows 14° (radius 30 to 25) and whose bore widens 5.7° (20 to 22)
    /// over 20 mm is one slab, each loop leaning by its own draft: read against a share of the
    /// part's size, it was seven straight steps.
    #[test]
    fn a_tube_drafted_both_ways_is_one_slab_whose_loops_lean_by_their_own_drafts() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        turned(&[(20.0, 0.0), (30.0, 0.0), (25.0, 20.0), (22.0, 20.0)], 256, &mut positions, &mut triangles);
        let scan = Scan::new(&positions, &triangles);
        let stack = read(&scan, Vec3::ZERO, Vec3::Z, &Measures::one(0.1)).expect("a stack");
        let heights: Vec<(f64, f64)> = stack.slabs.iter().map(|s| (s.low, s.high)).collect();
        assert_eq!(stack.slabs.len(), 1, "{heights:?}");
        let slab = &stack.slabs[0];
        let mut slopes: Vec<(f64, f64)> = slab.leans.iter().map(|l| (l.area, l.slope)).collect();
        slopes.sort_by(|a, b| b.0.total_cmp(&a.0));
        assert_eq!(slopes.len(), 2, "{slopes:?}");
        assert!((slopes[0].1 + 0.25).abs() < 0.005 && (slopes[1].1 - 0.1).abs() < 0.005, "outside -0.25, bore 0.1: {slopes:?}");
        assert!(slab.leans(0.1) && (slab.first - slab.low - 0.5 * stack.step).abs() < 1e-9);
    }

    /// An L-shaped bracket with no round shape (so no axis), turned 25° off every axis: the
    /// direction its walls stand along is found among the candidates and reads it as one slab,
    /// where across it the L is two.
    #[test]
    fn a_part_with_no_axis_is_stacked_along_its_walls() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        block(Vec3::new(0.0, 0.0, 0.0), Vec3::new(60.0, 10.0, 30.0), &mut positions, &mut triangles);
        block(Vec3::new(0.0, 10.0, 0.0), Vec3::new(10.0, 40.0, 30.0), &mut positions, &mut triangles);
        let tilt = Vec3::new(1.0, -2.0, 0.7).normalized().unwrap();
        let positions = crate::test_meshes::turned(&positions, tilt, 25f64.to_radians(), Vec3::new(5.0, 3.0, -8.0));
        let walls = crate::test_meshes::turned(&[Vec3::Z], tilt, 25f64.to_radians(), Vec3::ZERO)[0];
        let scan = Scan::new(&positions, &triangles);
        let found = directions(&scan, &[]);
        assert!(found.iter().any(|d| d.dot(walls).abs() > 0.999), "{found:?}");
        let stack = best(&scan, positions[0], &found, &Measures::one(0.1)).expect("a stack");
        assert!(stack.direction.dot(walls).abs() > 0.999 && stack.slabs.len() == 1, "{:?} {:?}", stack.direction, stack.slabs);
    }

    /// No length along the direction, no direction: an error, never a panic.
    #[test]
    fn a_flat_or_directionless_scan_is_no_stack() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        block(Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 10.0, 0.1), &mut positions, &mut triangles);
        let scan = Scan::new(&positions, &triangles);
        assert!(read(&scan, Vec3::ZERO, Vec3::Z, &Measures::one(0.1)).is_err());
        assert!(read(&scan, Vec3::ZERO, Vec3::ZERO, &Measures::one(0.1)).is_err());
        assert!(read(&scan, Vec3::ZERO, Vec3::Z, &Measures::one(f64::NAN)).is_err());
    }

    /// A plate's top and bottom tilted 0.2° from the direction asked: the direction levelled to
    /// them is the plate's normal to a millionth; one 3° off is left alone.
    #[test]
    fn a_direction_is_levelled_to_the_flats_square_to_it() {
        let tilt = 0.2f64.to_radians();
        let normal = Vec3::new(tilt.det_sin(), 0.0, tilt.det_cos());
        let (u, v) = (Vec3::new(tilt.det_cos(), 0.0, -tilt.det_sin()), Vec3::new(0.0, 1.0, 0.0));
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        for h in [0.0, 8.0] {
            let base = positions.len() as u32;
            for j in 0..=10 {
                for i in 0..=10 {
                    positions.push(u * (9.0 * f64::from(i)) + v * (6.0 * f64::from(j)) + normal * h);
                }
            }
            for j in 0..10u32 {
                for i in 0..10u32 {
                    let a = base + j * 11 + i;
                    if h > 0.0 {
                        triangles.push([a, a + 1, a + 12]);
                        triangles.push([a, a + 12, a + 11]);
                    } else {
                        triangles.push([a, a + 12, a + 1]);
                        triangles.push([a, a + 11, a + 12]);
                    }
                }
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let got = levelled(&scan, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        assert!((got - normal).len() < 1e-6, "{got:?}");
        let far = 3f64.to_radians();
        assert!(levelled(&scan, Vec3::new(far.det_sin(), 0.0, far.det_cos())).is_none());
    }
}
