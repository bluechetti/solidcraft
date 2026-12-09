//! A turned part's profile fitted to all of the part: every triangle of the scan folded about
//! the axis into the half plane the profile is drawn in (how far along the axis, how far out
//! from it), and the profile's lines and arcs fitted again to them ([`crate::chain::refit`]).
//!
//! A profile read off one cut through the axis, or off the radii of a stack of slices, holds a
//! few hundred points. Round the whole turn the part has thousands for each of its faces, and
//! their noise averages out: the profile's rounds and cones lie where the part's are, not where
//! one cut's few points put them.

use solidcore_record::{Vec2, Vec3};
use solidcraft_geom::prelude::*;

use crate::Scan;
use crate::chain::{self, Beside, Outline, Piece};

/// The most folded points a profile is fitted to (an even sample of more).
const MOST_POINTS: usize = 200_000;

/// The turn is read in this many steps round the axis ...
const ROUND_STEPS: u32 = 72;
/// ... and a place along and out from the axis is the turned body's where the scan has surface
/// there over this share of them or more: a spoke, a rib or a pocket's wall is there over a few.
const ROUND_SHARE: f64 = 0.5;

/// The scan's triangles folded about the axis through `origin` along the unit `axis`: each one's
/// middle as (along the axis from `origin`, out from the axis), with the way it faces in that
/// half plane. Only those between `along.0` and `along.1` and no farther out than `out`; an even
/// sample of them when there are more than [`MOST_POINTS`].
pub fn folded(scan: &Scan, origin: Vec3, axis: Vec3, along: (f64, f64), out: f64) -> Vec<Beside> {
    let mut points: Vec<Beside> = Vec::new();
    for t in 0..scan.triangle_count() {
        let Some([a, b, c]) = scan.corners(t) else { continue };
        let Some(normal) = (b - a).cross(c - a).normalized() else { continue };
        let middle = (a + b + c) / 3.0 - origin;
        let z = middle.dot(axis);
        let radial = middle - axis * z;
        let r = radial.len();
        if !(z >= along.0 && z <= along.1 && r <= out) {
            continue;
        }
        // On the axis itself the way out is not told: a face square to the axis faces along it.
        let outward = radial.normalized().map_or(0.0, |way| normal.dot(way));
        points.push((Vec2::new(z, r), Vec2::new(normal.dot(axis), outward)));
    }
    crate::thinned(&points, MOST_POINTS)
}

/// [`folded`], of the turned body alone: only the triangles at places (cells `cell` wide along
/// and out from the axis) where the scan has surface over [`ROUND_SHARE`] of the turn. What is
/// there over a few degrees only (a spoke where it meets the barrel, a rib running into a boss, a
/// pocket's wall) is not the turned body's, and a profile fitted to it would be drawn towards it.
pub fn folded_round(scan: &Scan, origin: Vec3, axis: Vec3, along: (f64, f64), out: f64, cell: f64) -> Vec<Beside> {
    // Any two directions square to the axis and to each other, to tell the angle round it by.
    let aside = if axis.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let Some(u) = (aside - axis * aside.dot(axis)).normalized() else { return Vec::new() };
    let v = axis.cross(u);
    let cell = cell.max(1e-6);
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut read: Vec<(Beside, u32)> = Vec::new();
    for t in 0..scan.triangle_count() {
        let Some([a, b, c]) = scan.corners(t) else { continue };
        let Some(normal) = (b - a).cross(c - a).normalized() else { continue };
        let middle = (a + b + c) / 3.0 - origin;
        let z = middle.dot(axis);
        let radial = middle - axis * z;
        let r = radial.len();
        if !(z >= along.0 && z <= along.1 && r <= out) {
            continue;
        }
        let outward = radial.normalized().map_or(0.0, |way| normal.dot(way));
        let angle = radial.dot(v).atan2(radial.dot(u)).rem_euclid(std::f64::consts::TAU);
        let step = ((angle / std::f64::consts::TAU * f64::from(ROUND_STEPS)) as u32).min(ROUND_STEPS - 1);
        read.push(((Vec2::new(z, r), Vec2::new(normal.dot(axis), outward)), step));
    }
    let mut seen: std::collections::HashMap<(i64, i64), u128> = std::collections::HashMap::new();
    for ((p, _), step) in &read {
        *seen.entry(key(*p)).or_default() |= 1u128 << step;
    }
    // Near the axis a turn is shorter than its steps are wide: as many steps as cells go round.
    let needed = |p: Vec2| ROUND_SHARE * (std::f64::consts::TAU * p.y / cell).clamp(1.0, f64::from(ROUND_STEPS));
    let points: Vec<Beside> = read
        .into_iter()
        .filter(|((p, _), _)| seen.get(&key(*p)).is_some_and(|steps| f64::from(steps.count_ones()) >= needed(*p)))
        .map(|(beside, _)| beside)
        .collect();
    crate::thinned(&points, MOST_POINTS)
}

/// `outline`, a turned part's profile drawn with X along the axis from `origin` and Y out from
/// it, fitted again to the scan folded about that axis. `None` where the profile given already
/// holds the folded scan as well ([`chain::refit`]).
pub fn refit(scan: &Scan, origin: Vec3, axis: Vec3, outline: &Outline, closed: bool, tolerance: f64) -> Option<Outline> {
    refit_said(scan, origin, axis, 1.0, outline, closed, tolerance, 3.0 * tolerance).ok().map(|(outline, _)| outline)
}

/// [`refit`], with what it did in words, or (`Err`) why the profile given stands. `side` is 1 for
/// a profile drawn out along its plane's Y, -1 for one drawn the other way (a half profile on the
/// far side of its axis); `reach` how far from the profile the part is looked for.
#[allow(clippy::too_many_arguments)]
pub fn refit_said(
    scan: &Scan,
    origin: Vec3,
    axis: Vec3,
    side: f64,
    outline: &Outline,
    closed: bool,
    tolerance: f64,
    reach: f64,
) -> Result<(Outline, String), String> {
    let side = if side < 0.0 { -1.0 } else { 1.0 };
    let Some(axis) = axis.normalized() else { return Err("no axis".into()) };
    // Everything the profile could reach: its ends and, for an arc, its whole circle.
    let (mut low, mut high, mut out) = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
    let mut span = |p: Vec2, by: f64| {
        low = low.min(p.x - by);
        high = high.max(p.x + by);
        out = out.max(p.y.abs() + by);
    };
    match outline {
        Outline::Circle { center, radius } => span(*center, *radius),
        Outline::Chain(pieces) => {
            for piece in pieces {
                match *piece {
                    Piece::Line { from, to } => {
                        span(from, 0.0);
                        span(to, 0.0);
                    }
                    Piece::Arc { center, radius, .. } => span(center, radius),
                }
            }
        }
    }
    if !(high > low) {
        return Err("a profile of no length".into());
    }
    let margin = 2.0 * reach.max(tolerance);
    let points: Vec<Beside> = folded_round(scan, origin, axis, (low - margin, high + margin), out + margin, 2.0 * tolerance)
        .into_iter()
        .map(|(p, facing)| (Vec2::new(p.x, side * p.y), Vec2::new(facing.x, side * facing.y)))
        .collect();
    chain::refit_said(outline, closed, &points, tolerance, reach)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cylinder of r 10 from z 0 to 30 about an axis through (5, 7, 0) along Z, as a scan of
    /// 96 by 30 quads, folds onto the line r = 10: every folded point 10 out (less the chord's
    /// sag, 0.005), between 0 and 30 along, facing out.
    #[test]
    fn a_cylinder_folds_onto_a_line() {
        let (round, up) = (96u32, 30u32);
        let mut positions = Vec::new();
        for j in 0..=up {
            for i in 0..round {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(round);
                positions.push(Vec3::new(5.0 + 10.0 * a.cos(), 7.0 + 10.0 * a.sin(), f64::from(j)));
            }
        }
        let mut triangles = Vec::new();
        for j in 0..up {
            for i in 0..round {
                let (a, b) = (j * round + i, j * round + (i + 1) % round);
                triangles.push([a, b, a + round]);
                triangles.push([b, b + round, a + round]);
            }
        }
        let points = folded(&Scan::new(&positions, &triangles), Vec3::new(5.0, 7.0, 0.0), Vec3::new(0.0, 0.0, 1.0), (0.0, 30.0), 20.0);
        assert_eq!(points.len(), triangles.len());
        for (p, facing) in &points {
            assert!((p.y - 10.0).abs() < 0.01 && p.x > 0.0 && p.x < 30.0, "{p:?}");
            assert!(facing.x.abs() < 1e-9 && facing.y.abs() > 0.99, "{facing:?}");
        }
        // A profile drawn 0.25 mm too far out (within three tolerances) is brought onto it.
        let off = Outline::Chain(vec![Piece::Line { from: Vec2::new(0.0, 10.25), to: Vec2::new(30.0, 10.25) }]);
        let Some(Outline::Chain(pieces)) =
            refit(&Scan::new(&positions, &triangles), Vec3::new(5.0, 7.0, 0.0), Vec3::new(0.0, 0.0, 1.0), &off, false, 0.1)
        else {
            panic!("fitted again")
        };
        let [Piece::Line { from, to }] = pieces.as_slice() else { panic!("one line: {pieces:?}") };
        assert!((from.y - 10.0).abs() < 0.01 && (to.y - 10.0).abs() < 0.01, "{pieces:?}");
    }
}
