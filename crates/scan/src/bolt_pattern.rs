//! A bolt pattern read off a scan: the holes of one size on a circle, that circle's diameter and
//! middle, and the bore at its middle. What a person measures a wheel, a flange or a pump's
//! mounting face for (a spacer, an adaptor plate), and what no single tool gave them: on a car
//! wheel's scan Find All read none of the six stud holes, a fit from a click lay sideways, and
//! the pattern was found by hand with sections (2026-11-29).
//!
//! The holes are found as [`crate::reconstruct::with_holes_seen`] finds them: the scan looked
//! through along the face's normal ([`crate::wheel::rounds_seen`]: a round opening is a hole
//! through the part), each then read off cuts square to its own wall
//! ([`crate::fit::hole_by_sections`]), which sizes it and gives its axis. A hole not through the
//! part, or hidden behind another part of it seen that way, is not found.
//!
//! The pattern is the most holes of one size whose middles lie on one circle.

use cad_geom::det::DetMath as _;
use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;

use crate::Scan;
use crate::fit::Shape;
use crate::reconstruct::Axis;

/// A round hole through the part: where its axis crosses the plane the pattern is measured on,
/// its axis (unit, facing as the direction looked along), its radius, and how far the scan's cut
/// lies from that circle (root mean square, mm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hole {
    pub middle: Vec3,
    pub axis: Vec3,
    pub radius: f64,
    pub rms: f64,
}

/// A bolt pattern.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    /// The direction the holes were looked for along (unit).
    pub direction: Vec3,
    /// The pattern's holes, in order round the circle.
    pub holes: Vec<Hole>,
    /// The circle through their middles: its middle and its diameter (the pitch circle diameter).
    pub middle: Vec3,
    pub diameter: f64,
    /// The farthest a hole's middle lies from the circle, in mm (0 for three holes: a circle
    /// passes through any three).
    pub off_circle: f64,
    /// The farthest the angle between neighbours is from even spacing, in degrees.
    pub off_even: f64,
    /// The largest round hole about the circle's middle, inside the circle: the bore. And how far
    /// its middle is from the circle's, in mm.
    pub bore: Option<(Hole, f64)>,
    /// The other round holes found, largest first.
    pub others: Vec<Hole>,
}

/// A hole's axis leans from the direction looked along by at most this (radians, 15°): the
/// opening was seen along that direction, so its hole runs about that way.
const LEAN: f64 = 0.262;
/// A hole read off its wall is the one seen when its radius is within this share of the larger of
/// the two (the opening is sized by a grid's cells, and a countersunk mouth shows wider) ...
const AS_SEEN: f64 = 0.35;
/// ... and holes are of one size when their radii are within this share of each other, and at
/// least a tolerance.
const ONE_SIZE: f64 = 0.04;
/// The holes of a pattern lie within this share of the circle's diameter of it, and at least four
/// tolerances.
const ON_CIRCLE: f64 = 0.01;
/// The bore's middle is within this share of the circle's radius of the circle's middle.
const BORE_ABOUT: f64 = 0.15;

/// `v` as a direction: unit length, `None` when it is zero or not finite.
pub fn direction(v: Vec3) -> Option<Vec3> {
    v.is_finite().then(|| v.normalized()).flatten()
}

/// The bolt pattern of `scan` seen along `axis` (any point of the part and the normal of the face
/// the holes are in), each hole read within `tolerance`. `None` where fewer than three holes of
/// one size lie on a circle.
pub fn read(scan: &Scan, axis: &Axis, tolerance: f64) -> Option<Pattern> {
    let direction = axis.direction.normalized()?;
    pattern_of(holes_through(scan, axis, tolerance), direction, tolerance)
}

/// Every round hole through `scan` seen along `axis` (any point of the part and the normal of the
/// face the holes are in), each read within `tolerance` off cuts square to its own wall, its
/// middle where its own axis crosses the plane square to the direction at the mean height of the
/// walls read. A hole not through the part, or hidden behind another part of it seen that way, is
/// not found.
pub fn holes_through(scan: &Scan, axis: &Axis, tolerance: f64) -> Vec<Hole> {
    let Some(direction) = axis.direction.normalized() else { return Vec::new() };
    holes_seen_through(scan, &crate::wheel::rounds_seen(scan, &Axis { point: axis.point, direction }), direction, tolerance)
}

/// [`holes_through`] with each opening judged where it is ([`crate::wheel::rounds_seen_here`]),
/// not by where the look's grid falls.
pub fn holes_through_here(scan: &Scan, axis: &Axis, tolerance: f64) -> Vec<Hole> {
    let Some(direction) = axis.direction.normalized() else { return Vec::new() };
    let (sure, maybe) = crate::wheel::rounds_and_maybes_seen_here(scan, &Axis { point: axis.point, direction });
    let mut holes = holes_seen_through(scan, &sure, direction, tolerance);
    // A way through not round where it is seen is a hole only where its wall reads as one, about
    // that size and along the axis within [`LEAN`], as a round one's must, and as close to its
    // circle as the tolerance.
    for h in holes_seen_through(scan, &maybe, direction, tolerance) {
        if h.rms <= tolerance && holes.iter().all(|o| o.middle.dist(h.middle) > o.radius.max(h.radius)) {
            holes.push(h);
        }
    }
    holes
}

/// The holes `seen` along the unit `direction`, each read off its wall within `tolerance`.
fn holes_seen_through(scan: &Scan, seen: &[crate::wheel::SeenHole], direction: Vec3, tolerance: f64) -> Vec<Hole> {
    if seen.is_empty() {
        return Vec::new();
    }
    let weld = crate::welded(scan.positions);
    // Each opening's wall point and its fit, the openings at once.
    let fits = crate::par::map(seen.len(), |k| {
        let at = crate::wheel::wall_point(scan, &seen[k], direction)?;
        let fitted = crate::fit::hole_by_sections_welded(scan, &weld, at, tolerance).ok()?;
        Some((at, fitted))
    });
    let read: Vec<(Vec3, Vec3, Vec3, f64, f64)> = seen
        .iter()
        .zip(fits)
        .filter_map(|(hole, fit)| {
            let (at, fitted) = fit?;
            let Shape::Cylinder { point, axis: d, radius } = fitted.shape else { return None };
            let d = d.normalized()?;
            let d = if d.dot(direction) < 0.0 { -d } else { d };
            let v = point - hole.middle;
            let off = (v - direction * v.dot(direction)).len();
            (d.dot(direction) >= LEAN.det_cos()
                && (radius - hole.radius).abs() <= AS_SEEN * radius.max(hole.radius)
                && off <= radius.max(hole.radius))
            .then_some((at, point, d, radius, fitted.rms))
        })
        .collect();
    // The plane the pattern is measured on: square to the direction, at the mean height of the
    // walls read. Each hole's middle is where its own axis crosses it, so a hole leaning a degree
    // is not moved by how far along its axis its fit's point happens to lie.
    let height = read.iter().map(|(at, ..)| at.dot(direction)).sum::<f64>() / read.len().max(1) as f64;
    read.into_iter()
        .map(|(_, point, d, radius, rms)| Hole { middle: point + d * ((height - point.dot(direction)) / d.dot(direction)), axis: d, radius, rms })
        .collect()
}

/// Holes of one size: the members (indices into the holes given) and the size they are made to,
/// their mean radius. A part's holes drilled with one drill read a few hundredths apart off a
/// scan (a water pump's seven bolt holes Ø 6.12 to 6.28, 2026-12-12); they are one size when
/// their radii lie within [`ONE_SIZE`] of the smallest's, and at least a tolerance, as a pattern's
/// are. Each hole's own deviation is its radius less the size's.
#[derive(Clone, Debug, PartialEq)]
pub struct Size {
    pub radius: f64,
    pub members: Vec<usize>,
}

/// `holes` in sizes, smallest first: each run of radii within [`ONE_SIZE`] of its smallest (and at
/// least `tolerance`) one size. A hole with no radius is in none.
pub fn sizes(holes: &[Hole], tolerance: f64) -> Vec<Size> {
    let mut order: Vec<usize> = (0..holes.len()).filter(|&k| holes[k].radius > 0.0 && holes[k].radius.is_finite()).collect();
    order.sort_by(|&a, &b| holes[a].radius.total_cmp(&holes[b].radius));
    let mut out: Vec<Size> = Vec::new();
    let mut from = 0;
    while from < order.len() {
        let first = holes[order[from]].radius;
        let limit = first + (ONE_SIZE * first).max(tolerance);
        let to = (from..order.len()).take_while(|&k| holes[order[k]].radius <= limit).last().map_or(from + 1, |k| k + 1);
        let members: Vec<usize> = order[from..to].to_vec();
        let radius = members.iter().map(|&k| holes[k].radius).sum::<f64>() / members.len() as f64;
        out.push(Size { radius, members });
        from = to;
    }
    out
}

/// The pattern among `holes` (each measured on one plane square to `direction`): the most holes of
/// one size on one circle, three at least. With as many in two sizes, the larger circle.
pub fn pattern_of(mut holes: Vec<Hole>, direction: Vec3, tolerance: f64) -> Option<Pattern> {
    let direction = direction.normalized()?;
    if holes.len() < 3 || holes.iter().any(|h| !(h.radius > 0.0 && h.radius.is_finite() && h.middle.is_finite())) {
        return None;
    }
    let (x, y) = crate::in_plane(direction);
    let flat = |p: Vec3| [p.dot(x), p.dot(y)];
    holes.sort_by(|a, b| a.radius.total_cmp(&b.radius));
    // Runs of holes of one size, each within the share of the run's first.
    let mut best: Option<(Vec<usize>, [f64; 2], f64, f64)> = None;
    let mut from = 0;
    while from < holes.len() {
        let limit = holes[from].radius + (ONE_SIZE * holes[from].radius).max(tolerance);
        let to = (from..holes.len()).take_while(|&k| holes[k].radius <= limit).last().map_or(from, |k| k + 1);
        let run: Vec<usize> = (from..to).collect();
        from = to;
        if run.len() < 3 {
            continue;
        }
        let places: Vec<[f64; 2]> = run.iter().map(|&k| flat(holes[k].middle)).collect();
        let Some((middle, radius)) = crate::inspect_plan::circle(&places) else { continue };
        let off = places.iter().map(|q| ((q[0] - middle[0]).det_hypot(q[1] - middle[1]) - radius).abs()).fold(0.0, f64::max);
        if !(radius.is_finite() && radius > 0.0) || off > (ON_CIRCLE * 2.0 * radius).max(4.0 * tolerance) {
            continue;
        }
        let better = best.as_ref().is_none_or(|(members, _, r, _)| run.len() > members.len() || (run.len() == members.len() && radius > *r));
        if better {
            best = Some((run, middle, radius, off));
        }
    }
    let (members, middle, radius, off_circle) = best?;
    let angle = |h: &Hole| {
        let q = flat(h.middle);
        (q[1] - middle[1]).det_atan2(q[0] - middle[0])
    };
    let mut on: Vec<Hole> = members.iter().map(|&k| holes[k]).collect();
    on.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
    let even = std::f64::consts::TAU / on.len() as f64;
    let off_even = (0..on.len())
        .map(|k| {
            let gap = (angle(&on[(k + 1) % on.len()]) - angle(&on[k])).rem_euclid(std::f64::consts::TAU);
            (gap - even).abs()
        })
        .fold(0.0, f64::max)
        .to_degrees();
    // The circle's middle on the plane the holes' middles are on.
    let height = on.iter().map(|h| h.middle.dot(direction)).sum::<f64>() / on.len() as f64;
    let middle3 = x * middle[0] + y * middle[1] + direction * height;
    let mut others: Vec<Hole> = holes.iter().enumerate().filter(|(k, _)| !members.contains(k)).map(|(_, h)| *h).collect();
    others.sort_by(|a, b| b.radius.total_cmp(&a.radius));
    let about = |h: &Hole| {
        let q = flat(h.middle);
        (q[0] - middle[0]).det_hypot(q[1] - middle[1])
    };
    let bore = others.iter().position(|h| about(h) <= BORE_ABOUT * radius && h.radius < radius).map(|at| others.remove(at)).map(|h| (h, about(&h)));
    Some(Pattern { direction, holes: on, middle: middle3, diameter: 2.0 * radius, off_circle, off_even, bore, others })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hole(x: f64, y: f64, radius: f64) -> Hole {
        Hole { middle: Vec3::new(x, y, 3.0), axis: Vec3::Z, radius, rms: 0.0 }
    }

    /// `count` holes of `radius` on a circle of `diameter` about (`cx`, `cy`), the first at `start`
    /// degrees.
    fn ring(count: usize, diameter: f64, radius: f64, (cx, cy): (f64, f64), start: f64) -> Vec<Hole> {
        (0..count)
            .map(|k| {
                let (s, c) = (start + 360.0 * k as f64 / count as f64).to_radians().det_sin_cos();
                hole(cx + 0.5 * diameter * c, cy + 0.5 * diameter * s, radius)
            })
            .collect()
    }

    /// A water pump's bolt holes as its scan reads them (2026-12-12): seven Ø 6.12 to 6.28, two
    /// Ø 7.59 and 7.67, and its impeller's bore Ø 39.7, at a tolerance of 0.2 mm. The seven are one
    /// size, their mean (radius 3.089), as the two are (3.815): each lies within 4 % of its run's
    /// smallest or a tolerance (0.2 mm), and 3.06 to 3.795 is 0.735 mm, past both, so the sizes do
    /// not run together. The bore is a size of its own.
    #[test]
    fn holes_drilled_alike_are_one_size_and_the_rest_their_own() {
        let radii = [3.06, 3.13, 3.09, 3.08, 3.10, 3.07, 3.09, 3.795, 3.835, 19.85];
        let holes: Vec<Hole> = radii.iter().enumerate().map(|(k, &r)| hole(10.0 * k as f64, 0.0, r)).collect();
        let found = sizes(&holes, 0.2);
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(found[0].members.len(), 7);
        assert!((found[0].radius - 21.62 / 7.0).abs() < 1e-9, "{found:?}");
        assert_eq!(found[1].members, vec![7, 8]);
        assert!((found[1].radius - 3.815).abs() < 1e-9);
        assert_eq!(found[2].members, vec![9]);
        // A hole a drill size apart (Ø 6.2 beside Ø 6.8, 0.3 mm in radius) is not snapped to them.
        let apart = [hole(0.0, 0.0, 3.1), hole(10.0, 0.0, 3.1), hole(20.0, 0.0, 3.4)];
        assert_eq!(sizes(&apart, 0.2).len(), 2);
        assert!(sizes(&[], 0.2).is_empty());
        assert!(sizes(&[hole(0.0, 0.0, f64::NAN)], 0.2).is_empty());
    }

    /// A wheel's six stud holes Ø 18.5 on a 139.7 circle about (12, −7), with its bore Ø 77.8 and a
    /// valve hole elsewhere: the six are the pattern, the bore is the bore, the valve hole another.
    #[test]
    fn six_holes_on_a_circle_are_the_pattern_and_the_hole_at_its_middle_the_bore() {
        let mut holes = ring(6, 139.7, 9.25, (12.0, -7.0), 17.0);
        holes.push(hole(12.05, -7.0, 38.9));
        holes.push(hole(230.0, 40.0, 5.5));
        let p = pattern_of(holes, Vec3::Z, 0.2).unwrap();
        assert_eq!(p.holes.len(), 6);
        assert!((p.diameter - 139.7).abs() < 1e-9 && p.middle.dist(Vec3::new(12.0, -7.0, 3.0)) < 1e-9, "{p:?}");
        assert!(p.off_circle < 1e-9 && p.off_even < 1e-9, "{p:?}");
        // In order round the circle: each a sixth of a turn on from the one before.
        for (a, b) in p.holes.iter().zip(p.holes.iter().skip(1)) {
            let turn = (a.middle - p.middle).cross(b.middle - p.middle).dot(Vec3::Z);
            assert!(turn > 0.0 && ((a.middle - p.middle).dot(b.middle - p.middle) / (0.25 * 139.7 * 139.7) - 0.5).abs() < 1e-9);
        }
        let (bore, off) = p.bore.unwrap();
        assert!((bore.radius - 38.9).abs() < 1e-12 && (off - 0.05).abs() < 1e-9);
        assert_eq!(p.others.iter().map(|h| h.radius).collect::<Vec<_>>(), [5.5]);
    }

    /// A pump's flange: seven holes Ø 6.8 on a circle, one of them 4° out of place, and two Ø 8.3
    /// dowel holes. The seven are the pattern, said to be 4° off even; two holes are no pattern.
    #[test]
    fn holes_not_evenly_spaced_are_a_pattern_said_to_be_uneven_and_two_holes_are_none() {
        let mut holes = ring(7, 96.0, 3.4, (0.0, 0.0), 0.0);
        let (s, c) = 4f64.to_radians().det_sin_cos();
        holes[0] = hole(48.0 * c, 48.0 * s, 3.4);
        holes.extend(ring(2, 60.0, 4.15, (0.0, 0.0), 30.0));
        let p = pattern_of(holes.clone(), Vec3::Z, 0.1).unwrap();
        assert_eq!((p.holes.len(), p.others.len()), (7, 2));
        assert!((p.diameter - 96.0).abs() < 1e-9 && (p.off_even - 4.0).abs() < 1e-9, "{p:?}");
        assert!(p.bore.is_none());
        assert_eq!(pattern_of(holes[7..].to_vec(), Vec3::Z, 0.1), None);
    }

    /// Holes of one size that lie on no one circle are no pattern; of two rings as many strong,
    /// the larger circle is taken; and a hole a size apart is not of the ring.
    #[test]
    fn holes_scattered_are_no_pattern_and_the_larger_of_two_rings_is_taken() {
        let scattered = vec![hole(0.0, 0.0, 4.0), hole(50.0, 3.0, 4.0), hole(20.0, 41.0, 4.0), hole(-33.0, 12.0, 4.0), hole(8.0, -27.0, 4.0)];
        assert_eq!(pattern_of(scattered, Vec3::Z, 0.1), None);
        let mut two = ring(4, 60.0, 3.0, (0.0, 0.0), 0.0);
        two.extend(ring(4, 110.0, 5.0, (0.0, 0.0), 45.0));
        let p = pattern_of(two, Vec3::Z, 0.1).unwrap();
        assert!((p.diameter - 110.0).abs() < 1e-9 && p.others.len() == 4, "{p:?}");
        // 4 % and a tolerance apart is one size; more is not.
        let mut sizes = ring(5, 100.0, 5.0, (0.0, 0.0), 0.0);
        sizes[2].radius = 5.15;
        sizes[4].radius = 5.6;
        let p = pattern_of(sizes, Vec3::Z, 0.05).unwrap();
        assert_eq!((p.holes.len(), p.others.len()), (4, 1));
        // Hostile holes are refused, not read.
        assert_eq!(pattern_of(vec![hole(0.0, 0.0, f64::NAN), hole(1.0, 0.0, 1.0), hole(0.0, 1.0, 1.0)], Vec3::Z, 0.1), None);
        assert_eq!(pattern_of(ring(6, 100.0, 5.0, (0.0, 0.0), 0.0), Vec3::ZERO, 0.1), None);
    }
}
