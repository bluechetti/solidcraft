//! A part read as features along one direction, from the scan's own sections: each closed loop
//! of a slice followed from slice to slice for as long as it lasts (a track), so that an outline
//! which runs through the part is one feature from where it starts to where it stops, whatever
//! the other loops do meanwhile. [`crate::stack`] cuts the part into slabs wherever any loop
//! changes, and sketches every loop again in each slab: a cast flange 19 mm tall, with rounds
//! on every edge, came out as 23 slabs with a seam round the part at each (2026-12-07). Read by
//! its loops, the same scan is 18 features: the plate's outline, its 8 pockets, 4 bolt holes,
//! the bore, the boss and two pads.
//!
//! A track's walls are read in three parts: its two ends, where the loop moves in or out fast
//! (a round or a chamfer where the wall meets a flat), and the middle between them, where it
//! moves in a line with height (its draft; none for a wall square to the slices). A loop that is
//! a circle all the way and whose radius is in no line (a dome, a spherical seat) is turned: its
//! radius at each height is its profile.

use cad_geom::det::DetMath as _;
use std::collections::BTreeMap;

use solidcore_record::{Plane, Vec2};
use solidcraft_geom::prelude::*;

use crate::Scan;
use crate::budget::Measures;
use crate::profile::{area, contains};
use crate::section::section_welded;
use crate::stack::Stack;

/// How a track's wall runs between its ends.
#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    /// In a line with height: how far the loop moves out for each mm up the stack (the tangent
    /// of its draft; 0 for a wall square to the slices).
    Straight { slope: f64 },
    /// A circle about `centre` (in the stack's plane) all the way, its radius in no line: the
    /// radius at each height, low to high, from the track's low end to its high end.
    Turned { centre: Vec2, profile: Vec<(f64, f64)> },
}

/// One loop of the slices, followed for as long as it lasts.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// How many other loops it lies inside: an even number is an outline of material, an odd one
    /// a hole in it.
    pub depth: usize,
    /// Where it starts and stops along the stack's direction.
    pub low: f64,
    pub high: f64,
    /// The height of the slice its outline is taken from: in the middle of the part of it whose
    /// walls run in a line.
    pub middle: f64,
    /// That slice's loop: its middle (the mean of its points), the area it encloses (mm²) and its
    /// box, in the stack's plane.
    pub centre: Vec2,
    pub area: f64,
    pub low_corner: Vec2,
    pub high_corner: Vec2,
    pub form: Form,
    /// The radius of the round its wall ends in at its low end and at its high end, where the
    /// loop's way in or out there is a quarter circle within the tolerance.
    pub rounds: [Option<f64>; 2],
    /// How many slices it was read from.
    pub slices: usize,
}

impl Track {
    /// The track in words: what it is, from where to where, and how its wall runs.
    pub fn describe(&self) -> String {
        let kind = if self.hole() { "hole" } else { "outline" };
        let wall = match &self.form {
            Form::Straight { slope } if *slope == 0.0 => "square".to_string(),
            Form::Straight { slope } => format!("draft {:.1}°", slope.det_atan().to_degrees()),
            Form::Turned { profile, .. } => format!("turned, {} radii", profile.len()),
        };
        let round = |r: Option<f64>| r.map_or("-".to_string(), |r| format!("{r:.1}"));
        format!(
            "{kind} {:.2} to {:.2} mm, {:.0} mm², {wall}, rounds {}/{}",
            self.low,
            self.high,
            self.area,
            round(self.rounds[0]),
            round(self.rounds[1])
        )
    }

    /// Whether it is a hole in the material (cut), not an outline of it (joined).
    pub fn hole(&self) -> bool {
        self.depth % 2 == 1
    }
}

/// The tracks of a stack, outlines before the holes in them (by depth, then low to high).
#[derive(Clone, Debug, PartialEq)]
pub struct Tracks {
    pub tracks: Vec<Track>,
    /// The share of the slices' loops, by length, that the tracks hold: the rest is loops that
    /// last under [`LEAST_TRACK`] slices (a flat a slice grazes) or whose wall is in no line and
    /// is no circle (a freeform wall).
    pub held: f64,
}

/// A track less tall than this many of the tolerances a body is held to is no feature.
const THIN_TRACK: f64 = 2.0;

/// A loop lasting fewer slices than this is no feature (a flat a slice grazes); two slices are a
/// layer a slice or two thick, a plate's underside stepped by 1 mm. (In slices as they are: a
/// layer 1 mm thick and 6,300 mm² across is a feature however finely it is sliced.)
const LEAST_TRACK: usize = 2;

/// The distance the rules counted in slices mean: the slices' own, no less than twice the
/// distance a body may stand past the scan (the tolerance it is judged at). Slices closer than
/// that read the same wall more often, not a shorter wall's lean: at a slice every 0.14 mm and
/// a tolerance of 0.2 the round at the edge of a cast bracket's 1 mm layer was read as a draft
/// of 39°, and a boss's foot 0.2 mm above the flat it stands on.
fn coarse(step: f64, measures: &Measures) -> f64 {
    step.max(2.0 * measures.guard)
}

/// `count` slices of [`coarse`], in slices of `step`.
fn slices(count: usize, step: f64, measures: &Measures) -> usize {
    let per = coarse(step, measures) / step;
    if per.is_finite() && per > 1.0 { (count as f64 * per).ceil() as usize } else { count }
}
/// A wall may lean at most this much (the tangent of its draft) and still be followed from one
/// slice to the next; steeper, the loop is another feature's, or the run-out of a round.
const MOST_SLOPE: f64 = 2.0;
/// The steepest draft a track is built with.
const MOST_DRAFT: f64 = 1.0;
/// The run-out of a round at a track's end: a loop there still is the track's while it encloses
/// at least this share of the area of the track's last loop (and no more than one over it).
const STILL_AREA: f64 = 0.4;
/// The part of a track whose walls run in a line is at least this share of its slices.
const LEAST_MIDDLE: f64 = 0.25;
/// ... and this many slices: fewer tell no draft from a round's run-out, and are built square.
const LEAST_MIDDLE_SLICES: usize = 3;
/// A loop is a circle when it encloses at least this share of the area a circle of its length
/// would (a square encloses 0.785).
const ROUND_LOOP: f64 = 0.985;
/// A track is a circle when it is one in at least this share of its slices.
const MOSTLY_ROUND: f64 = 0.5;
/// Halvings, at most, to find where a track ends between two slices.
const END_HALVINGS: usize = 8;

/// One closed loop of a slice.
#[derive(Clone, Debug)]
struct Loop {
    centre: Vec2,
    area: f64,
    length: f64,
    low: Vec2,
    high: Vec2,
    depth: usize,
    /// How far its points lie from its middle, a fifth of them nearer: a circle's radius, and
    /// still its radius where something stands out from much of it (a boss eight ribs run into).
    radius: f64,
}

impl Loop {
    /// How far its box's corners lie from `other`'s, at the most.
    fn moved(&self, other: &Loop) -> f64 {
        self.low.dist(other.low).max(self.high.dist(other.high))
    }

    /// How far it lies out from `from` (the area between them over their mean length: the
    /// radii's difference for two circles).
    fn out_from(&self, from: &Loop) -> f64 {
        (self.area - from.area) / (0.5 * (self.length + from.length))
    }

    /// Whether it still is the loop `last` was, run in or out by a round: of the same kind, its
    /// middle inside `last`'s box, its area within [`STILL_AREA`] of `last`'s, and moved the same
    /// way all round: each side of its box as far out as the area between the two says the whole
    /// loop moved. A plate's outline and the boss with ribs standing on it have boxes alike, and
    /// 4,000 mm² between them: that is another loop, not the plate's run in by 11 mm.
    fn still(&self, last: &Loop, tolerance: f64) -> bool {
        let inside = self.centre.x >= last.low.x - tolerance
            && self.centre.y >= last.low.y - tolerance
            && self.centre.x <= last.high.x + tolerance
            && self.centre.y <= last.high.y + tolerance;
        let share = self.area / last.area;
        let out = self.out_from(last);
        let sides = [last.low.x - self.low.x, last.low.y - self.low.y, self.high.x - last.high.x, self.high.y - last.high.y];
        let even = sides.iter().all(|side| (side - out).abs() <= (3.0 * tolerance).max(0.5 * out.abs()));
        self.depth % 2 == last.depth % 2 && inside && even && (STILL_AREA..=1.0 / STILL_AREA).contains(&share)
    }

    fn round(&self) -> bool {
        4.0 * std::f64::consts::PI * self.area / (self.length * self.length) >= ROUND_LOOP
    }
}

/// The closed loops of the cut's runs longer than `least`, each with how many of the others it
/// lies inside.
fn loops_of(rings: &[Vec<Vec2>]) -> Vec<Loop> {
    rings
        .iter()
        .enumerate()
        .filter_map(|(k, points)| {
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
            let length = (0..n).map(|i| points[i].dist(points[(i + 1) % n])).sum::<f64>();
            let enclosed = 0.5 * area(points).abs();
            let first = *points.first()?;
            let depth = rings.iter().enumerate().filter(|&(j, other)| j != k && contains(other, first)).count();
            let centre = sum / n as f64;
            let mut reach: Vec<f64> = points.iter().map(|p| p.dist(centre)).collect();
            reach.sort_by(f64::total_cmp);
            let radius = reach.get(n / 5).copied()?;
            (enclosed.is_finite() && enclosed > 0.0 && length > 0.0).then_some(Loop { centre, area: enclosed, length, low, high, depth, radius })
        })
        .collect()
}

/// The scan's slices square to a stack's direction, each cut once.
struct Slicer<'a> {
    scan: &'a Scan<'a>,
    weld: Vec<u32>,
    stack: &'a Stack,
    least: f64,
    cut: BTreeMap<i64, Vec<Loop>>,
}

impl Slicer<'_> {
    /// The loops of the slice at height `at` (heights a nanometre apart are one slice).
    fn at(&mut self, at: f64) -> &[Loop] {
        let key = (at * 1e6).round() as i64;
        let (scan, weld, stack, least) = (self.scan, &self.weld, self.stack, self.least);
        self.cut.entry(key).or_insert_with(|| {
            let plane = Plane { origin: stack.origin + stack.direction * at, x: stack.x, y: stack.y };
            let rings: Vec<Vec<Vec2>> = section_welded(scan, weld, &plane)
                .into_iter()
                .filter(|r| r.closed && r.points.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() > least)
                .map(|r| r.points)
                .collect();
            loops_of(&rings)
        })
    }
}

/// A track being followed: its loops, low to high, each with its slice's height.
#[derive(Clone, Debug, Default)]
struct Run {
    loops: Vec<(f64, Loop)>,
}

/// The line (offset, slope) through `points` by least squares; level through their mean when
/// they are at one place.
fn line(points: &[(f64, f64)]) -> (f64, f64) {
    let n = points.len().max(1) as f64;
    let (st, sd) = points.iter().fold((0.0, 0.0), |(st, sd), (t, d)| (st + t, sd + d));
    let (mt, md) = (st / n, sd / n);
    let (stt, std) = points.iter().fold((0.0, 0.0), |(stt, std), (t, d)| (stt + (t - mt) * (t - mt), std + (t - mt) * (d - md)));
    let slope = if stt > 0.0 { std / stt } else { 0.0 };
    (md - slope * mt, slope)
}

/// How far a quarter round of `radius`, between a wall and the flat it ends on, stands off the
/// wall's own line at `from_end` from the flat.
fn round_off(radius: f64, from_end: f64) -> f64 {
    if from_end >= radius {
        return 0.0;
    }
    let across = radius - from_end;
    radius - (radius * radius - across * across).max(0.0).sqrt()
}

/// The radius of the quarter round that `points` (how far from the track's end, how far off
/// the wall's line) lie on within `tolerance`; none when they lie on none, or stand off the line
/// by less than the tolerance anywhere (a sharp edge).
fn round_of(points: &[(f64, f64)], reach: f64, tolerance: f64) -> Option<f64> {
    if points.is_empty() || !(reach > 0.0) || !points.iter().any(|(_, off)| *off > tolerance) {
        return None;
    }
    let miss = |radius: f64| (points.iter().map(|(t, off)| (off - round_off(radius, *t)).det_powi(2)).sum::<f64>() / points.len() as f64).sqrt();
    // From a quarter of the reach to four times it, in steps of 5 %.
    let best = (0..58).map(|k| 0.25 * reach * 1.05f64.det_powi(k)).min_by(|a, b| miss(*a).total_cmp(&miss(*b)))?;
    (miss(best) <= tolerance).then_some(best)
}

/// A triangle facing within this of the stack's direction (a cosine: about 8°), either way, is
/// part of a flat.
const FLAT: f64 = 0.99;
/// A track's end within this many slices of a flat is on it.
const ON_A_FLAT: f64 = 1.5;

/// The heights of the scan's flats square to the stack's direction: where its triangles facing
/// along the direction (up or down) lie, each run of heights holding at least `least` mm² of
/// them one flat, at their mean height by area. Where a wall ends: a plate's faces, a pocket's
/// floor, a boss's top.
fn flats(scan: &Scan, stack: &Stack, least: f64) -> Vec<f64> {
    let bin = 0.25 * stack.step;
    let mut held: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
    for t in 0..scan.triangle_count() {
        let Some([a, b, c]) = scan.corners(t) else { continue };
        let cross = (b - a).cross(c - a);
        let twice = cross.len();
        if !(twice > 0.0 && twice.is_finite()) || (cross.dot(stack.direction) / twice).abs() < FLAT {
            continue;
        }
        let at = ((a + b + c) / 3.0 - stack.origin).dot(stack.direction);
        let cell = held.entry((at / bin).floor() as i64).or_insert((0.0, 0.0));
        cell.0 += 0.5 * twice;
        cell.1 += 0.5 * twice * at;
    }
    let mut levels = Vec::new();
    let mut run: Option<(i64, f64, f64)> = None;
    for (&k, &(area, moment)) in &held {
        run = match run {
            Some((last, a, m)) if k == last + 1 => Some((k, a + area, m + moment)),
            Some((_, a, m)) => {
                if a >= least {
                    levels.push(m / a);
                }
                Some((k, area, moment))
            }
            None => Some((k, area, moment)),
        };
    }
    if let Some((_, a, m)) = run
        && a >= least
    {
        levels.push(m / a);
    }
    levels
}

/// The scan read as tracks along `stack`'s direction, sliced as the stack was, between the heights
/// `within` when given. An error says why there is none.
pub fn read(scan: &Scan, stack: &Stack, measures: &Measures, within: Option<(f64, f64)>) -> Result<Tracks, String> {
    let tolerance = measures.form;
    let step = stack.step;
    let (least_track, least_middle) = (slices(LEAST_TRACK, step, measures), slices(LEAST_MIDDLE_SLICES, step, measures));
    if !(tolerance > 0.0 && step > 0.0) {
        return Err("the tolerance and the distance between slices must be above 0".into());
    }
    let (lo, hi) = scan
        .positions
        .iter()
        .map(|p| (*p - stack.origin).dot(stack.direction))
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(v), h.max(v)));
    // Only between two heights, when asked (a wheel's hub, a fifth of the wheel's own height).
    let (lo, hi) = within.map_or((lo, hi), |(from, to)| (lo.max(from), hi.min(to)));
    if !(hi - lo > 2.0 * step) {
        return Err("the scan is shorter along the direction than two slices".into());
    }
    let count = ((hi - lo) / step).round().max(1.0) as usize;
    let heights: Vec<f64> = (0..count).map(|k| lo + (k as f64 + 0.5) * step).collect();
    let mut slicer = Slicer { scan, weld: crate::welded(scan.positions), stack, least: measures.speck, cut: BTreeMap::new() };
    let jump = MOST_SLOPE * step + 2.0 * tolerance;

    // Each loop of a slice goes on the track whose last loop it is nearest to (of the same kind,
    // no further than a wall may lean in one slice), nearest pairs first; the rest start tracks.
    let mut done: Vec<Run> = Vec::new();
    let mut live: Vec<Run> = Vec::new();
    let mut all_length = 0.0;
    for &at in &heights {
        let loops = slicer.at(at).to_vec();
        all_length += loops.iter().map(|l| l.length).sum::<f64>();
        let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
        for (t, run) in live.iter().enumerate() {
            let Some((_, last)) = run.loops.last() else { continue };
            for (k, l) in loops.iter().enumerate() {
                let moved = l.moved(last);
                if l.depth % 2 == last.depth % 2 && moved <= jump {
                    pairs.push((moved, t, k));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut on, mut taken) = (vec![None; live.len()], vec![false; loops.len()]);
        for (_, t, k) in pairs {
            if on[t].is_none() && !taken[k] {
                on[t] = Some(k);
                taken[k] = true;
            }
        }
        let mut next: Vec<Run> = Vec::new();
        for (mut run, k) in live.into_iter().zip(on) {
            match k {
                Some(k) => {
                    run.loops.push((at, loops[k].clone()));
                    next.push(run);
                }
                None => done.push(run),
            }
        }
        next.extend(loops.into_iter().zip(taken).filter(|(_, t)| !t).map(|(l, _)| Run { loops: vec![(at, l)] }));
        live = next;
    }
    done.extend(live);

    // A track's ends take in the short runs beside them that still are its loop, run in or out
    // by a round faster than a wall leans: the slices nearest a flat.
    let (mut long, mut short): (Vec<Run>, Vec<Run>) = done.into_iter().partition(|r| r.loops.len() >= LEAST_TRACK);
    let touches = |a: f64, b: f64| (a - b).abs() <= 1.5 * step;
    loop {
        let mut grew = false;
        for run in &mut long {
            let (Some((first_at, first)), Some((last_at, last))) = (run.loops.first().cloned(), run.loops.last().cloned()) else { continue };
            if let Some(k) =
                short.iter().position(|s| s.loops.first().is_some_and(|(at, l)| *at > last_at && touches(*at, last_at) && l.still(&last, tolerance)))
            {
                run.loops.extend(short.remove(k).loops);
                grew = true;
            } else if let Some(k) = short
                .iter()
                .position(|s| s.loops.last().is_some_and(|(at, l)| *at < first_at && touches(*at, first_at) && l.still(&first, tolerance)))
            {
                let mut joined = short.remove(k).loops;
                joined.append(&mut run.loops);
                run.loops = joined;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }

    // A wall ends on a flat: an end found within a slice or so of one is on it, so two features
    // that meet at a flat (a boss on a plate, a pocket's mouth in the plate's top) end at one
    // height, not a few tenths apart with a gap or a sliver between them.
    let levels = flats(scan, stack, measures.speck_area());
    let on_flat = |at: f64| {
        levels
            .iter()
            .copied()
            .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
            .filter(|level| (level - at).abs() <= ON_A_FLAT * coarse(step, measures))
            .unwrap_or(at)
    };
    let mut tracks: Vec<Track> = Vec::new();
    let mut held_length = 0.0;
    for run in &long {
        let (Some((first_at, first)), Some((last_at, last))) = (run.loops.first(), run.loops.last()) else { continue };
        // Where it ends: between its last slice and the next, as far as its loop still is there.
        let mut end = |inside: f64, outside: f64, from: &Loop| {
            let (mut inside, mut outside) = (inside, outside.clamp(lo, hi));
            for _ in 0..END_HALVINGS {
                if !((outside - inside).abs() > measures.guard) {
                    break;
                }
                let middle = 0.5 * (inside + outside);
                if slicer.at(middle).iter().any(|l| l.still(from, tolerance)) {
                    inside = middle;
                } else {
                    outside = middle;
                }
            }
            0.5 * (inside + outside)
        };
        let low = on_flat(end(*first_at, first_at - step, first)).min(*first_at);
        let high = on_flat(end(*last_at, last_at + step, last)).max(*last_at);
        let n = run.loops.len();
        // How far each slice's loop lies out from the middle slice's; then the longest run of
        // slices in a line within the tolerance, an end slice left out at a time, whichever
        // lies further off the line.
        let (_, reference) = &run.loops[n / 2];
        let out: Vec<(f64, f64)> = run.loops.iter().map(|(at, l)| (*at, l.out_from(reference))).collect();
        let least = least_middle.max((LEAST_MIDDLE * n as f64).ceil() as usize);
        // Held to a quarter of the tolerance first: at the whole of it the start of a round is
        // taken into the line, and read as draft (a pad square to within 0.03 mm, flaring into
        // the plate over its last millimetre, read as leaning 8°).
        let middle_within = |within: f64| {
            let (mut from, mut to) = (0usize, n);
            loop {
                if n < least_middle + 1 {
                    break Some((0.0, 0.0, 0, n));
                }
                let (offset, slope) = line(&out[from..to]);
                let off = |k: usize| (out[k].1 - (offset + slope * out[k].0)).abs();
                if (from..to).all(|k| off(k) <= within) {
                    break Some((offset, slope, from, to));
                }
                if to - from <= least {
                    break None;
                }
                if off(from) >= off(to - 1) {
                    from += 1;
                } else {
                    to -= 1;
                }
            }
        };
        let fitted = middle_within(0.25 * tolerance).or_else(|| middle_within(0.5 * tolerance));
        let length: f64 = run.loops.iter().map(|(_, l)| l.length).sum();
        // A circle about one middle in most of its slices; where it is no circle (ribs run into
        // a boss's foot) its radius is how far most of its points lie from that middle.
        let rounds_about =
            run.loops.iter().filter(|(_, l)| l.round() && l.centre.dist(reference.centre) <= 2.0 * tolerance.max(0.01 * l.length)).count();
        let circle = reference.round() && rounds_about as f64 >= MOSTLY_ROUND * n as f64 && n > least_middle;
        let wall_and_rounds = fitted.filter(|(_, slope, _, _)| slope.abs() <= MOST_DRAFT).map(|(offset, slope, from, to)| {
            let wall = |at: f64| offset + slope * at;
            let round_at = |zone: &[(f64, f64)], end: f64| {
                let points: Vec<(f64, f64)> = zone.iter().map(|(at, d)| ((at - end).abs(), (d - wall(*at)).abs())).collect();
                let reach = points.iter().map(|(t, _)| *t).fold(0.0, f64::max) + 0.5 * step;
                round_of(&points, reach, tolerance)
            };
            let rounds = [round_at(&out[..from], low), round_at(&out[to..], high)];
            // An end left out of the line that is no round, over more than a slice or two: the
            // wall there is something else (a dome's side is no cone with rounded ends).
            let unread = (from > least_track && rounds[0].is_none()) || (n - to > least_track && rounds[1].is_none());
            (slope, (from + to) / 2, rounds, unread)
        });
        let (form, middle, rounds) = match wall_and_rounds {
            Some((slope, middle, rounds, unread)) if !unread => (Form::Straight { slope }, middle, rounds),
            // A circle whose wall is in no line, or ends in more than a round (a dome, a
            // spherical seat), is turned: its radius at each height is its profile.
            _ if circle => {
                let radius = |l: &Loop| if l.round() { (l.area / std::f64::consts::PI).sqrt() } else { l.radius };
                let mut profile: Vec<(f64, f64)> = run.loops.iter().map(|(at, l)| (*at, radius(l))).collect();
                // Carried on to its two ends along its last two slices.
                let carried = |a: (f64, f64), b: (f64, f64), at: f64| (at, (a.1 + (b.1 - a.1) * (at - a.0) / (b.0 - a.0)).max(0.0));
                if n >= 2 {
                    let (head, tail) = (carried(profile[1], profile[0], low), carried(profile[n - 2], profile[n - 1], high));
                    profile.insert(0, head);
                    profile.push(tail);
                }
                (Form::Turned { centre: reference.centre, profile }, n / 2, [None, None])
            }
            // Its middle in a line over most of it: built by that, its ends as they are.
            Some((slope, middle, rounds, _)) if fitted.is_some_and(|(_, _, from, to)| 2 * (to - from) >= n) => {
                (Form::Straight { slope }, middle, rounds)
            }
            // A wall in no line that is no circle: freeform, not held.
            _ => continue,
        };
        // A track thinner than the tolerance tells apart, end to end, is no feature: a pocket
        // floor's round or a letter read as a layer a few slices thick (a cast bracket sliced
        // every 0.14 mm read 25 of them 0.2 to 0.4 mm tall, 2026-12-10). The round is a fillet
        // and the letter detail; neither is built as a slab.
        if high - low < THIN_TRACK * measures.guard {
            continue;
        }
        let (at, of) = &run.loops[middle.min(n - 1)];
        held_length += length;
        tracks.push(Track {
            depth: of.depth,
            low,
            high,
            middle: *at,
            centre: of.centre,
            area: of.area,
            low_corner: of.low,
            high_corner: of.high,
            form,
            rounds,
            slices: n,
        });
    }
    if tracks.is_empty() {
        return Err("no loop of the slices lasts long enough to be a feature".into());
    }
    tracks.sort_by(|a, b| a.depth.cmp(&b.depth).then(a.low.total_cmp(&b.low)).then(b.area.total_cmp(&a.area)));
    Ok(Tracks { tracks, held: if all_length > 0.0 { held_length / all_length } else { 0.0 } })
}

#[cfg(test)]
mod tests {
    use solidcore_record::Vec3;

    use super::*;

    /// A turned shell about Z through the outline `profile` (radius, height), 96 sides, closed
    /// on the axis at both ends, stretched `wide` times along X (1: round; else an oval).
    fn turned(profile: &[(f64, f64)], wide: f64, positions: &mut Vec<Vec3>, triangles: &mut Vec<[u32; 3]>) {
        let (base, n) = (positions.len() as u32, 96u32);
        for &(r, z) in profile {
            for k in 0..n {
                let a = std::f64::consts::TAU * f64::from(k) / f64::from(n);
                positions.push(Vec3::new(wide * r * a.det_cos(), r * a.det_sin(), z));
            }
        }
        let rows = profile.len() as u32;
        for row in 0..rows - 1 {
            for k in 0..n {
                let (a, b) = (base + row * n + k, base + row * n + (k + 1) % n);
                triangles.push([a, b, a + n]);
                triangles.push([b, b + n, a + n]);
            }
        }
        let (foot, top) = (positions.len() as u32, positions.len() as u32 + 1);
        positions.push(Vec3::new(0.0, 0.0, profile[0].1));
        positions.push(Vec3::new(0.0, 0.0, profile[profile.len() - 1].1));
        for k in 0..n {
            triangles.push([foot, base + (k + 1) % n, base + k]);
            triangles.push([top, base + (rows - 1) * n + k, base + (rows - 1) * n + (k + 1) % n]);
        }
    }

    fn tracks_of(profile: &[(f64, f64)]) -> Tracks {
        tracks_wide(profile, 1.0)
    }

    fn tracks_wide(profile: &[(f64, f64)], wide: f64) -> Tracks {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        turned(profile, wide, &mut positions, &mut triangles);
        let scan = Scan::new(&positions, &triangles);
        let measures = Measures::one(0.1);
        let stack = crate::stack::read(&scan, Vec3::ZERO, Vec3::Z, &measures).unwrap();
        read(&scan, &stack, &measures, None).unwrap()
    }

    /// An oval boss 10 mm tall, its top edge rounded by 2 mm (2.8 along its length), is one
    /// track from end to end with square walls and a round at its high end: the stack reads the
    /// round as slabs of its own. Round, the same boss reads the same, its round 2 mm.
    #[test]
    fn a_rounded_edge_is_the_end_of_one_track_not_slabs() {
        let mut profile = vec![(20.0, 0.0), (20.0, 8.0)];
        for k in 1..=16 {
            let a = std::f64::consts::FRAC_PI_2 * f64::from(k) / 16.0;
            profile.push((18.0 + 2.0 * a.det_cos(), 8.0 + 2.0 * a.det_sin()));
        }
        let read = tracks_wide(&profile, 1.4);
        assert_eq!(read.tracks.len(), 1, "{:?}", read.tracks);
        let track = &read.tracks[0];
        assert!(!track.hole());
        assert!(track.low.abs() < 0.2 && (track.high - 10.0).abs() < 0.2, "{} to {}", track.low, track.high);
        assert!(matches!(track.form, Form::Straight { slope } if slope.abs() < 0.01), "{:?}", track.form);
        assert!(track.rounds[0].is_none(), "{:?}", track.rounds);
        assert!(track.rounds[1].is_some_and(|r| r > 1.6 && r < 3.2), "{:?}", track.rounds);
        assert!(read.held > 0.95, "{}", read.held);

        let round = tracks_of(&profile);
        assert_eq!(round.tracks.len(), 1, "{:?}", round.tracks);
        assert!(matches!(round.tracks[0].form, Form::Straight { slope } if slope.abs() < 0.01), "{:?}", round.tracks[0].form);
        assert!(round.tracks[0].rounds[1].is_some_and(|r| (r - 2.0).abs() < 0.4), "{:?}", round.tracks[0].rounds);
    }

    /// A cone is one track with its draft; a dome (a ball's cap) is one turned track with its
    /// radius at each height.
    #[test]
    fn a_cone_leans_and_a_dome_is_turned() {
        let cone = tracks_of(&[(30.0, 0.0), (20.0, 20.0)]);
        assert_eq!(cone.tracks.len(), 1);
        assert!(matches!(cone.tracks[0].form, Form::Straight { slope } if (slope + 0.5).abs() < 0.01), "{:?}", cone.tracks[0].form);
        assert_eq!(cone.tracks[0].rounds, [None, None]);

        let dome: Vec<(f64, f64)> = (0..=24)
            .map(|k| {
                let a = 1.2 * f64::from(k) / 24.0;
                (30.0 * a.det_cos(), 30.0 * a.det_sin())
            })
            .collect();
        let read = tracks_of(&dome);
        assert_eq!(read.tracks.len(), 1, "{:?}", read.tracks);
        let Form::Turned { centre, profile } = &read.tracks[0].form else { panic!("{:?}", read.tracks[0].form) };
        assert!(centre.dist(Vec2::new(0.0, 0.0)) < 0.05);
        for (at, r) in profile {
            let on = (30.0f64 * 30.0 - at * at).max(0.0).sqrt();
            assert!((r - on).abs() < 0.15, "radius {r} at {at}, the ball has {on}");
        }
    }

    /// A step (a boss on a wider plate) is two tracks, each from its own flat to its own.
    #[test]
    fn a_boss_on_a_plate_is_two_tracks() {
        let read = tracks_of(&[(30.0, 0.0), (30.0, 5.0), (12.0, 5.0), (12.0, 12.0)]);
        assert_eq!(read.tracks.len(), 2, "{:?}", read.tracks);
        let (plate, boss) = (&read.tracks[0], &read.tracks[1]);
        assert!((plate.high - 5.0).abs() < 0.15 && (boss.low - 5.0).abs() < 0.15, "{} {}", plate.high, boss.low);
        assert!((plate.area - std::f64::consts::PI * 900.0).abs() < 30.0 && (boss.area - std::f64::consts::PI * 144.0).abs() < 10.0);
    }

    /// Slices closer than twice the tolerance read no shorter wall's lean. A disc 1.2 mm thick
    /// whose edge is one quarter round (r 1.2) has no wall in a line: sliced every 0.15 mm, three
    /// of its slices lie in one within a quarter of the tolerance, and it was read as leaning (a
    /// cast bracket's 1 mm layer at 39°, 2026-12-09). It is built square, its ends as they are.
    #[test]
    fn close_slices_do_not_read_an_edges_round_as_draft() {
        let fine = Measures { step: 0.07, guard: 0.2, ..Measures::one(0.1) };
        assert_eq!((slices(3, 0.14, &fine), slices(2, 0.14, &fine), slices(3, 0.4, &fine), slices(3, 1.5, &fine)), (9, 6, 3, 3));
        let profile: Vec<(f64, f64)> = (0..=24)
            .map(|k| {
                let a = std::f64::consts::FRAC_PI_2 * f64::from(k) / 24.0;
                (28.8 + 1.2 * a.det_cos(), 1.2 * a.det_sin())
            })
            .collect();
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        turned(&profile, 1.3, &mut positions, &mut triangles);
        let scan = Scan::new(&positions, &triangles);
        let stack = crate::stack::read(&scan, Vec3::ZERO, Vec3::Z, &fine).unwrap();
        assert!(stack.step < 0.2, "{}", stack.step);
        let read = read(&scan, &stack, &fine, None).unwrap();
        assert_eq!(read.tracks.len(), 1, "{:?}", read.tracks);
        assert!(matches!(read.tracks[0].form, Form::Straight { slope } if slope == 0.0), "{:?}", read.tracks[0].form);
        // As it was read: the same slices with the tolerance a slice apart lean.
        let as_was = Measures { guard: 0.05, ..fine };
        let leant = super::read(&scan, &stack, &as_was, None).unwrap();
        assert!(matches!(leant.tracks[0].form, Form::Straight { slope } if slope.abs() > 0.05), "{:?}", leant.tracks[0].form);
    }

    /// A layer 0.3 mm thick on a plate is thinner than twice the tolerance (0.2) and is not a
    /// track, however finely it is sliced; a layer 1 mm thick is.
    #[test]
    fn a_layer_thinner_than_twice_the_tolerance_is_no_track() {
        let fine = Measures { step: 0.07, guard: 0.2, ..Measures::one(0.1) };
        for (thick, tracks) in [(0.3, 1), (1.0, 2)] {
            let profile = [(30.0, 0.0), (30.0, 5.0), (12.0, 5.0), (12.0, 5.0 + thick)];
            let (mut positions, mut triangles) = (Vec::new(), Vec::new());
            turned(&profile, 1.0, &mut positions, &mut triangles);
            let scan = Scan::new(&positions, &triangles);
            let stack = crate::stack::read(&scan, Vec3::ZERO, Vec3::Z, &fine).unwrap();
            let read = read(&scan, &stack, &fine, None).unwrap();
            assert_eq!(read.tracks.len(), tracks, "{thick} mm: {:?}", read.tracks);
        }
    }
}
