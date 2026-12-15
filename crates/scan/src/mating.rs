//! The faces a part mates with another by, read off a scan: a flat face Find All read as a plane,
//! and the round holes in it, each sized off its own wall, holes drilled alike snapped to one
//! size, and the pattern they make where their middles fit one. What a person checks a part's
//! fitment against (a water pump's gasket face and its bolt holes, 2026-12-12): measured, not
//! modelled; a model of features builds them as features.
//!
//! A hole in a face is an opening in the face's own region of the scan: a ring of open edges
//! inside it ([`crate::holes::survey`] on that region alone). So a hole is found whether it runs
//! through the part or stops in it, and whatever lies behind it. Each is then read off cuts
//! square to its own wall below the mouth ([`crate::fit::hole_by_sections`]), which sizes it and
//! gives its axis; its middle is where that axis crosses the face's plane.

use cad_geom::det::DetMath as _;

use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;

use crate::Scan;
use crate::bolt_pattern::{Hole, Pattern, Size};
use crate::fit::Shape;
use crate::segment::Outcome;

/// A face a part mates by.
#[derive(Clone, Debug, PartialEq)]
pub struct MatingFace {
    /// Find All's number for the face.
    pub segment: usize,
    /// The face's plane: a point on it and its normal (unit, facing out of the part as the scan
    /// faces there).
    pub point: Vec3,
    pub normal: Vec3,
    /// The scan's area on it (mm²) and how far its corners lie from the plane (root mean square,
    /// mm).
    pub area: f64,
    pub rms: f64,
    /// The round holes in it, largest first, each where its axis crosses the plane.
    pub holes: Vec<Hole>,
    /// The holes in sizes, smallest first (indices into `holes`).
    pub sizes: Vec<Size>,
    /// The most holes of one size on one circle, where three or more are.
    pub pattern: Option<Pattern>,
}

/// A face is read for holes when it holds at least this share of the scan's area in shapes ...
const LEAST_SHARE: f64 = 0.01;
/// ... and only the largest this many such planes.
const MOST_FACES: usize = 6;
/// A ring of open edges in a face is a hole's mouth when it is this round at least: the share
/// of the mean that its points' distances from its middle stray by, at most (root mean square). A
/// ring a gap in the region leaves (noise, a scratch) is long and thin.
const ROUND_RING: f64 = 0.25;
/// A hole's axis leans from the face's normal by at most this (radians, 15°), as a bolt pattern's
/// may lean from the way it was looked along.
const LEAN: f64 = 0.262;
/// A hole read off its wall is the one the ring is when its radius is within this share of the
/// ring's, the larger of the two (the face's region stops short of a hole's edge, a chamfer, a
/// round, so the ring runs a little wide of it).
const AS_RING: f64 = 0.5;

/// The faces of `scan` it mates by, as Find All's `outcome` reads them, with their holes read
/// within `tolerance`: its largest planes ([`MOST_FACES`] of those holding [`LEAST_SHARE`] of the
/// scan at least) that have a round hole in them, largest first.
pub fn read(scan: &Scan, outcome: &Outcome, tolerance: f64) -> Vec<MatingFace> {
    let total: f64 = outcome.segments.iter().map(|g| g.area).sum();
    let planes: Vec<(usize, Vec3, Vec3)> = outcome
        .segments
        .iter()
        .enumerate()
        .filter(|(_, g)| g.area >= LEAST_SHARE * total)
        .filter_map(|(k, g)| match g.shape {
            Some(Shape::Plane { point, normal }) => Some((k, point, normal)),
            _ => None,
        })
        .take(MOST_FACES)
        .collect();
    if planes.is_empty() {
        return Vec::new();
    }
    let weld = crate::welded(scan.positions);
    let mut out = Vec::new();
    for (k, point, normal) in planes {
        let Some(normal) = normal.normalized() else { continue };
        let segment = &outcome.segments[k];
        let holes = holes_in(scan, &weld, &segment.triangles, point, normal, tolerance);
        if holes.is_empty() {
            continue;
        }
        let sizes = crate::bolt_pattern::sizes(&holes, tolerance);
        let pattern = crate::bolt_pattern::pattern_of(holes.clone(), normal, tolerance);
        out.push(MatingFace { segment: k, point, normal, area: segment.area, rms: segment.rms, holes, sizes, pattern });
    }
    out
}

/// A face's holes seen through the part look only this far either side of the face (mm): the
/// rest of the part, behind, hides some of them (a water pump's flange, two of its nine bolt holes
/// seen only so, 2026-12-12).
const NEAR_FACE: f64 = 12.0;

/// The round holes in the face whose region of `scan` is the triangles `region`, on the plane
/// through `point` square to the unit `normal`, read within `tolerance`, largest first: those seen
/// through the whole part along the normal, those seen through the part within [`NEAR_FACE`] of
/// the face, and the openings in the face's own region ([`face_holes`]), each hole once, read the
/// first of those ways that reads it (looked through, a hole is read off its wall deeper down,
/// below a chamfer or a spot face at its mouth). A hole seen through the part is the face's when
/// the scan lies on the face round its mouth ([`in_face`]).
pub fn holes_in(scan: &Scan, weld: &[u32], region: &[usize], point: Vec3, normal: Vec3, tolerance: f64) -> Vec<Hole> {
    let axis = crate::reconstruct::Axis { point, direction: normal };
    let near: Vec<[u32; 3]> = in_runs(scan.triangle_count(), |range| {
        range
            .filter(|&t| scan.corners(t).is_some_and(|c| c.iter().all(|p| (*p - point).dot(normal).abs() <= NEAR_FACE)))
            .filter_map(|t| scan.triangles.get(t).copied())
            .collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect();
    // A hole seen through the part, put on the face: its middle where its axis crosses the plane,
    // its axis into the part.
    let on_plane = |h: &Hole| {
        let crossing = h.middle + h.axis * ((point - h.middle).dot(normal) / h.axis.dot(normal));
        let into = if h.axis.dot(normal) > 0.0 { -h.axis } else { h.axis };
        crossing.is_finite().then_some(Hole { middle: crossing, axis: into, ..*h })
    };
    let seen: Vec<Hole> = crate::bolt_pattern::holes_through_here(scan, &axis, tolerance)
        .iter()
        .chain(&crate::bolt_pattern::holes_through_here(&Scan::new(scan.positions, &near), &axis, tolerance))
        .filter_map(on_plane)
        .collect();
    let on_face = in_face(scan, &seen, point, normal, tolerance);
    let mut holes: Vec<Hole> = Vec::new();
    let mut add = |found: Vec<Hole>| {
        for h in found {
            if holes.iter().all(|o| o.middle.dist(h.middle) > o.radius.max(h.radius)) {
                holes.push(h);
            }
        }
    };
    add(seen.into_iter().zip(on_face).filter(|(_, on)| *on).map(|(h, _)| h).collect());
    add(face_holes(scan, weld, region, point, normal, tolerance));
    holes.sort_by(|a, b| b.radius.total_cmp(&a.radius));
    holes
}

/// The scan lies on a face round a hole's mouth when some of it within this many radii of the
/// hole's middle lies in the face's plane: within [`ON_PLANE`] tolerances of it, facing along its
/// normal within 15°. Find All's region of a narrow face stops short of some of its holes (a water
/// pump's flange, two of its bolt holes, 2026-12-12).
const ROUND_MOUTH: f64 = 2.0;
const ON_PLANE: f64 = 3.0;

/// For each of `holes` (their middles on the plane through `point` square to the unit `normal`),
/// whether the scan lies on that plane round its mouth ([`ROUND_MOUTH`], [`ON_PLANE`]), within
/// `tolerance`. One pass over the scan for them all.
fn in_face(scan: &Scan, holes: &[Hole], point: Vec3, normal: Vec3, tolerance: f64) -> Vec<bool> {
    if holes.is_empty() {
        return Vec::new();
    }
    let flat = 0.262f64.det_cos();
    let runs = in_runs(scan.triangle_count(), |range| {
        let mut on = vec![false; holes.len()];
        for t in range {
            let Some([a, b, c]) = scan.corners(t) else { continue };
            let m = (a + b + c) / 3.0;
            if (m - point).dot(normal).abs() > ON_PLANE * tolerance {
                continue;
            }
            let Some(n) = (b - a).cross(c - a).normalized() else { continue };
            if n.dot(normal).abs() < flat {
                continue;
            }
            for (k, h) in holes.iter().enumerate() {
                if !on[k] && m.dist(h.middle) <= ROUND_MOUTH * h.radius {
                    on[k] = true;
                }
            }
        }
        on
    });
    (0..holes.len()).map(|k| runs.iter().any(|on| on[k])).collect()
}

/// `f` of the triangles `0..count` in runs side by side, the runs' results in their order: the
/// scan read once on every thread, not on one (a water pump's mating faces read its 8 million
/// triangles a dozen times, 16 s, 2026-12-13).
fn in_runs<R: Send>(count: usize, f: impl Fn(std::ops::Range<usize>) -> R + Sync + Send) -> Vec<R> {
    let runs = crate::par::threads().max(1) * 4;
    let size = count.div_ceil(runs).max(1);
    crate::par::map(count.div_ceil(size), |r| f(r * size..((r + 1) * size).min(count)))
}

/// The round holes in the face whose region of `scan` is the triangles `region`, on the plane
/// through `point` square to the unit `normal`, each read within `tolerance` (the scan's points
/// welded as `weld`), largest first. A hole is in one face only: the first ring that reads it.
pub fn face_holes(scan: &Scan, weld: &[u32], region: &[usize], point: Vec3, normal: Vec3, tolerance: f64) -> Vec<Hole> {
    let triangles: Vec<[u32; 3]> = region.iter().filter_map(|&t| scan.triangles.get(t).copied()).collect();
    let face = Scan::new(scan.positions, &triangles);
    let survey = crate::holes::survey(&face);
    let (x, y) = crate::in_plane(normal);
    // Each ring that is round enough: its middle on the plane and its radius.
    let mouths: Vec<(Vec3, f64)> = survey
        .rings
        .iter()
        .filter(|r| !r.rim && r.points.len() >= 6)
        .filter_map(|ring| {
            let flat: Vec<[f64; 2]> =
                ring.points.iter().filter_map(|&i| scan.positions.get(i as usize)).map(|p| [(*p - point).dot(x), (*p - point).dot(y)]).collect();
            let n = flat.len() as f64;
            let middle = flat.iter().fold([0.0, 0.0], |m, q| [m[0] + q[0] / n, m[1] + q[1] / n]);
            let far: Vec<f64> = flat.iter().map(|q| (q[0] - middle[0]).det_hypot(q[1] - middle[1])).collect();
            let radius = far.iter().sum::<f64>() / n;
            let stray = (far.iter().map(|d| (d - radius) * (d - radius)).sum::<f64>() / n).sqrt();
            (radius >= 2.0 * tolerance && stray <= ROUND_RING * radius).then(|| (point + x * middle[0] + y * middle[1], radius))
        })
        .collect();
    let fits = crate::par::map(mouths.len(), |k| {
        let (middle, radius) = mouths[k];
        let at = wall_below(scan, middle, radius, normal)?;
        let fitted = crate::fit::hole_by_sections_welded(scan, weld, at, tolerance).ok()?;
        let Shape::Cylinder { point: on, axis, radius: r } = fitted.shape else { return None };
        let axis = axis.normalized()?;
        let axis = if axis.dot(normal) > 0.0 { -axis } else { axis };
        let across = axis.dot(normal);
        if -across < LEAN.det_cos() || (r - radius).abs() > AS_RING * r.max(radius) {
            return None;
        }
        // Where the axis crosses the face's plane: the hole's middle on the face.
        let crossing = on + axis * ((point - on).dot(normal) / across);
        let v = crossing - middle;
        ((v - normal * v.dot(normal)).len() <= r.max(radius)).then_some(Hole { middle: crossing, axis, radius: r, rms: fitted.rms })
    });
    let mut holes: Vec<Hole> = Vec::new();
    for h in fits.into_iter().flatten() {
        // Two rings round one hole (the region broken at its mouth) read it once.
        if holes.iter().all(|o| o.middle.dist(h.middle) > o.radius.max(h.radius)) {
            holes.push(h);
        }
    }
    holes.sort_by(|a, b| b.radius.total_cmp(&a.radius));
    holes
}

/// A point on the wall of the hole whose mouth is the circle about `middle` of `radius` in a face
/// facing `normal`: the middle of the triangle standing across the face (its normal within 60° of
/// square to the face's), below the face, nearest the radius from the hole's line, within half the
/// radius of it and within three radii of the mouth.
fn wall_below(scan: &Scan, middle: Vec3, radius: f64, normal: Vec3) -> Option<Vec3> {
    let reach = 3.0 * radius;
    // Each run's nearest (the first of as near), then the first nearest of the runs in order: the
    // triangle one pass in order would take.
    in_runs(scan.triangle_count(), |range| {
        range
            .filter_map(|t| {
                let [a, b, c] = scan.corners(t)?;
                let m = (a + b + c) / 3.0;
                let v = m - middle;
                let below = -v.dot(normal);
                if !(below > 0.0 && v.len() <= reach) {
                    return None;
                }
                let n = (b - a).cross(c - a).normalized()?;
                let off = ((v - normal * v.dot(normal)).len() - radius).abs();
                (n.dot(normal).abs() <= 0.5 && off <= 0.5 * radius).then_some((m, off))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    })
    .into_iter()
    .flatten()
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|(m, _)| m)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plate 40 × 40 × 8 with a round hole Ø 6 through its middle, as a CAD exporter writes it
    /// (64 sides): its top face (z = 8) the face read. The hole is found in it, Ø 6 to within a
    /// hundredth (a 64-gon's circle lies 0.1 % inside the circle through its corners), its middle
    /// on the top face at the plate's middle, its axis down into the part.
    #[test]
    fn a_plates_hole_is_found_in_its_top_face_and_sized_off_its_wall() {
        let (positions, triangles) = crate::test_meshes::holed_plate(40.0, 8.0, 3.0, 64);
        let scan = Scan::new(&positions, &triangles);
        let on = |z: f64| -> Vec<usize> {
            (0..triangles.len()).filter(|&t| scan.corners(t).is_some_and(|c| c.iter().all(|p| (p.z - z).abs() < 1e-9))).collect()
        };
        let weld = crate::welded(&positions);
        let holes = face_holes(&scan, &weld, &on(8.0), Vec3::new(0.0, 0.0, 8.0), Vec3::Z, 0.05);
        assert_eq!(holes.len(), 1, "{holes:?}");
        let hole = holes[0];
        assert!((hole.radius - 3.0).abs() < 0.01, "{hole:?}");
        assert!(hole.middle.dist(Vec3::new(0.0, 0.0, 8.0)) < 0.01, "{hole:?}");
        assert!(hole.axis.dot(-Vec3::Z) > 0.999, "{hole:?}");
        // The side faces have no ring in them: no hole.
        let side: Vec<usize> =
            (0..triangles.len()).filter(|&t| scan.corners(t).is_some_and(|c| c.iter().all(|p| (p.x - 20.0).abs() < 1e-9))).collect();
        assert!(face_holes(&scan, &weld, &side, Vec3::new(20.0, 0.0, 4.0), Vec3::X, 0.05).is_empty());
    }
}
