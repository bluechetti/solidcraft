//! A turned part's profile fitted to all of the part: every triangle of the scan folded about
//! the axis into the half plane the profile is drawn in (how far along the axis, how far out
//! from it), and the profile's lines and arcs fitted again to them ([`crate::chain::refit`]).
//!
//! A profile read off one cut through the axis, or off the radii of a stack of slices, holds a
//! few hundred points. Round the whole turn the part has thousands for each of its faces, and
//! their noise averages out: the profile's rounds and cones lie where the part's are, not where
//! one cut's few points put them.

use cad_geom::det::DetMath as _;
use cad_values::{Vec2, Vec3};
use solidcraft_geom::prelude::*;

use crate::Scan;
use crate::chain::{self, Beside, Outline, Piece};

/// The most folded points a profile is fitted to (an even sample of more).
const MOST_POINTS: usize = 200_000;

/// A profile is fitted again this many times over, each from where the last came to. Once: a
/// car rim's hub and web fitted four times over left the rim built on them with less of its
/// model on the scan (0.804 for 0.812, 2026-12-09).
const PASSES: usize = 1;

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

/// The scan's triangles folded about the axis as [`folded`] folds them, each with the step of the
/// turn it lies in (of [`ROUND_STEPS`]), all of them.
fn folded_steps(scan: &Scan, origin: Vec3, axis: Vec3, along: (f64, f64), out: f64) -> Vec<(Beside, u32)> {
    // Any two directions square to the axis and to each other, to tell the angle round it by.
    let aside = if axis.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let Some(u) = (aside - axis * aside.dot(axis)).normalized() else { return Vec::new() };
    let v = axis.cross(u);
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
        let angle = radial.dot(v).det_atan2(radial.dot(u)).rem_euclid(std::f64::consts::TAU);
        let step = ((angle / std::f64::consts::TAU * f64::from(ROUND_STEPS)) as u32).min(ROUND_STEPS - 1);
        read.push(((Vec2::new(z, r), Vec2::new(normal.dot(axis), outward)), step));
    }
    read
}

/// Which steps of the turn the scan has surface in, by place: cells `cell` wide along and out
/// from the axis.
fn steps_by_place(read: &[(Beside, u32)], cell: f64) -> std::collections::HashMap<(i64, i64), u128> {
    let mut seen: std::collections::HashMap<(i64, i64), u128> = std::collections::HashMap::new();
    for ((p, _), step) in read {
        *seen.entry(((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)).or_default() |= 1u128 << step;
    }
    seen
}

/// Of what was folded, the turned body's alone: the triangles at places (cells `cell` wide) where
/// the scan has surface over [`ROUND_SHARE`] of the turn. What is there over a few degrees only
/// (a spoke where it meets the barrel, a rib running into a boss, a pocket's wall) is not the
/// turned body's, and a profile fitted to it would be drawn towards it.
fn all_round(read: &[(Beside, u32)], cell: f64) -> Vec<Beside> {
    let cell = cell.max(1e-6);
    let seen = steps_by_place(read, cell);
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    // Near the axis a turn is shorter than its steps are wide: as many steps as cells go round.
    let needed = |p: Vec2| ROUND_SHARE * (std::f64::consts::TAU * p.y / cell).clamp(1.0, f64::from(ROUND_STEPS));
    let points: Vec<Beside> = read
        .iter()
        .filter(|((p, _), _)| seen.get(&key(*p)).is_some_and(|steps| f64::from(steps.count_ones()) >= needed(*p)))
        .map(|(beside, _)| *beside)
        .collect();
    crate::thinned(&points, MOST_POINTS)
}

/// [`folded`], of the turned body alone ([`all_round`]).
pub fn folded_round(scan: &Scan, origin: Vec3, axis: Vec3, along: (f64, f64), out: f64, cell: f64) -> Vec<Beside> {
    all_round(&folded_steps(scan, origin, axis, along, out), cell)
}

/// The radii of a turned profile read again on the scan that goes round (`folded_round`): at
/// each of `profile`'s heights (along the axis through `origin`), the middle radius of the
/// all-round points within half a `cell` of that height and within `reach` of the radius the
/// slice gave, where there are [`RADII_LEAST`] or more and that is more than `short` out from the
/// slice's; else the slice's. A slice's loop that
/// takes in ribs or pockets standing round a boss is no circle, its middle is pulled off the
/// axis and its radius comes out short (a cast bracket's boss, 1.2 mm at its foot, 2026-12-10);
/// what goes round more than half the turn is the boss's own wall.
pub fn round_radii(scan: &Scan, origin: Vec3, axis: Vec3, profile: &[(f64, f64)], reach: f64, short: f64, cell: f64) -> Vec<(f64, f64)> {
    let (Some(&(low, _)), Some(&(high, _))) = (profile.first(), profile.last()) else { return profile.to_vec() };
    let out = profile.iter().map(|(_, r)| *r).fold(0.0, f64::max) + reach;
    if !(reach > 0.0 && cell > 0.0 && out.is_finite()) {
        return profile.to_vec();
    }
    // The wall alone: a flat square to the axis (the boss's top, a floor) goes round as well,
    // at every radius out to its rim.
    let mut round: Vec<Vec2> = folded_round(scan, origin, axis, (low.min(high) - cell, low.max(high) + cell), out, cell)
        .into_iter()
        .filter(|(_, facing)| facing.y.abs() >= WALL_FACING)
        .map(|(p, _)| p)
        .collect();
    round.sort_by(|a, b| a.x.total_cmp(&b.x));
    profile
        .iter()
        .map(|&(at, r)| {
            let from = round.partition_point(|p| p.x < at - 0.5 * cell);
            let mut near: Vec<f64> =
                round[from..].iter().take_while(|p| p.x <= at + 0.5 * cell).map(|p| p.y).filter(|y| (y - r).abs() <= reach).collect();
            if near.len() < RADII_LEAST {
                return (at, r);
            }
            near.sort_by(f64::total_cmp);
            // Only a slice short of the wall is read again: that is what a loop pulled off the
            // axis gives; anywhere else the slice's own radius stands, so a profile is not
            // made of two readings in turn.
            let wall = near[near.len() / 2];
            if wall > r + short { (at, wall) } else { (at, r) }
        })
        .collect()
}

/// Where a turned track's axis crosses the plane through `point` square to the unit `axis`,
/// fitted to its own wall: the scan's triangles facing out from (or in to) `axis` through
/// `point` (by [`WALL_FACING`]), between the profile's ends, within `reach` of its radius at
/// their height, fitted as one circle in that plane (Kåsa's, weighted by area), then again
/// without the points farther than `tolerance` from it. `None` with too few points, or a
/// centre more than `reach` from `point`. A slice's loop that takes in ribs standing round a
/// boss is pulled off the boss's own middle, and every loop's middle with it (a cast bracket's
/// boss, 2026-12-10); the wall that goes round is the boss's.
pub fn own_centre(scan: &Scan, point: Vec3, axis: Vec3, profile: &[(f64, f64)], reach: f64, tolerance: f64) -> Option<Vec3> {
    let d = axis.normalized()?;
    let (&(low, _), &(high, _)) = (profile.first()?, profile.last()?);
    let u = d.any_perp().normalized()?;
    let v = d.cross(u);
    let radius_at = |h: f64| -> Option<f64> {
        let k = profile.partition_point(|(at, _)| *at < h);
        let near = [k.checked_sub(1), Some(k)].into_iter().flatten().filter_map(|i| profile.get(i));
        near.min_by(|a, b| (a.0 - h).abs().total_cmp(&(b.0 - h).abs())).map(|(_, r)| *r)
    };
    let mut wall: Vec<([f64; 2], f64)> = Vec::new();
    for t in 0..scan.triangle_count() {
        let Some([a, b, c]) = scan.corners(t) else { continue };
        let cross = (b - a).cross(c - a);
        let twice = cross.len();
        if !(twice > 0.0 && twice.is_finite()) {
            continue;
        }
        let m = (a + b + c) / 3.0 - point;
        let h = m.dot(d);
        if !(h >= low.min(high) && h <= low.max(high)) {
            continue;
        }
        let radial = m - d * h;
        let Some(out) = radial.normalized() else { continue };
        if (cross.dot(out) / twice).abs() < WALL_FACING {
            continue;
        }
        let Some(r) = radius_at(h) else { continue };
        if (radial.len() - r).abs() > reach {
            continue;
        }
        wall.push(([m.dot(u), m.dot(v)], 0.5 * twice));
    }
    if wall.len() < RADII_LEAST {
        return None;
    }
    let (mut centre, mut radius) = crate::fit::kasa(wall.iter().copied())?;
    for _ in 0..2 {
        let near = wall
            .iter()
            .copied()
            .filter(|([x, y], _)| (((x - centre[0]) * (x - centre[0]) + (y - centre[1]) * (y - centre[1])).sqrt() - radius).abs() <= tolerance);
        let Some((c, r)) = crate::fit::kasa(near) else { break };
        (centre, radius) = (c, r);
    }
    let moved = u * centre[0] + v * centre[1];
    (moved.len() <= reach).then(|| point + moved)
}

/// [`round_radii`] reads a wall from points facing out from (or in to) the axis by at least this
/// (a cosine: within about 45° of square to it).
const WALL_FACING: f64 = 0.7;

/// [`round_radii`] takes a height's radius from the scan that goes round only where this many of
/// its points or more are there.
const RADII_LEAST: usize = 8;

/// A rib standing out from a turned boss's wall: a thin wall square to the turn, on the plane
/// through the axis at `angle` round it (radians from the frame's first direction, towards its
/// second), its middle `offset` to the side of that plane, `width` across, and its top as
/// points (out from the axis, along it from the axis's origin), from the wall outwards. Its
/// sides run down to `floor` (along the axis: a pocket's floor beside it, or the boss's foot),
/// and its top is round across at `crown` radius where the scan reads one (else flat).
#[derive(Clone, Debug, PartialEq)]
pub struct Rib {
    pub angle: f64,
    pub offset: f64,
    pub width: f64,
    pub top: Vec<Vec2>,
    pub floor: f64,
    pub crown: Option<f64>,
}

/// Ribs are read out to this share of the boss's radius past its wall ...
const RIB_REACH: f64 = 0.5;
/// ... found round the boss in this many steps, on the ring just outside its wall, this many
/// tolerances wide ...
const RIB_STEPS: usize = 360;
const RIB_RING: f64 = 8.0;
/// ... and a rib turns no more than this round the boss (radians, about 20°): wider, it is a
/// wall or a lug, not a rib.
const RIB_MOST_TURN: f64 = 0.35;
/// A rib's top is read in steps of this many tolerances out from the axis.
const RIB_TOP_STEP: f64 = 2.5;
/// A rib's crown rounder than this many widths is read as flat, and one tighter than this share
/// of it as none (noise); one tighter than the other share is that share, a full round.
const RIB_FLAT: f64 = 20.0;
const RIB_TIGHT: f64 = 0.25;
const RIB_FULL_ROUND: f64 = 0.51;
/// A point faces a rib's side, or up from its top, by at least this (a cosine).
const RIB_FACING: f64 = 0.7;

/// The ribs standing round a turned boss of `radius` whose axis runs through `origin` along
/// `axis`, standing up from its foot at `foot` along the axis towards its other end at `top`:
/// where only a few places round the ring just outside its wall have surface above the foot (by
/// two tolerances), each is a rib when its sides are both read (the scan facing each way across
/// it) and its top falls from the wall outwards over three points or more. `u` sets where
/// angles are counted from. A cast bracket's boss stands among pockets with seven sloping ribs
/// round its foot (2026-12-11); a turned profile reads them as a foot that is no circle.
#[allow(clippy::too_many_arguments)]
pub fn ribs(scan: &Scan, origin: Vec3, axis: Vec3, u: Vec3, radius: f64, foot: f64, top: f64, tolerance: f64) -> Vec<Rib> {
    let (Some(d), true) = (axis.normalized(), radius > 0.0 && tolerance > 0.0 && radius.is_finite() && tolerance.is_finite()) else {
        return Vec::new();
    };
    let Some(u) = (u - d * u.dot(d)).normalized() else { return Vec::new() };
    let v = d.cross(u);
    let up = if top >= foot { 1.0 } else { -1.0 };
    let tall = (top - foot).abs();
    let (near, far) = (radius + tolerance, radius * (1.0 + RIB_REACH));
    // Each triangle's middle out from the boss: how far out, how high above the foot, the angle
    // round it, the way it faces and its middle (from `origin`).
    let mut read: Vec<(f64, f64, f64, Vec3, Vec3)> = Vec::new();
    for t in 0..scan.triangle_count() {
        let Some([a, b, c]) = scan.corners(t) else { continue };
        let Some(facing) = (b - a).cross(c - a).normalized() else { continue };
        let m = (a + b + c) / 3.0 - origin;
        let h = m.dot(d);
        let high = up * (h - foot);
        if !(high > -tall && high <= tall) {
            continue;
        }
        let radial = m - d * h;
        let r = radial.len();
        if !(r > near && r <= far) {
            continue;
        }
        read.push((r, high, radial.dot(v).det_atan2(radial.dot(u)), facing, m));
    }
    let step = std::f64::consts::TAU / RIB_STEPS as f64;
    let bin = |angle: f64| ((angle.rem_euclid(std::f64::consts::TAU) / step) as usize).min(RIB_STEPS - 1);
    let mut taken = vec![false; RIB_STEPS];
    for &(r, high, angle, _, _) in &read {
        if r <= radius + RIB_RING * tolerance && high > 2.0 * tolerance {
            taken[bin(angle)] = true;
        }
    }
    // Runs of steps with surface, round the turn; none when it all has (a flange) or none.
    let Some(gap) = taken.iter().position(|t| !*t) else { return Vec::new() };
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut from: Option<usize> = None;
    for k in 1..=RIB_STEPS {
        let i = (gap + k) % RIB_STEPS;
        match (taken[i], from) {
            (true, None) => from = Some(gap + k),
            (false, Some(f)) => {
                runs.push((f, gap + k - 1));
                from = None;
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    for (first, last) in runs {
        if (last - first + 1) as f64 * step > RIB_MOST_TURN {
            continue;
        }
        // Its points: those within a step of the run, round the turn.
        let inside = |angle: f64| {
            let k = ((angle.rem_euclid(std::f64::consts::TAU) / step) as usize).min(RIB_STEPS - 1);
            let k = if k + RIB_STEPS <= last + 1 { k + RIB_STEPS } else { k };
            k + 1 >= first && k <= last + 1
        };
        // (Below the foot, only its sides: a pocket's floor beside it is not the rib.)
        let all_mine: Vec<&(f64, f64, f64, Vec3, Vec3)> = read.iter().filter(|p| inside(p.2)).collect();
        let mine: Vec<&(f64, f64, f64, Vec3, Vec3)> = all_mine.iter().copied().filter(|p| p.1 > 2.0 * tolerance).collect();
        let (sx, sy) = mine.iter().fold((0.0, 0.0), |(x, y), p| (x + p.2.det_cos(), y + p.2.det_sin()));
        let angle = sy.det_atan2(sx);
        let e = u * angle.det_cos() + v * angle.det_sin();
        let side = d.cross(e);
        let mut plus: Vec<f64> = mine.iter().filter(|p| p.3.dot(side) >= RIB_FACING).map(|p| p.4.dot(side)).collect();
        let mut minus: Vec<f64> = mine.iter().filter(|p| p.3.dot(side) <= -RIB_FACING).map(|p| p.4.dot(side)).collect();
        // How low its sides go, below the foot too: near the lowest of them (a pocket's floor,
        // under its root round).
        let mut low_sides: Vec<f64> = all_mine.iter().filter(|p| p.3.dot(side).abs() >= RIB_FACING).map(|p| p.1).collect();
        low_sides.sort_by(f64::total_cmp);
        let floor_high = low_sides.get(low_sides.len() / 100).copied().unwrap_or(0.0).min(0.0);
        if plus.len() < RADII_LEAST || minus.len() < RADII_LEAST {
            continue;
        }
        plus.sort_by(f64::total_cmp);
        minus.sort_by(f64::total_cmp);
        let (p, n) = (plus[plus.len() / 2], minus[minus.len() / 2]);
        let width = p - n;
        if !(width > 2.0 * tolerance && width < radius * RIB_MOST_TURN) {
            continue;
        }
        let offset = 0.5 * (p + n);
        // Its top: the highest of the points facing up along its middle half, step by step out
        // from the wall, until a step has none.
        let cell = RIB_TOP_STEP * tolerance;
        let mut crest: Vec<(f64, f64)> = mine
            .iter()
            .filter(|p| (p.4.dot(side) - offset).abs() <= 0.25 * width && up * p.3.dot(d) >= 1.0 - RIB_FACING)
            .map(|p| (p.4.dot(e), p.1))
            .collect();
        crest.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut top_points: Vec<Vec2> = Vec::new();
        let mut at = near;
        while at < far {
            let from = crest.partition_point(|c| c.0 < at);
            let mut heights: Vec<f64> = crest[from..].iter().take_while(|c| c.0 < at + cell).map(|c| c.1).collect();
            if heights.is_empty() {
                break;
            }
            heights.sort_by(f64::total_cmp);
            // Near the highest, not it: a stray point of noise does not lift the top.
            let high = heights[(heights.len() * 9 / 10).min(heights.len() - 1)];
            top_points.push(Vec2::new(at + 0.5 * cell, foot + up * high));
            at += cell;
        }
        let (Some(inner), Some(outer)) = (top_points.first(), top_points.last()) else { continue };
        if top_points.len() < 3 || up * (inner.y - outer.y) < 3.0 * tolerance {
            continue;
        }
        // Its crown: the points facing up across it, below its top where they are, as one circle
        // across (Kåsa's); flat where that is no circle or a flat one.
        let top_at = |r: f64| -> Option<f64> {
            let k = top_points.partition_point(|p| p.x < r);
            let (a, b) = match (k.checked_sub(1).and_then(|i| top_points.get(i)), top_points.get(k)) {
                (Some(a), Some(b)) => (*a, *b),
                (Some(a), None) => (*a, *a),
                (None, Some(b)) => (*b, *b),
                (None, None) => return None,
            };
            Some(if b.x > a.x { a.y + (b.y - a.y) * (r - a.x) / (b.x - a.x) } else { a.y })
        };
        let across: Vec<([f64; 2], f64)> = mine
            .iter()
            .filter(|p| (p.4.dot(side) - offset).abs() <= 0.45 * width && up * p.3.dot(d) >= 1.0 - RIB_FACING)
            .filter_map(|p| top_at(p.4.dot(e)).map(|t| ([p.4.dot(side) - offset, up * (foot + up * p.1 - t)], 1.0)))
            .collect();
        let crown = (across.len() >= RADII_LEAST)
            .then(|| crate::fit::kasa(across.into_iter()))
            .flatten()
            .filter(|(centre, r)| centre[1] < 0.0 && *r > RIB_TIGHT * width && *r < RIB_FLAT * width)
            // No rounder than a little over the half width: a full round across, noise aside.
            .map(|(_, r)| r.max(RIB_FULL_ROUND * width));
        found.push(Rib { angle, offset, width, top: top_points, floor: foot + up * floor_high, crown });
    }
    found
}

/// A profile judged against the scan folded about its axis as a verdict judges a model, both
/// ways: the share of the scan beside it that lies within the tolerance of it, and the share of
/// the surface it turns that has the scan within the tolerance, round the turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Judged {
    pub scan: f64,
    pub model: f64,
}

/// `pieces` judged ([`Judged`]) at `tolerance`. The scan's side is read on `beside`, the folded
/// points to count (the same for every profile compared: those within reach of any of them); the
/// model's on `seen`, the steps of the turn the scan has surface in by place (cells `tolerance`
/// wide): each short run of the profile counts by the surface it turns (its length times how far
/// out it is) and holds the share of the turn's steps the scan is within a cell of it in.
fn judged(pieces: &[Piece], beside: &[Vec2], seen: &std::collections::HashMap<(i64, i64), u128>, tolerance: f64) -> Judged {
    let within = beside.iter().filter(|p| pieces.iter().any(|piece| chain::beside(piece, **p).0 <= tolerance)).count();
    let (mut turned, mut held) = (0.0, 0.0);
    for piece in pieces {
        let (from, to) = (piece.from(), piece.to());
        let length = match *piece {
            Piece::Line { .. } => from.dist(to),
            Piece::Arc { center, radius, ccw, .. } => {
                let way = if ccw { 1.0 } else { -1.0 };
                radius * (way * ((to - center).angle() - (from - center).angle())).rem_euclid(std::f64::consts::TAU)
            }
        };
        let runs = ((length / (0.5 * tolerance)).ceil() as usize).clamp(1, 2000);
        for k in 0..runs {
            let t = (k as f64 + 0.5) / runs as f64;
            let at = match *piece {
                Piece::Line { .. } => from + (to - from) * t,
                Piece::Arc { center, radius, ccw, .. } => {
                    let way = if ccw { 1.0 } else { -1.0 };
                    let start = (from - center).angle();
                    let swept = (way * ((to - center).angle() - start)).rem_euclid(std::f64::consts::TAU);
                    center + Vec2::from_angle(start + way * swept * t) * radius
                }
            };
            let weight = at.y.abs() * length / runs as f64;
            if !(weight > 0.0) {
                continue;
            }
            let (i, j) = ((at.x / tolerance).floor() as i64, (at.y.abs() / tolerance).floor() as i64);
            let mut steps = 0u128;
            for di in -1..=1 {
                for dj in -1..=1 {
                    steps |= seen.get(&(i + di, j + dj)).copied().unwrap_or(0);
                }
            }
            let round = (std::f64::consts::TAU * at.y.abs() / tolerance).clamp(1.0, f64::from(ROUND_STEPS));
            turned += weight;
            held += weight * (f64::from(steps.count_ones()) / round).min(1.0);
        }
    }
    Judged { scan: if beside.is_empty() { 0.0 } else { within as f64 / beside.len() as f64 }, model: if turned > 0.0 { held / turned } else { 0.0 } }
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
    let read: Vec<(Beside, u32)> = folded_steps(scan, origin, axis, (low - margin, high + margin), out + margin)
        .into_iter()
        .map(|((p, facing), step)| ((Vec2::new(p.x, side * p.y), Vec2::new(facing.x, side * facing.y)), step))
        .collect();
    let points = all_round(&read.iter().map(|((p, f), step)| ((Vec2::new(p.x, p.y.abs()), *f), *step)).collect::<Vec<_>>(), 2.0 * tolerance)
        .into_iter()
        .map(|(p, f)| (Vec2::new(p.x, side * p.y), f))
        .collect::<Vec<Beside>>();
    // A fit moves no farther than the part was looked for: where it asked for more, again from
    // where it came to, the part there now within reach.
    let mut fitted = outline.clone();
    let mut said: Vec<String> = Vec::new();
    for _ in 0..PASSES {
        match chain::refit_said(&fitted, closed, &points, tolerance, reach) {
            Ok((again, words)) => {
                fitted = again;
                said.push(words);
            }
            Err(why) if said.is_empty() => return Err(why),
            Err(_) => break,
        }
    }
    // What the fit did, judged as the verdict judges: on all the scan beside either profile, at
    // the scan's own tolerance (a third of the reach), both ways. Said, and not yet what decides:
    // holding more of the all-round points within the fit's tolerance does not always say the
    // body turned from the profile is nearer the scan (a car rim's barrel, 2026-12-09), and this
    // judgement alone did not either (its hub fitted four times over: judged nearer both ways,
    // the rim built on it further), for the spokes and holes are built to meet the profile as cut.
    if let (Outline::Chain(was), Outline::Chain(now)) = (outline, &fitted) {
        let judging = reach.max(tolerance) / 3.0;
        let all: Vec<Vec2> = crate::thinned(&read, MOST_POINTS).into_iter().map(|((p, _), _)| p).collect();
        let near = |pieces: &[Piece], p: Vec2| pieces.iter().any(|piece| chain::beside(piece, p).0 <= 3.0 * judging);
        let beside: Vec<Vec2> = all.into_iter().filter(|p| near(was, *p) || near(now, *p)).collect();
        let seen = steps_by_place(&read.iter().map(|((p, f), step)| ((Vec2::new(p.x, p.y.abs()), *f), *step)).collect::<Vec<_>>(), judging);
        let (before, after) = (judged(was, &beside, &seen, judging), judged(now, &beside, &seen, judging));
        let words = format!(
            "judged at {judging:.2} mm, the scan on it {:.1} % ({:.1}), it on the scan {:.1} % ({:.1})",
            100.0 * after.scan,
            100.0 * before.scan,
            100.0 * after.model,
            100.0 * before.model
        );
        said.push(words);
    }
    Ok((fitted, said.join("; ")))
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
                positions.push(Vec3::new(5.0 + 10.0 * a.det_cos(), 7.0 + 10.0 * a.det_sin(), f64::from(j)));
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

    /// A boss r 26 on a plate, with eight ribs standing round its foot: what goes round is the
    /// boss's wall, so a slice's short radius there is read again as 26.
    #[test]
    fn a_boss_with_ribs_at_its_foot_reads_its_own_radius() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        // The boss: a tube r 26 from z 0 to 10, 144 round by 40 along.
        let (round, along) = (144u32, 40u32);
        for j in 0..=along {
            for i in 0..round {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(round);
                positions.push(Vec3::new(26.0 * a.det_cos(), 26.0 * a.det_sin(), 0.25 * f64::from(j)));
            }
        }
        for j in 0..along {
            for i in 0..round {
                let (a, b) = (j * round + i, j * round + (i + 1) % round);
                triangles.push([a, b, a + round]);
                triangles.push([b, b + round, a + round]);
            }
        }
        // Its top: a flat disc at z 10, rings out to r 26 (it goes round at every radius).
        let centre = positions.len() as u32;
        positions.push(Vec3::new(0.0, 0.0, 10.0));
        for ring in 1..=26u32 {
            for i in 0..round {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(round);
                positions.push(Vec3::new(f64::from(ring) * a.det_cos(), f64::from(ring) * a.det_sin(), 10.0));
            }
        }
        for i in 0..round {
            triangles.push([centre, centre + 1 + i, centre + 1 + (i + 1) % round]);
        }
        for ring in 1..26u32 {
            for i in 0..round {
                let (a, b) = (centre + 1 + (ring - 1) * round + i, centre + 1 + (ring - 1) * round + (i + 1) % round);
                triangles.push([a, a + round, b]);
                triangles.push([b, a + round, b + round]);
            }
        }
        // Eight ribs: flat plates out from r 26 to 34, 0 to 3 high, each a few degrees wide.
        for k in 0..8u32 {
            let a = std::f64::consts::TAU * f64::from(k) / 8.0;
            let base = positions.len() as u32;
            for j in 0..=12u32 {
                for i in 0..=16u32 {
                    let (r, z) = (26.0 + 0.5 * f64::from(i), 0.25 * f64::from(j));
                    positions.push(Vec3::new(r * a.det_cos(), r * a.det_sin(), z));
                }
            }
            for j in 0..12u32 {
                for i in 0..16u32 {
                    let at = base + j * 17 + i;
                    triangles.push([at, at + 1, at + 17]);
                    triangles.push([at + 1, at + 18, at + 17]);
                }
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let profile = [(0.5, 24.8), (1.5, 25.2), (5.0, 26.0), (9.0, 26.0), (9.9, 25.5)];
        // At 9.9 the wall still goes round at 26 (the top's flat does too, at every radius, and is
        // not read as wall).
        let read = round_radii(&scan, Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), &profile, 2.0, 0.1, 0.5);
        // (A triangle's middle lies inside the circle by the chord's sag: 26 cos(π / 144).)
        for (&(at, _), &(at2, r)) in profile.iter().zip(&read) {
            assert_eq!(at, at2);
            assert!((r - 26.0).abs() < 0.01, "{read:?}");
        }
        // A slice already on the wall, or out past it, stands as read.
        let kept = round_radii(&scan, Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), &[(5.0, 26.05), (6.0, 27.0)], 2.0, 0.1, 0.5);
        assert_eq!(kept, vec![(5.0, 26.05), (6.0, 27.0)]);
        // Out of reach of what goes round, a slice's radius stands.
        let far = round_radii(&scan, Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), &[(5.0, 20.0)], 2.0, 0.1, 0.5);
        assert_eq!(far, vec![(5.0, 20.0)]);
    }

    /// A boss r 26 about an axis 0.4 mm off the one guessed, with eight ribs at its foot: its own
    /// wall puts the axis back to a hundredth.
    #[test]
    fn a_boss_with_ribs_finds_its_own_middle() {
        let off = Vec3::new(0.3, -0.25, 0.0);
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        let (round, along) = (144u32, 40u32);
        for j in 0..=along {
            for i in 0..round {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(round);
                positions.push(off + Vec3::new(26.0 * a.det_cos(), 26.0 * a.det_sin(), 0.25 * f64::from(j)));
            }
        }
        for j in 0..along {
            for i in 0..round {
                let (a, b) = (j * round + i, j * round + (i + 1) % round);
                triangles.push([a, b, a + round]);
                triangles.push([b, b + round, a + round]);
            }
        }
        for k in 0..8u32 {
            let a = std::f64::consts::TAU * f64::from(k) / 8.0 + 0.2;
            let base = positions.len() as u32;
            for j in 0..=12u32 {
                for i in 0..=16u32 {
                    let (r, z) = (26.0 + 0.5 * f64::from(i), 0.25 * f64::from(j));
                    positions.push(off + Vec3::new(r * a.det_cos(), r * a.det_sin(), z));
                }
            }
            for j in 0..12u32 {
                for i in 0..16u32 {
                    let at = base + j * 17 + i;
                    triangles.push([at, at + 1, at + 17]);
                    triangles.push([at + 1, at + 18, at + 17]);
                }
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let profile = [(0.5, 25.4), (5.0, 26.0), (9.5, 26.0)];
        let got = own_centre(&scan, Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), &profile, 2.0, 0.2).unwrap();
        assert!((got - off).len() < 0.01, "{got:?}");
    }

    /// Seven ribs 3 wide round a boss r 26, unevenly spaced, round across their tops at r 2, their
    /// tops falling from 3.5 at its wall to 0.5 at r 32: each is found where it stands, as wide
    /// as it is, its top and crown as they are; none is found where the boss stands alone.
    #[test]
    fn ribs_round_a_boss_are_read_with_their_width_and_top() {
        let (mut positions, mut triangles): (Vec<Vec3>, Vec<[u32; 3]>) = (Vec::new(), Vec::new());
        let quad = |positions: &mut Vec<Vec3>, triangles: &mut Vec<[u32; 3]>, a: Vec3, b: Vec3, c: Vec3, e: Vec3| {
            // a, b, e = a + (b - a) + (c - a): faces (b - a) × (c - a).
            let k = positions.len() as u32;
            positions.extend([a, b, c, e]);
            triangles.push([k, k + 1, k + 2]);
            triangles.push([k + 1, k + 3, k + 2]);
        };
        // The boss: a tube r 26 from z 0 to 10.
        let (round, along) = (144u32, 40u32);
        let base = positions.len() as u32;
        for j in 0..=along {
            for i in 0..round {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(round);
                positions.push(Vec3::new(26.0 * a.det_cos(), 26.0 * a.det_sin(), 0.25 * f64::from(j)));
            }
        }
        for j in 0..along {
            for i in 0..round {
                let (a, b) = (base + j * round + i, base + j * round + (i + 1) % round);
                triangles.push([a, b, a + round]);
                triangles.push([b, b + round, a + round]);
            }
        }
        let top = |r: f64| 3.5 - 0.5 * (r - 26.0);
        // Round across at r 2: its edges 2 - √(4 - 1.5²) below its middle.
        let crown = |across: f64| 2.0 - (4.0 - across * across).sqrt();
        let angles = [0.0, 0.8, 1.7, 2.5, 3.3, 4.1, 5.2];
        let up = Vec3::new(0.0, 0.0, 1.0);
        for &angle in &angles {
            let f64_angle: f64 = angle;
            let e = Vec3::new(f64_angle.det_cos(), f64_angle.det_sin(), 0.0);
            let side = up.cross(e);
            let at = |r: f64, across: f64, z: f64| e * r + side * across + up * z;
            for i in 0..24u32 {
                let (r0, r1) = (26.0 + 0.25 * f64::from(i), 26.0 + 0.25 * f64::from(i + 1));
                for j in 0..8u32 {
                    let shoulder = top(r0) - crown(1.5);
                    let (z0, z1) = (shoulder * f64::from(j) / 8.0, shoulder * f64::from(j + 1) / 8.0);
                    // Its sides, each facing out across it.
                    quad(&mut positions, &mut triangles, at(r0, 1.5, z0), at(r0, 1.5, z1), at(r1, 1.5, z0), at(r1, 1.5, z1));
                    quad(&mut positions, &mut triangles, at(r0, -1.5, z0), at(r1, -1.5, z0), at(r0, -1.5, z1), at(r1, -1.5, z1));
                }
                for j in 0..6u32 {
                    let (t0, t1) = (-1.5 + 0.5 * f64::from(j), -1.5 + 0.5 * f64::from(j + 1));
                    let z = |r: f64, t: f64| top(r) - crown(t);
                    quad(&mut positions, &mut triangles, at(r0, t0, z(r0, t0)), at(r1, t0, z(r1, t0)), at(r0, t1, z(r0, t1)), at(r1, t1, z(r1, t1)));
                }
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let read = ribs(&scan, Vec3::ZERO, up, Vec3::new(1.0, 0.0, 0.0), 26.0, 0.0, 10.0, 0.2);
        assert_eq!(read.len(), 7, "{read:?}");
        let apart = |a: f64, b: f64| {
            let off = (a - b).rem_euclid(std::f64::consts::TAU);
            off.min(std::f64::consts::TAU - off)
        };
        for &angle in &angles {
            let rib = read.iter().find(|r| apart(r.angle, angle) < 0.01).unwrap_or_else(|| panic!("none at {angle}: {read:?}"));
            assert!(rib.offset.abs() < 0.05 && (rib.width - 3.0).abs() < 0.05, "{rib:?}");
            // Round across at r 2, standing on the foot.
            assert!(rib.crown.is_some_and(|r| (r - 2.0).abs() < 0.2) && rib.floor.abs() < 0.2, "{rib:?}");
            assert!(rib.top.len() >= 10, "{rib:?}");
            for p in &rib.top {
                // The top falls 0.25 across a step out: read near its high side.
                assert!((p.y - top(p.x)).abs() < 0.2, "{rib:?}");
            }
        }
        // Read from the other end, the boss stands alone above its top: no rib.
        assert!(ribs(&scan, Vec3::ZERO, up, Vec3::new(1.0, 0.0, 0.0), 26.0, 10.0, 0.0, 0.2).is_empty());
    }
}
