//! A wheel's spoke read as the sections of a loft along its run.
//!
//! A cast wheel's spokes are sculpted: grooved in front, ribbed behind, their sides the windows'
//! walls. No body of revolution has them, whatever is cut from it (a car rim, 2026-12-07: a
//! fifth of the spokes' scan within 0.2 mm of the turned web with its windows cut; 98.9 % of a
//! spoke within 0.2 mm of a loft through its own sections). Cut square to its run, a spoke is
//! one closed loop from where it leaves the hub to where it meets the barrel, changing slowly.
//!
//! [`spoke`] reads those loops, from the first that lies inside the hub (no farther from the
//! axis than the windows' near edge: the loft's end is buried in the turned hub) out to the last
//! the cut gives the spoke as a loop of its own. Past that the cut runs on into the barrel: with
//! `flare`, each cut there is the spoke and its flare into the barrel's flange, its ends carried
//! into the wall ([`flared_root`]); else, and past the flare, the last loop is carried straight
//! on, narrowing inside the barrel's wall, so that end is buried too.

use cad_geom::det::DetMath as _;
use solidcore_record::{Plane, Vec2, Vec3};

use solidcraft_geom::prelude::*;

use crate::Scan;
use crate::reconstruct::Axis;

/// One section of a spoke: `station` is how far from the axis its plane is along the spoke's
/// run; `ring` is the closed loop in that plane (X across the spoke, Y along the axis from the
/// axis' point), anticlockwise from the top of the spoke's middle.
pub struct Section {
    pub station: f64,
    pub ring: Vec<Vec2>,
}

/// A spoke's sections ([`spoke`]), nearest the axis first, in planes through
/// `axis.point + out * station` with X `across` and Y the axis' direction.
pub struct Spoke {
    pub out: Vec3,
    pub across: Vec3,
    pub sections: Vec<Section>,
}

/// The stations tried between the windows' near and far edges.
const SPAN_STEPS: f64 = 36.0;
/// A loop this many times the middle loop's width or thickness is not the spoke alone: the cut
/// has run into the hub's far side or the barrel.
const ALONE_MOST: f64 = 1.6;
/// Inside the hub a loop is drawn in from the scan: by this share of the tolerance at the hub's
/// rim, by this many tolerances (at least this many mm) deep inside it, reached this many
/// tolerances in from the rim; outside the rim the step runs out over this many tolerances.
const INSET_AT_RIM: f64 = 0.75;
const INSET_DEEP: f64 = 5.0;
const INSET_DEEP_LEAST: f64 = 1.0;
const INSET_SINK: f64 = 40.0;
const INSET_RAMP: f64 = 25.0;
/// A clipped loop's corners are rounded over this many tolerances either way along it.
const CORNER: f64 = 5.0;
/// The hub's edge is where the windows begin, within this many tolerances.
const HUB_EDGE: f64 = 2.0;
/// The most sections a spoke is given: what the kernel's loft is proven to take (18 in parallel
/// planes, `wheel_cases_tests`).
const SECTIONS_MOST: usize = 18;
/// Neighbouring sections kept differ by no more than this share in width or thickness: across
/// one span of a larger change the loft's skin overshoots and the body has no volume.
const CHANGE_MOST: f64 = 0.15;
/// And lie no farther apart than this many tried stations.
const GAP_MOST: f64 = 6.0;
/// The step a clipped loop is walked in before its corners are rounded, as a share of the tolerance.
const WALK_SHARE: f64 = 0.5;

/// The heights of the spoke's end the barrel's wall is read at.
const TIP_HEIGHTS: usize = 24;
/// The end is held this many tolerances, and at least this many mm, inside the wall's far side.
const TIP_MARGIN: f64 = 5.0;
const TIP_MARGIN_LEAST: f64 = 1.0;
/// Each of the tip's sections is no narrower than this share of the one before.
const TIP_NARROWS: f64 = 0.8;
/// The most sections the tip is given.
const TIP_MOST: usize = 80;
/// The root's flare is cut at this share of the stations' step: it widens fast.
const FLARE_STEP: f64 = 0.5;

/// A loop's box: (least x, most x, least y, most y).
fn bounds(ring: &[Vec2]) -> (f64, f64, f64, f64) {
    ring.iter().fold((f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY), |(a, b, c, d), p| {
        (a.min(p.x), b.max(p.x), c.min(p.y), d.max(p.y))
    })
}

fn signed_area(ring: &[Vec2]) -> f64 {
    let n = ring.len();
    (0..n).map(|k| ring[k].x * ring[(k + 1) % n].y - ring[(k + 1) % n].x * ring[k].y).sum::<f64>() / 2.0
}

/// `ring` anticlockwise, from the point of its upper half nearest the spoke's middle line: every
/// section of a loft starts at the same place and runs the same way.
fn from_the_top(mut ring: Vec<Vec2>) -> Vec<Vec2> {
    if signed_area(&ring) < 0.0 {
        ring.reverse();
    }
    let (_, _, low, high) = bounds(&ring);
    let mid = (low + high) / 2.0;
    let start = (0..ring.len()).filter(|&i| ring[i].y > mid).min_by(|&a, &b| ring[a].x.abs().total_cmp(&ring[b].x.abs())).unwrap_or(0);
    ring.rotate_left(start);
    ring
}

/// The closed loop `ring` (begun between the lines) cut off straight at `x = -most` and at
/// `x = most`: on each side, all of the loop from where it first crosses the line to where it
/// last comes back is one straight stretch along the line. (Each point moved onto the line
/// instead folds the loop where its outline past the line goes back on itself.)
fn between_lines(ring: &[Vec2], most: f64) -> Vec<Vec2> {
    let mut ring = ring.to_vec();
    for side in [-1.0, 1.0] {
        let past = |p: Vec2| side * p.x > most;
        let n = ring.len();
        let (Some(first), Some(last)) = ((0..n).find(|&i| past(ring[i])), (0..n).rev().find(|&i| past(ring[i]))) else { continue };
        if first == 0 || past(ring[(last + 1) % n]) {
            continue;
        }
        let on = |a: Vec2, b: Vec2| a + (b - a) * ((side * most - a.x) / (b.x - a.x));
        let (enter, leave) = (on(ring[first - 1], ring[first]), on(ring[last], ring[(last + 1) % n]));
        ring.splice(first..=last, [enter, leave]);
    }
    ring
}

/// A cut through a spoke where it flares into the barrel's flange is the spoke and the barrel's
/// wall in one loop (`ring`). Of it, the stretches nearer the axis than the wall's inner skin
/// (`inside`) are the spoke's top and bottom with their flares out to the wall: exactly two, the
/// loop's stretches along the wall itself left out. They are joined through the wall along the
/// band's side `bury(y)` (`None` where the wall is not), walked in steps of `step`, so the loop's
/// ends lie in the wall. `None` when the loop has not two such stretches, one each way across, or
/// the wall does not stand behind their ends. A loop all inside is given back as it is.
fn flared_root(ring: &[Vec2], inside: &dyn Fn(Vec2) -> bool, bury: &dyn Fn(f64) -> Option<f64>, step: f64) -> Option<Vec<Vec2>> {
    let n = ring.len();
    // A loop all inside is the spoke still on its own.
    let Some(first_out) = (0..n).find(|&k| !inside(ring[k])) else { return Some(ring.to_vec()) };
    // The stretches inside, walked from a point outside.
    let mut runs: Vec<Vec<Vec2>> = Vec::new();
    let mut current: Vec<Vec2> = Vec::new();
    for k in 0..=n {
        let p = ring[(first_out + k) % n];
        if inside(p) && k < n {
            current.push(p);
        } else if !current.is_empty() {
            runs.push(std::mem::take(&mut current));
        }
    }
    // Specks of noise along the wall are no stretch of the spoke.
    let length = |run: &[Vec2]| run.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>();
    let longest = runs.iter().map(|r| length(r)).fold(0.0, f64::max);
    runs.retain(|r| length(r) >= 0.1 * longest);
    let [top, bottom] = <[Vec<Vec2>; 2]>::try_from(runs).ok()?;
    // Each runs from one side to the other, the second back the way the first came.
    let (a0, a1, b0, b1) = (*top.first()?, *top.last()?, *bottom.first()?, *bottom.last()?);
    if !(a0.x.signum() != a1.x.signum() && a1.x.signum() == b0.x.signum() && b1.x.signum() == a0.x.signum()) {
        return None;
    }
    // Along the band's side through the wall, from `from` to `to` (both on that side).
    let through = |from: Vec2, to: Vec2| -> Option<Vec<Vec2>> {
        let side = from.x.signum();
        let steps = ((to.y - from.y).abs() / step).ceil().clamp(1.0, 10_000.0) as usize;
        (0..=steps)
            .map(|t| {
                let y = from.y + (to.y - from.y) * t as f64 / steps as f64;
                bury(y).map(|half| Vec2::new(side * half, y))
            })
            .collect()
    };
    let mut out = top.clone();
    out.extend(through(a1, b0)?);
    out.extend(bottom);
    out.extend(through(b1, a0)?);
    Some(out)
}

/// A closed loop with its corners rounded: walked in steps of `step`, each point the mean of the
/// loop within `reach` of it along the loop. A stretch that bends gently stays where it is; a
/// corner (where a loop was clipped, inside the hub or the barrel's wall) is one no smooth spline
/// follows.
pub fn rounded(ring: &[Vec2], step: f64, reach: f64) -> Vec<Vec2> {
    let n = ring.len();
    let mut fine = Vec::new();
    for k in 0..n {
        let (a, b) = (ring[k], ring[(k + 1) % n]);
        let steps = ((a.dist(b) / step).ceil() as usize).max(1);
        for t in 0..steps {
            fine.push(a + (b - a) * (t as f64 / steps as f64));
        }
    }
    let m = fine.len();
    let half = ((reach / step).round() as usize).clamp(1, m / 4);
    let every = (half / 2).max(1);
    (0..m)
        .step_by(every)
        .map(|i| {
            let mut sum = Vec2::new(0.0, 0.0);
            for d in 0..=2 * half {
                sum += fine[(i + m + d - half) % m];
            }
            sum * (1.0 / (2 * half + 1) as f64)
        })
        .collect()
}

/// The spoke at `angle` round `axis` (radians, in [`crate::in_plane`]'s directions, as
/// [`crate::reconstruct::Spokes::angles`] are) as a loft's sections. `near` and `far` are how far
/// from the axis the windows beside it begin and end; `wall` is how far from the axis the barrel's
/// wall begins and ends at a height along the axis from its point (`None` where the barrel does
/// not reach). Else why not.
pub fn spoke(
    scan: &Scan,
    axis: &Axis,
    angle: f64,
    near: f64,
    far: f64,
    wall: &dyn Fn(f64) -> Option<(f64, f64)>,
    tolerance: f64,
    flare: bool,
) -> Result<Spoke, &'static str> {
    spoke_welded(scan, &crate::welded(scan.positions), axis, angle, near, far, wall, tolerance, flare)
}

/// [`spoke`] for each of `angles`, the scan welded once.
pub fn spokes(
    scan: &Scan,
    axis: &Axis,
    angles: &[f64],
    near: f64,
    far: f64,
    wall: &dyn Fn(f64) -> Option<(f64, f64)>,
    tolerance: f64,
    flare: bool,
) -> Result<Vec<Spoke>, &'static str> {
    let weld = crate::welded(scan.positions);
    angles.iter().map(|&angle| spoke_welded(scan, &weld, axis, angle, near, far, wall, tolerance, flare)).collect()
}

/// The half plane through `axis` and the spoke at `angle`, as [`crate::wheel::splice`] takes it:
/// its origin the axis' point, its X along the axis, its Y out through the spoke.
pub fn through(axis: &Axis, angle: f64) -> Plane {
    let (u, v) = crate::in_plane(axis.direction);
    Plane { origin: axis.point, x: axis.direction, y: u * angle.det_cos() + v * angle.det_sin() }
}

#[allow(clippy::too_many_arguments)]
fn spoke_welded(
    scan: &Scan,
    weld: &[u32],
    axis: &Axis,
    angle: f64,
    near: f64,
    far: f64,
    wall: &dyn Fn(f64) -> Option<(f64, f64)>,
    tolerance: f64,
    flare: bool,
) -> Result<Spoke, &'static str> {
    if !(near > 0.0 && far > near && tolerance > 0.0) {
        return Err("the windows beside the spoke have no size");
    }
    let (u, v) = crate::in_plane(axis.direction);
    let out = u * angle.det_cos() + v * angle.det_sin();
    let across = axis.direction.cross(out);
    let cut = |station: f64| -> Vec<Vec<Vec2>> {
        let plane = Plane { origin: axis.point + out * station, x: across, y: axis.direction };
        crate::section::section_welded(scan, weld, &plane).into_iter().filter(|r| r.closed && r.points.len() >= 3).map(|r| r.points).collect()
    };
    // The loop over the spoke's middle line with the smallest box.
    let own = |rings: &[Vec<Vec2>]| -> Option<Vec<Vec2>> {
        rings
            .iter()
            .filter(|r| r.iter().any(|p| p.x < 0.0) && r.iter().any(|p| p.x > 0.0))
            .min_by(|a, b| {
                let size = |r: &[Vec2]| {
                    let (x0, x1, y0, y1) = bounds(r);
                    (x1 - x0) * (y1 - y0)
                };
                size(a).total_cmp(&size(b))
            })
            .cloned()
    };
    let step = ((far - near) / SPAN_STEPS).max(tolerance);
    let middle = (near + far) / 2.0;
    let first = own(&cut(middle)).ok_or("the cut across the spoke's middle has no closed loop")?;
    let (x0, x1, y0, y1) = bounds(&first);
    let (wide, thick) = (x1 - x0, y1 - y0);
    if !(wide > 0.0 && thick > 0.0) {
        return Err("the cut across the spoke's middle has no size");
    }
    let alone = |ring: &[Vec2]| {
        let (a, b, c, d) = bounds(ring);
        b - a <= ALONE_MOST * wide && d - c <= ALONE_MOST * thick
    };
    // Inward to the first station whose loop reaches no farther from the axis than the hub's own
    // edge (the windows' near edge, give or take the scan's noise): there the spoke's sides have
    // run into the hub, and the loop is the hub's.
    let edge = near + HUB_EDGE * tolerance;
    let buried = |station: f64, ring: &[Vec2]| ring.iter().all(|p| station * station + p.x * p.x <= edge * edge);
    let mut sections: Vec<Section> = vec![Section { station: middle, ring: first }];
    loop {
        let (station, ring) = (sections[0].station, &sections[0].ring);
        if buried(station, ring) {
            break;
        }
        let next = station - step;
        if next <= 0.0 {
            return Err("the spoke does not run into the hub as one loop");
        }
        let ring = own(&cut(next)).filter(|r| alone(r)).ok_or("the spoke does not run into the hub as one loop")?;
        sections.insert(0, Section { station: next, ring });
    }
    // Outward while the cut gives the spoke a loop of its own.
    let mut last = middle;
    loop {
        let next = last + step;
        let Some(ring) = own(&cut(next)).filter(|r| alone(r)) else { break };
        sections.push(Section { station: next, ring });
        last = next;
    }
    // Inside the hub the loops are drawn in from the scan, so the loft leaves the hub through its
    // rim and nowhere lies on the hub's own faces: where a loop is the hub's own section the loft
    // and the turned hub are two fits of one surface, a few hundredths apart, and the kernel
    // cannot join bodies whose faces nearly coincide (a car rim, 2026-12-07). The first loop is
    // drawn in all round; the others by how far inside the hub's rim each point is, down to a
    // step under the tolerance at the rim that runs out a little way along the spoke.
    let (step_in, deep) = (INSET_AT_RIM * tolerance, (INSET_DEEP * tolerance).max(INSET_DEEP_LEAST));
    let (ramp, sink) = (INSET_RAMP * tolerance, INSET_SINK * tolerance);
    for (k, section) in sections.iter_mut().enumerate() {
        let station = section.station;
        let ring = from_the_top(std::mem::take(&mut section.ring));
        // Toward the loop's middle, as its box has it: a face moves square in, a corner both
        // ways, and no part of the loop is folded over another.
        let (x0, x1, y0, y1) = bounds(&ring);
        let (cx, cy, hx, hy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, ((x1 - x0) / 2.0).max(1e-9), ((y1 - y0) / 2.0).max(1e-9));
        section.ring = ring
            .iter()
            .map(|&p| {
                let from_axis = (station * station + p.x * p.x).sqrt();
                let by = if k == 0 {
                    deep
                } else if from_axis >= near + ramp {
                    0.0
                } else if from_axis >= near {
                    step_in * (near + ramp - from_axis) / ramp
                } else {
                    step_in + (deep - step_in) * ((near - from_axis) / sink).min(1.0)
                };
                let (u, v) = ((p.x - cx) / hx, (p.y - cy) / hy);
                let most = u.abs().max(v.abs());
                if by <= 0.0 || most <= 0.0 { p } else { Vec2::new(p.x - by.min(hx) * u / most, p.y - by.min(hy) * v / most) }
            })
            .collect();
    }
    // On into the barrel's wall: the last loop carried straight along the run, held inside a
    // radius that lies within the wall at every height of the loop, so it narrows as the wall
    // curves across it and ends buried. (The root's own flare into the barrel's flange changes
    // too fast between sections for a loft the kernel takes, and a root turned across the
    // spoke's width lies on the loft's own faces, which the kernel cannot join: a car rim,
    // 2026-12-07.)
    let (low, high, start) = {
        let end = &sections[sections.len() - 1];
        let (_, _, c, d) = bounds(&end.ring);
        (c, d, end.station)
    };
    let walls: Option<Vec<(f64, f64)>> = (0..=TIP_HEIGHTS).map(|k| wall(low + (high - low) * k as f64 / TIP_HEIGHTS as f64)).collect();
    let walls = walls.ok_or("the barrel does not stand behind all of the spoke's end")?;
    let (skin_near, skin_far, back) = walls.iter().fold((f64::INFINITY, 0.0_f64, f64::INFINITY), |(n, f, o), w| (n.min(w.0), f.max(w.0), o.min(w.1)));
    let margin = (TIP_MARGIN * tolerance).max(TIP_MARGIN_LEAST);
    let held = back - margin;
    if held < skin_near + margin {
        return Err("the barrel's wall behind the spoke's end is too thin to bury the end in");
    }
    if start >= held {
        return Err("the spoke's own loops run past the barrel's wall");
    }
    // Where the tip ends: past the wall's inner skin at every height where the wall allows it.
    let finish = skin_far.min(held - 0.5 * margin).max(start + step);
    // The root's flare into the barrel's flange: the cut goes on past where the spoke is a loop
    // of its own, each loop the spoke and its flare out to the wall's inner skin, its ends carried
    // into the wall ([`flared_root`]), so the loft widens as the casting does (a car rim, 0.4
    // points within 0.2 mm, 2026-12-11). Where a cut gives no such loop, the last one is carried
    // on as below.
    if flare {
        // Nearer the axis than the wall's inner skin by the tolerance: the spoke's; held this far
        // into the wall: where its ends are buried.
        let half = |r: f64, station: f64| (r > station).then(|| (r * r - station * station).sqrt());
        let mut station = start;
        while station < finish {
            let next = (station + FLARE_STEP * step).min(finish);
            let inside = |p: Vec2| wall(p.y).and_then(|(inner, _)| half(inner - tolerance, next)).is_some_and(|h| p.x.abs() < h);
            let bury = |y: f64| wall(y).and_then(|(inner, outer)| half((inner + margin).min(outer - margin), next));
            let Some(ring) = own(&cut(next))
                .and_then(|r| flared_root(&r, &inside, &bury, WALK_SHARE * tolerance))
                .filter(|r| r.len() >= 3 && signed_area(r).abs() > 0.0)
            else {
                break;
            };
            sections.push(Section { station: next, ring: rounded(&ring, WALK_SHARE * tolerance, CORNER * tolerance) });
            station = next;
        }
    }
    let (reach, start) = {
        let end = &sections[sections.len() - 1];
        let (a, b, _, _) = bounds(&end.ring);
        ((-a).max(b), end.station)
    };
    let tip = from_the_top(sections[sections.len() - 1].ring.clone());
    let half_at = |station: f64| reach.min((held * held - station * station).max(0.0).sqrt());
    let mut station = start;
    for _ in 0..TIP_MOST {
        if station >= finish {
            break;
        }
        // A step on, or sooner where the wall's curve narrows the loop fast.
        let narrow = TIP_NARROWS * half_at(station);
        let mut next = station + step;
        if half_at(next) < narrow {
            next = (held * held - narrow * narrow).max(0.0).sqrt().max(station + 0.05 * step);
        }
        let next = next.min(finish);
        let most = half_at(next);
        let clipped = between_lines(&tip, most);
        let ring = if most < reach { rounded(&clipped, WALK_SHARE * tolerance, CORNER * tolerance) } else { clipped };
        sections.push(Section { station: next, ring });
        station = next;
        if station >= finish {
            break;
        }
    }
    if station < finish {
        return Err("the spoke's end could not be carried into the barrel's wall");
    }
    for s in &mut sections {
        s.ring = from_the_top(std::mem::take(&mut s.ring));
    }
    // The sections a loft takes: where the loop changes, never more than a few stations apart.
    let sizes: Vec<(f64, f64)> = sections
        .iter()
        .map(|s| {
            let (a, b, c, d) = bounds(&s.ring);
            (b - a, d - c)
        })
        .collect();
    let change = |a: usize, b: usize| {
        let share = |p: f64, q: f64| (p - q).abs() / p.max(q).max(1e-9);
        share(sizes[a].0, sizes[b].0).max(share(sizes[a].1, sizes[b].1))
    };
    let n = sections.len();
    let mut loosened = 1.0;
    let kept = loop {
        let mut kept = vec![0usize];
        for k in 1..n - 1 {
            let last = kept[kept.len() - 1];
            if change(last, k + 1) > CHANGE_MOST * loosened || sections[k + 1].station - sections[last].station > GAP_MOST * step * loosened {
                kept.push(k);
            }
        }
        kept.push(n - 1);
        if kept.len() <= SECTIONS_MOST {
            break kept;
        }
        loosened *= 1.25;
        if loosened > 4.0 {
            return Err("the spoke changes along its run more than a loft's sections can follow");
        }
    };
    let mut index = 0;
    sections.retain(|_| {
        index += 1;
        kept.contains(&(index - 1))
    });
    Ok(Spoke { out, across, sections })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A loop through the corners, walked in steps of half a millimetre (a scan's cut is dense).
    fn walked(corners: &[(f64, f64)]) -> Vec<Vec2> {
        let mut out = Vec::new();
        for k in 0..corners.len() {
            let (a, b) = (Vec2::new(corners[k].0, corners[k].1), Vec2::new(corners[(k + 1) % corners.len()].0, corners[(k + 1) % corners.len()].1));
            let steps = (a.dist(b) / 0.5).ceil().max(1.0) as usize;
            for t in 0..steps {
                out.push(a + (b - a) * (t as f64 / steps as f64));
            }
        }
        out
    }

    /// A cut past where a spoke meets the barrel: the spoke (x within ±40, y 0 to 10) and the
    /// wall's two sides (x 40 to 45 either way, y -20 to 30) in one loop. With the wall's inner
    /// skin at |x| 40 (a point is the spoke's within 39), the spoke's top and bottom are the two
    /// stretches inside; joined through the wall at |x| 41, the loop is the spoke out to the wall,
    /// 82 by 10, none of the wall's sides with it. A loop all inside is given back as it is; one
    /// with a third stretch inside, or one the wall does not stand behind, is no root.
    #[test]
    fn a_spokes_root_is_its_cut_inside_the_barrels_wall() {
        let cut = walked(&[
            (-45.0, -20.0),
            (-40.0, -20.0),
            (-40.0, 0.0),
            (40.0, 0.0),
            (40.0, -20.0),
            (45.0, -20.0),
            (45.0, 30.0),
            (40.0, 30.0),
            (40.0, 10.0),
            (-40.0, 10.0),
            (-40.0, 30.0),
            (-45.0, 30.0),
        ]);
        let inside = |p: Vec2| p.x.abs() < 39.0;
        let bury = |_: f64| Some(41.0);
        let root = flared_root(&cut, &inside, &bury, 0.1).expect("a root");
        let (x0, x1, y0, y1) = bounds(&root);
        assert!((x0 + 41.0).abs() < 1e-9 && (x1 - 41.0).abs() < 1e-9, "out to the wall: {x0} {x1}");
        assert!(y0.abs() < 1e-9 && (y1 - 10.0).abs() < 1e-9, "the spoke's own height: {y0} {y1}");
        assert!((signed_area(&root).abs() - 820.0).abs() < 1.0, "the spoke out to the wall: {}", signed_area(&root));

        let alone = walked(&[(-30.0, 0.0), (30.0, 0.0), (30.0, 10.0), (-30.0, 10.0)]);
        assert_eq!(flared_root(&alone, &inside, &bury, 0.1), Some(alone.clone()));
        // A third stretch inside: a rib across the middle of the cavity.
        let mut ribbed = cut.clone();
        ribbed.extend(walked(&[(-45.0, 25.0), (0.0, 25.0), (0.0, 26.0)]));
        assert_eq!(flared_root(&ribbed, &inside, &bury, 0.1), None);
        assert_eq!(flared_root(&cut, &inside, &|_| None, 0.1), None, "no wall to bury the ends in");
    }
}
