//! A part read as a stack of slabs along one direction, from the scan's own sections: sliced
//! square to the direction from end to end, the slices whose outlines are alike grouped into a
//! slab, each slab to be built as its middle slice's outline extruded over its height. The way a
//! part is read when the shapes Find All fits make no prism and no turned profile Revolve It can
//! build: a cast flange whose walls are not planes, a wheel's hub, a part with a bore through a
//! square plate (2026-11-29: sections read each of these exactly, holes and all, where the shapes
//! read nothing).

use solidcore_record::{Plane, Vec2, Vec3};
use solidcraft_geom::prelude::*;

use crate::Scan;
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
/// How much a slice's area may differ from the first of its slab and still be that slab.
const AREA_CHANGE: f64 = 0.04;
/// A slab of fewer slices is a transition (a round, a chamfer between two steps): joined to the
/// neighbour whose area is nearer.
const LEAST_SLAB: usize = 2;

#[derive(Clone, Debug)]
struct Slice {
    at: f64,
    area: f64,
    loops: usize,
    low: Vec2,
    high: Vec2,
}

/// The material's area of the closed loops a plane cuts (each loop inside an even number of the
/// others adds, inside an odd number takes away), how many loops, and their box; `None` where
/// the plane cuts no closed loop longer than `least`.
fn slice(rings: &[Vec<Vec2>]) -> Option<(f64, usize, Vec2, Vec2)> {
    if rings.is_empty() {
        return None;
    }
    let mut total = 0.0;
    let (mut low, mut high) = (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY));
    for (k, ring) in rings.iter().enumerate() {
        let inside = rings.iter().enumerate().filter(|&(j, other)| j != k && ring.first().is_some_and(|p| contains(other, *p))).count();
        let a = 0.5 * area(ring).abs(); // area() is twice the area
        total += if inside % 2 == 0 { a } else { -a };
        for p in ring {
            low = Vec2::new(low.x.min(p.x), low.y.min(p.y));
            high = Vec2::new(high.x.max(p.x), high.y.max(p.y));
        }
    }
    (total > 0.0).then_some((total, rings.len(), low, high))
}

/// Whether slice `b` belongs to the slab slice `a` began: as many loops, the area within
/// [`AREA_CHANGE`] (or a skin `tolerance` thick round the box), the box within `tolerance` and a
/// hundredth of its size.
fn alike(a: &Slice, b: &Slice, tolerance: f64) -> bool {
    let size = (a.high - a.low).len().max((b.high - b.low).len()).max(tolerance);
    let skin = tolerance * 2.0 * ((a.high.x - a.low.x) + (a.high.y - a.low.y));
    let reach = 2.0 * tolerance + 0.01 * size;
    a.loops == b.loops
        && (a.area - b.area).abs() <= (AREA_CHANGE * a.area.max(b.area)).max(skin)
        && a.low.dist(b.low) <= reach
        && a.high.dist(b.high) <= reach
}

/// The scan read as slabs along `direction` (any length; through `origin`), sliced every two
/// `tolerance`s or [`MOST_SLICES`] from end to end. An error says why there is no stack: the scan
/// too short along the direction, or no slice of it closed.
pub fn read(scan: &Scan, origin: Vec3, direction: Vec3, tolerance: f64) -> Result<Stack, String> {
    let d = direction.normalized().ok_or_else(|| "the direction has no length".to_string())?;
    if !(tolerance > 0.0) {
        return Err("the tolerance must be above 0".into());
    }
    let x = d.any_perp().normalized().ok_or_else(|| "the direction has no square".to_string())?;
    let y = d.cross(x);
    let (lo, hi) = scan.positions.iter().map(|p| (*p - origin).dot(d)).filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(v), h.max(v)));
    let length = hi - lo;
    if !(length > 4.0 * tolerance) {
        return Err(format!("the scan is only {length:.3} mm long along the direction"));
    }
    let count = ((length / (2.0 * tolerance)) as usize).clamp(LEAST_SLICES, MOST_SLICES);
    let step = length / count as f64;
    let weld = crate::welded(scan.positions);
    let least = 10.0 * tolerance;
    let slices: Vec<Option<Slice>> = (0..count)
        .map(|k| {
            let at = lo + (k as f64 + 0.5) * step;
            let plane = Plane { origin: origin + d * at, x, y };
            let rings: Vec<Vec<Vec2>> = section_welded(scan, &weld, &plane)
                .into_iter()
                .filter(|r| r.closed && r.points.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() > least)
                .map(|r| r.points)
                .collect();
            slice(&rings).map(|(area, loops, low, high)| Slice { at, area, loops, low, high })
        })
        .collect();
    // Runs of alike slices; a gap (no closed slice) ends a slab.
    let mut groups: Vec<Vec<Slice>> = Vec::new();
    for s in slices {
        match s {
            None => groups.push(Vec::new()),
            Some(s) => match groups.last_mut() {
                Some(g) if g.first().is_some_and(|first| alike(first, &s, tolerance)) => g.push(s),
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
    let slabs: Vec<Slab> = groups
        .iter()
        .filter_map(|g| {
            let (first, last) = (g.first()?, g.last()?);
            let mid = &g[g.len() / 2];
            Some(Slab { low: (first.at - 0.5 * step).max(lo), high: (last.at + 0.5 * step).min(hi), middle: mid.at, area: mid.area, loops: mid.loops })
        })
        .collect();
    if slabs.is_empty() {
        return Err("no slice square to the direction is a closed outline".into());
    }
    Ok(Stack { origin, direction: d, x, y, slabs, step })
}

/// The stack's axis in words: through which point, along which direction.
pub fn describe(stack: &Stack) -> String {
    let (o, d) = (stack.origin, stack.direction);
    format!("through [{:.2}, {:.2}, {:.2}] along [{:.4}, {:.4}, {:.4}], a slice every {:.2} mm", o.x, o.y, o.z, d.x, d.y, d.z, stack.step)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for t in [[0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]] {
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
        let stack = read(&scan, Vec3::ZERO, Vec3::Z, 0.1).expect("a stack");
        let heights: Vec<(f64, f64)> = stack.slabs.iter().map(|s| (s.low, s.high)).collect();
        assert_eq!(stack.slabs.len(), 2, "{heights:?}");
        assert!((stack.slabs[0].high - 6.0).abs() <= stack.step && stack.slabs[0].low.abs() < 1e-9, "{heights:?}");
        assert!((stack.slabs[1].high - 20.0).abs() < 1e-9, "{heights:?}");
        assert!((stack.slabs[1].area - 400.0).abs() < 1.0, "{:?}", stack.slabs[1]);
    }

    /// No length along the direction, no direction: an error, never a panic.
    #[test]
    fn a_flat_or_directionless_scan_is_no_stack() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        block(Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 10.0, 0.1), &mut positions, &mut triangles);
        let scan = Scan::new(&positions, &triangles);
        assert!(read(&scan, Vec3::ZERO, Vec3::Z, 0.1).is_err());
        assert!(read(&scan, Vec3::ZERO, Vec3::ZERO, 0.1).is_err());
        assert!(read(&scan, Vec3::ZERO, Vec3::Z, f64::NAN).is_err());
    }
}
