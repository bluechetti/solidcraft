//! Auto Surface: one patch network over a whole scan, for parts no exact face describes (cast and
//! organic parts). Design: `~/Projects/solidcraft-handoff/designs/A1-wrap-and-hybrid.md`.
//!
//! The layout and the rounds are adapted from d0pawlus/SurfaceCraft's `surface.wrap` (MIT OR
//! Apache-2.0, `geom/src/reduce.rs`, `fit/src/patch.rs`, `engine/src/cmd/wrap_rounds.rs`); the fit
//! is ours: where its patches pass through about ten points of the scan each, ours are fitted to
//! the scan by least squares, so noise averages out instead of being copied.
//!
//! 1. **Coarse mesh**: the scan reduced by [`crate::reduce::reduce_held`], every collapse held
//!    within a budget of the scan (twice the tolerance to start: the patches are fitted to the scan
//!    itself, so the coarse mesh may stray further than they may). More triangles than the most
//!    patches allow: every budget scaled up and the reduction taken further from where it stopped
//!    ([`crate::reduce::Kept::loosened`]), so the tolerance is given up evenly and the scan itself
//!    is reduced once a round.
//! 5. **Rounds** ([`wrap`]): the patches measured against the scan; where a scan point is farther
//!    than the tolerance, the budget of the scan points within two rings of it is halved and steps
//!    1–4 run again from the scan, up to [`ROUNDS`] times, the best kept (d0's rounds, driven by
//!    the patches rather than by the coarse mesh).
//! 2. **Layout**: every coarse triangle becomes three quads (a corner, the two edge midpoints
//!    beside it and the middle), so neighbouring quads share whole sides and no side ends on
//!    another's middle.
//! 3. **Sides**: each quad side is one cubic Bézier, its ends on the scan, its two inner control
//!    points fitted by least squares to the scan's points under seven places along it. A side is
//!    fitted once and used by both its quads.
//! 4. **Patches**: each quad is one bicubic Bézier with its twelve border points from its sides; the
//!    four inner points are fitted by least squares to the scan's points under an 8 × 8 grid of
//!    places, held lightly to the Coons patch of the sides where the scan says little, and the
//!    places moved to their feet once more.
//!
//! A place's "point under" is the nearest point of the scan, taken along the coarse face's normal
//! only (the place keeps where it is across the face, so no corner or place can pass another and
//! fold a patch); it counts only when that point's triangle faces within about 72° of the coarse
//! triangle (cos 0.3, as d0's), so a thin wall's far side is never taken. Continuity across sides is position only (G0); tangency is a later step.

use cad_geom::det::DetMath as _;
use std::collections::HashMap;

use solidcore_record::Vec3;
use solidcraft_geom::bspline::NurbsSurface;
use solidcraft_geom::compare::{TriangleTree, closest_on_triangle};
use solidcraft_geom::prelude::*;

use crate::{Scan, par, reduce, welded};

#[cfg(feature = "solidcore")]
use solidcraft_kernel::services::surface as kernel_surface;

/// The kernel stub build (`cargo xtask kernel-stub`) has no regularity check: the kernel cannot
/// say, so every net counts as sound, as when the kernel's budget runs out.
#[cfg(not(feature = "solidcore"))]
mod kernel_surface {
    use solidcore_record::brep::Surface;
    const WHY: &str = "the regularity check needs the solidcore kernel";
    pub fn regular_within(_surfaces: &[Surface], _budget: usize) -> Result<Vec<bool>, &'static str> {
        Err(WHY)
    }
    pub fn regular_to_radius_within(_surfaces: &[Surface], _radii: &[f64], _budget: usize) -> Result<Vec<bool>, &'static str> {
        Err(WHY)
    }
}

/// Rounds of reduction at most (d0's: 7).
pub const ROUNDS: usize = 7;
/// The first budget as a multiple of the tolerance: the patches are fitted to the scan, not to the
/// coarse mesh, so it may stray further than they may (d0 starts at four); the rounds fix the rest.
const START: f64 = 2.0;
/// Reductions tried to fit within the most patches, and how near the cap a fit may stop. A try
/// goes on from an earlier try's mesh, not from the scan, so a dozen cost little (five, when each
/// reduced the scan again, was what could be afforded; going on from a mesh, the tries close in
/// on the cap from the side over it a step at a time and five could stop just short).
const FIT_TRIES: usize = 12;
const NEAR_CAP: f64 = 0.85;
/// A try over the cap whose budgets are [`STALL_SCALE`] times an earlier one's or more, and that
/// still lays this share of its patches or more, shows no budget will bring the scan under the
/// cap: something the budgets do not reach holds it (each hole in a scan keeps a ring of triangles
/// round it, whatever the tolerance: a 4 m scan of 1,219 holes stopped at 30,665 patches under
/// budgets of metres, for a cap of 12,000). The earlier try is then kept, over the cap, if it
/// lays no more than [`MOST_HELD`] patches: reduced to the cap unheld, that scan lay 65 mm off
/// itself in slivers that took a quarter of an hour to mesh.
const STALL: f64 = 0.9;
const STALL_SCALE: f64 = 2.0;
/// The most patches a wrap held over its cap may have (the most a wrap may be asked for).
pub const MOST_HELD: usize = 60_000;
/// A coarse face below this shape ([`shape`]: about a 12° smallest angle) and longer than [`LONG`]
/// tolerances is a needle to mend: its patches would be too thin for any tessellation to follow (a
/// 24 × 0.7 mm face made a patch that needed more than 20,000 nodes on one edge).
const NEEDLE: f64 = 0.35;
/// Two triangles pair into a quad only when they bend by less than this (30°), and every corner
/// of the quad lies between this angle (15°) and 180° less it.
const PAIR_BEND: f64 = std::f64::consts::FRAC_PI_6;
const PAIR_CORNER: f64 = 0.2618;
/// And every corner of the four quads a pair is cut into lies between this (10°) and 180° less it.
const SUB_CORNER: f64 = 0.1745;
/// How much looser than the tolerance the last tidy pass, of poor faces only, may be.
const POOR_SLACK: f64 = 3.0;
/// Two fitted sides leaving a patch corner closer than this (8°) are made straight there.
const SHARP_CORNER: f64 = 0.1396;
/// A coarse face whose smallest angle is below this is poor: its patches' corners are too sharp
/// for the kernel's check (a 4° corner left edges off their faces); 10°.
const MIN_ANGLE: f64 = 0.1745;
/// A degenerate face is a cap when its angle at its middle point is above this.
const CAP_ANGLE: f64 = 2.6; // ≈ 149°
/// Below this shape a face counts as degenerate: its normal says nothing.
const DEGENERATE: f64 = 0.1;
/// Two faces are flipped across their edge only when they bend by less than this (cos 20°).
const FLAT: f64 = 0.94;
/// Rounds of flips and splits.
const TIDY_ROUNDS: usize = 6;
/// Passes of relaxation at the end, the share of the way to the neighbours' middle each moves, and
/// the bend that makes an edge a crease (its points stay): cos 30°.
const RELAX_ROUNDS: usize = 8;
const RELAX_STEP: f64 = 0.5;
const CREASE: f64 = 0.866;

/// A budget's factor round a sample that is too far.
const TIGHTEN: f64 = 0.5;
/// Rings of scan points tightened round a sample that is too far.
const RINGS: usize = 2;
/// Scan points measured at most each round (spread evenly over the scan's points).
const SAMPLES: usize = 200_000;
/// A point under a place counts when its triangle faces the coarse triangle this much (cos).
const FACING: f64 = 0.3;
/// Places along a side whose points under it the side is fitted to.
const SIDE_PLACES: usize = 7;
/// Places across a patch, each way.
const PATCH_PLACES: usize = 8;
/// How much the Coons patch holds the inner points, as a share of the places' weight.
const HOLD: f64 = 0.02;

/// What a wrap aims for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// How far the patches may be from the scan (mm).
    pub tolerance: f64,
    /// The share of the scan's samples to be within it, both ways, for the coarse mesh (0..1).
    pub share: f64,
    /// The most patches (three a coarse triangle); a coarse mesh that needs more stops short.
    pub max_patches: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { tolerance: 0.2, share: 0.99, max_patches: 12_000 }
    }
}

/// Why a wrap gives no patches.
#[derive(Clone, Debug, PartialEq)]
pub enum WrapError {
    /// The scan has no triangles, or the settings are out of range.
    Input(&'static str),
    /// The scan could not be reduced at all.
    Reduce,
    /// Every round's coarse mesh had a side of more than two faces, which no patch network can be
    /// sewn along: where the first such side lies.
    Sides(Vec3),
    /// The watch over the work asked it to stop (the app's Cancel, `control.cancel`).
    Cancelled,
}

/// [`WrapError::Cancelled`] once the watch over this thread asks the wrap to stop: asked between
/// its steps, each round and each try, as its reductions ask it every few hundred collapses
/// ([`reduce::reduce_watched`]).
fn go_on() -> Result<(), WrapError> {
    if solidcraft_kernel::watch::cancelled() { Err(WrapError::Cancelled) } else { Ok(()) }
}

/// A reduction of the wrap's, or [`WrapError::Cancelled`] where Cancel stopped it.
fn finished(r: reduce::Reduced) -> Result<reduce::Reduced, WrapError> {
    if r.stopped == reduce::Stopped::Cancelled { Err(WrapError::Cancelled) } else { Ok(r) }
}

impl std::fmt::Display for WrapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WrapError::Input(why) => write!(f, "{why}"),
            WrapError::Reduce => write!(f, "the scan could not be reduced"),
            WrapError::Cancelled => write!(f, "cancelled"),
            WrapError::Sides(at) => write!(
                f,
                "the coarse mesh joined the two sides of a wall thinner than the tolerance near ({:.3}, {:.3}, {:.3}): a smaller tolerance keeps them apart",
                at.x, at.y, at.z
            ),
        }
    }
}

/// Distances of one direction of a measurement.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spread {
    pub samples: usize,
    /// Share within the tolerance.
    pub within: f64,
    pub p99: f64,
    pub max: f64,
}

/// The coarse mesh the patches were laid on, and how the rounds went.
#[derive(Clone, Debug, PartialEq)]
pub struct Coarse {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    pub rounds: usize,
    /// The patches met the share within the tolerance, nothing beyond three tolerances.
    pub met: bool,
    /// The most patches bounded the wrap: the budgets were widened (or, at worst, the scan reduced
    /// unheld) to stay within the cap, so the tolerance was given up where it had to be.
    pub capped: bool,
    /// The patches its round's budgets would have laid with no cap (more than the cap when
    /// `capped`): about what the tolerance asks for.
    pub wanted: usize,
    /// Coarse triangles whose patches still have a corner outside the fair corners ([`unfair`])
    /// after [`fair_corners`]: none where it could mend them all within the tolerance.
    pub unfair: usize,
    /// Reductions of the scan made over all the rounds: one a round, and one more for each try at
    /// fitting within the most patches (a try goes on from an earlier one's mesh, so it costs far
    /// less than the round's first).
    pub reductions: usize,
    /// Holes of the coarse mesh closed because they were smaller than its triangles (a capped
    /// wrap's: [`evened`]).
    pub holes_closed: usize,
}

impl Coarse {
    /// Coarse triangles (three patches each).
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }
}

/// A wrap: its patches and how far they are from the scan.
#[derive(Clone, Debug)]
pub struct Wrap {
    pub faces: Vec<NurbsSurface>,
    pub coarse: Coarse,
    /// Scan points to the patches (each patch drawn as a 6 × 6 grid of triangles).
    pub scan_to_patches: Spread,
    /// The scan points farthest from the patches, farthest first (at most [`WORST`]).
    pub worst: Vec<(Vec3, f64)>,
}

/// Places reported as the worst.
pub const WORST: usize = 8;

fn spread(d: &[f64], weight: &[f64], tolerance: f64) -> Spread {
    let n = d.len();
    let w = |k: usize| weight.get(k).copied().filter(|x| x.is_finite() && *x > 0.0).unwrap_or(0.0);
    let total: f64 = (0..n).map(w).sum();
    if n == 0 || !(total > 0.0) {
        return Spread { samples: n, within: 1.0, p99: 0.0, max: 0.0 };
    }
    let within = (0..n).filter(|&k| d[k] <= tolerance).map(w).sum::<f64>() / total;
    let max = d.iter().copied().fold(0.0, f64::max);
    // The distance below which 99 % of the area lies.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&x, &y| d[x].total_cmp(&d[y]));
    let mut acc = 0.0;
    let p99 = order.iter().find(|&&k| {
        acc += w(k);
        acc >= 0.99 * total
    });
    Spread { samples: n, within, p99: p99.map_or(max, |&k| d[k]), max }
}

/// Every `step`-th index below `n`, so at most `most` of them.
fn evenly(n: usize, most: usize) -> Vec<usize> {
    let step = n.div_ceil(most.max(1)).max(1);
    (0..n).step_by(step).collect()
}

/// The scan reduced once, every collapse held within `budget` (per scan point); when that leaves
/// more than `cap` patches, every budget is scaled up by the factor the first count says (the
/// tolerance given up evenly, not where an unheld reduction happens to cut) and corrected up to
/// [`FIT_TRIES`] times; only then is it reduced to the cap unheld. The bool says whether the cap
/// bounded it, the first number by how much the budgets were scaled, the second how many patches
/// the budgets as given would have laid, the third how many reductions were made (the scan's own,
/// and one for each try taken further from it).
fn reduce_once(scan: &Scan, tree: &TriangleTree, budget: &[f64], cap: usize) -> Result<(reduce::Reduced, bool, f64, usize, usize), WrapError> {
    let _span = solidcraft_profile::span("scan", "wrap: reduce_once");
    let held = reduce::Settings { target: 4, max_error: 0.0, keep_rim: true };
    let mut reductions = 1;
    // Patches it would lay: three to a triangle, four to each pair laid as one quad (a little
    // margin, as the tidy pass may pair a few triangles differently).
    let count = |r: &reduce::Reduced| patches_laid(&r.positions, &r.triangles);
    let (first, kept) = reduce::reduce_held_kept(scan, held, budget, tree).ok_or(WrapError::Reduce)?;
    let first = finished(first)?;
    let wanted = count(&first);
    if wanted <= cap {
        return Ok((first, false, 1.0, wanted, reductions));
    }
    // The scan itself is reduced once. Every try below has looser budgets than the tightest try
    // still over the cap, so it goes on from that try's mesh ([`reduce::Kept::loosened`]): the
    // further collapses only. Reduced from the scan each time, a capped wrap of the water pump
    // spent ten minutes and more here on one thread, most of its time.
    let mut tightest = (1.0, kept);
    // Triangles fall about as 1 / scale (a held edge grows as √budget across a curved face): start
    // at the scale that estimate gives, keeping the largest result that fits. How fast they fall
    // depends on the scan (as 1 / scale² on a finely bumped blob, where correcting by 1 / scale
    // swung between 590 and 5,800 patches for a cap of 2,000 and kept 590), so once two tries lie
    // either side of the cap the next is where the line through them in log-log meets it. Two or
    // three tries where doubling took up to a dozen.
    let aim = (NEAR_CAP * 0.5 + 0.5) * cap as f64;
    let mut scale = (count(&first) as f64 / cap as f64) * 1.05;
    let mut best: Option<(f64, reduce::Reduced)> = None;
    // The nearest tries under and over the cap: (scale, patches).
    let (mut under, mut over): (Option<(f64, usize)>, Option<(f64, usize)>) = (None, Some((1.0, wanted)));
    // The last try over the cap, and the try kept when the next one showed the count had stopped
    // falling ([`STALL`]).
    let mut before: Option<(f64, usize, reduce::Reduced)> = None;
    let mut stalled: Option<(f64, reduce::Reduced)> = None;
    for _ in 0..FIT_TRIES {
        reductions += 1;
        let (r, state) = tightest.1.loosened(scale / tightest.0);
        let r = finished(r)?;
        let n = count(&r);
        if n > cap && under.is_none() {
            match before.take() {
                Some((s0, n0, r0)) if scale >= STALL_SCALE * s0 && n as f64 >= STALL * n0 as f64 => {
                    stalled = Some((s0, r0));
                    break;
                }
                _ => before = Some((scale, n, r.clone())),
            }
        }
        if n <= cap {
            let better = best.as_ref().is_none_or(|(_, b)| r.triangles.len() > b.triangles.len());
            if better {
                best = Some((scale, r));
            }
            if n as f64 >= NEAR_CAP * cap as f64 {
                break;
            }
            if under.is_none_or(|(s, _)| scale < s) {
                under = Some((scale, n));
            }
        } else if over.is_none_or(|(s, _)| scale > s) {
            over = Some((scale, n));
            tightest = (scale, state);
        }
        scale = match (under, over) {
            (Some((s1, n1)), Some((s2, n2))) if n1 > 0 && n2 > n1 && s1 > s2 => {
                let (l1, l2) = (s1.det_ln(), s2.det_ln());
                let (m1, m2) = ((n1 as f64).det_ln(), (n2 as f64).det_ln());
                let at_aim = l1 + (aim.det_ln() - m1) * (l2 - l1) / (m2 - m1);
                // Kept inside the bracket, so it closes in even where the line is a poor guess.
                at_aim.det_exp().clamp(s2 + 0.05 * (s1 - s2), s1 - 0.05 * (s1 - s2))
            }
            // One side only: by the 1 / scale law, bounded so one wrong guess cannot run away.
            _ => scale * (n.max(1) as f64 / aim).clamp(0.25, 4.0),
        };
    }
    match best {
        Some((k, r)) => Ok((r, true, k, wanted, reductions)),
        None => match stalled {
            Some((k, r)) if count(&r) <= MOST_HELD.max(cap) => Ok((r, true, k, wanted, reductions)),
            _ => {
                let to_cap = reduce::Settings { target: (cap / 3).max(4), max_error: 0.0, keep_rim: false };
                Ok((finished(reduce::reduce_watched(scan, to_cap).ok_or(WrapError::Reduce)?)?, true, scale, wanted, reductions + 1))
            }
        },
    }
}

/// About how many patches the layout lays on a coarse mesh: three to a triangle, four to each pair
/// laid as one quad (a little margin, as the tidy pass may pair a few triangles differently).
/// A triangle is a sliver with an angle under this (20°), and a capped mesh is made even when
/// this share of its triangles are.
const SLIVER: f64 = 0.349;
const SLIVERS: f64 = 0.25;
/// Tries at making a capped mesh even with as many patches as it had.
const EVEN_TRIES: usize = 4;
/// Rounds of splitting, collapsing, flipping and relaxing in each.
const EVEN_ROUNDS: usize = 6;

/// A capped coarse mesh that is mostly slivers made fit to lay patches on, with about as many
/// patches as it would have laid: its holes no wider than a side of its triangles (were they all alike) closed
/// ([`even::close_small_holes`]) and its triangles made even ([`even::even`]). How many holes
/// were closed; `None` where the mesh is left as it is. Cancel stops it between its tries.
///
/// A reduction cut to the most patches keeps what costs most to lose, so on a scan of many small
/// holes and features it is rings of slivers round the holes and crumples round the features
/// (of the own scan's 12,273 triangles 84 % touched a rim, 1,117 of its 1,219 rims had four
/// vertices or fewer, and 47 % had an angle under 20°). Patches laid on those curl and fold, and
/// the mesher cannot follow them. Even triangles of the same number, with the holes the
/// triangles cannot go round closed: 66 % of that scan within the tolerance, not 58; half the
/// patches that turn past a right angle.
fn evened(r: &mut reduce::Reduced, under: &Under) -> Result<Option<usize>, WrapError> {
    let _span = solidcraft_profile::span("scan", "wrap: evened");
    let had = patches_laid(&r.positions, &r.triangles);
    // Only a reduction that is mostly slivers: one of well-shaped triangles lays the scan as
    // well as its number allows (a closed blob's, 6 to 12 % of them slivers, held 99.5 % of it
    // and evened 99.47), and its sizes follow the scan's detail more closely than even ones do.
    let corners = |t: &[u32; 3]| Some([*r.positions.get(t[0] as usize)?, *r.positions.get(t[1] as usize)?, *r.positions.get(t[2] as usize)?]);
    let slivers = r.triangles.iter().filter(|t| corners(t).is_none_or(|c| smallest_angle(c) < SLIVER)).count();
    if (slivers as f64) < SLIVERS * r.triangles.len() as f64 {
        return Ok(None);
    }
    let whole: f64 = r
        .triangles
        .iter()
        .filter_map(|t| Some([*r.positions.get(t[0] as usize)?, *r.positions.get(t[1] as usize)?, *r.positions.get(t[2] as usize)?]))
        .map(|[a, b, c]| (b - a).cross(c - a).len() / 2.0)
        .sum();
    if r.triangles.is_empty() || !(whole > 0.0) {
        return Ok(None);
    }
    // The side of the triangles were they all alike and equal-sided.
    let side = (whole / r.triangles.len() as f64 * 4.0 / 3f64.sqrt()).sqrt();
    let closed = crate::even::close_small_holes(&mut r.positions, &mut r.triangles, side);
    let nearest = |p: Vec3| {
        let (_, t) = under.tree.nearest(p)?;
        let [a, b, c] = under.scan.corners(t as usize)?;
        Some(((b - a).cross(c - a).normalized()?, closest_on_triangle(p, a, b, c)))
    };
    let project = |p: Vec3, n: Vec3| nearest(p).filter(|(m, _)| m.dot(n) >= FACING).map(|(_, q)| q);
    let facing = |p: Vec3| nearest(p).map(|(m, _)| m);
    let (positions, triangles) = (r.positions.clone(), r.triangles.clone());
    let mut most = r.triangles.len();
    for _ in 0..EVEN_TRIES {
        go_on()?;
        (r.positions, r.triangles) = (positions.clone(), triangles.clone());
        crate::even::even(&mut r.positions, &mut r.triangles, 0.0, most, EVEN_ROUNDS, &project, &facing);
        let laid = patches_laid(&r.positions, &r.triangles);
        // Within a fourteenth under what it had: near enough.
        if laid <= had && laid * 14 >= had * 13 {
            break;
        }
        most = ((most as f64) * (had as f64) * 0.97 / (laid.max(1) as f64)) as usize;
    }
    Ok(Some(closed))
}

fn patches_laid(positions: &[Vec3], triangles: &[[u32; 3]]) -> usize {
    let paired = pairs(positions, triangles).iter().filter(|p| p.is_some()).count();
    (3 * triangles.len()).saturating_sub(paired) + triangles.len() / 32
}

/// Each welded point's neighbours (by its representative).
fn rings(scan: &Scan, rep: &[u32]) -> Vec<Vec<u32>> {
    let mut r = vec![Vec::new(); scan.positions.len()];
    for t in scan.triangles {
        let t = t.map(|v| rep.get(v as usize).copied().unwrap_or(v));
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if let (Some(ra), true) = (r.get_mut(a as usize), (b as usize) < scan.positions.len()) {
                ra.push(b);
            }
            if let (Some(rb), true) = (r.get_mut(b as usize), (a as usize) < scan.positions.len()) {
                rb.push(a);
            }
        }
    }
    r
}

/// Halves the budget of `seed` and the points within [`RINGS`] rings of it, once a round; every scan
/// point welded to a tightened one gets its budget too (the reducer takes the least of them).
fn tighten(seed: usize, rep: &[u32], rings: &[Vec<u32>], budget: &mut [f64], mark: &mut [usize], round: usize) {
    let start = rep.get(seed).map_or(seed, |&r| r as usize);
    let mut frontier = vec![start];
    for _ in 0..=RINGS {
        let mut next = Vec::new();
        for &v in &frontier {
            let Some(m) = mark.get_mut(v) else { continue };
            if *m == round {
                continue;
            }
            *m = round;
            if let Some(b) = budget.get_mut(v) {
                *b *= TIGHTEN;
            }
            if let Some(r) = rings.get(v) {
                next.extend(r.iter().map(|&x| x as usize));
            }
        }
        frontier = next;
    }
}

/// The scan as something to project places onto, facing-aware.
struct Under<'a> {
    scan: &'a Scan<'a>,
    tree: TriangleTree,
}

impl Under<'_> {
    /// Where `p` meets the scan along `facing`: its height taken from the nearest point of the
    /// scan whose triangle faces `facing` (cos ≥ [`FACING`]).
    fn under(&self, p: Vec3, facing: Vec3) -> Option<Vec3> {
        let (_, t) = self.tree.nearest(p)?;
        let [a, b, c] = self.scan.corners(t as usize)?;
        let n = (b - a).cross(c - a);
        let len = n.len();
        if !(len > 0.0) || (n / len).dot(facing) < FACING {
            return None;
        }
        let q = closest_on_triangle(p, a, b, c);
        // Along `facing` only: the place keeps where it is across the coarse face and takes the
        // scan's height. A sideways move as large as the tolerance would reorder the corners and
        // places of a thin face and fold its patches.
        Some(p + facing * (q - p).dot(facing))
    }
}

impl Under<'_> {
    /// The normal of the scan's triangle nearest `p`.
    fn normal(&self, p: Vec3) -> Option<Vec3> {
        let (_, t) = self.tree.nearest(p)?;
        let [a, b, c] = self.scan.corners(t as usize)?;
        (b - a).cross(c - a).normalized()
    }
}

fn bern(t: f64) -> [f64; 4] {
    let s = 1.0 - t;
    [s * s * s, 3.0 * t * s * s, 3.0 * t * t * s, t * t * t]
}

/// A cubic Bézier side from `a` to `b`: the two inner points fitted to the points under places
/// along the chord; the thirds of the chord where too few are found.
fn side(under: &Under, a: Vec3, b: Vec3, facing: Vec3) -> [Vec3; 4] {
    let (mut m11, mut m12, mut m22) = (0.0, 0.0, 0.0);
    let (mut r1, mut r2) = (Vec3::ZERO, Vec3::ZERO);
    let mut found = 0;
    for k in 1..=SIDE_PLACES {
        let t = k as f64 / (SIDE_PLACES + 1) as f64;
        let Some(q) = under.under(a + (b - a) * t, facing) else { continue };
        let w = bern(t);
        let rest = q - a * w[0] - b * w[3];
        m11 += w[1] * w[1];
        m12 += w[1] * w[2];
        m22 += w[2] * w[2];
        r1 += rest * w[1];
        r2 += rest * w[2];
        found += 1;
    }
    let thirds = [a + (b - a) / 3.0, a + (b - a) * (2.0 / 3.0)];
    let det = m11 * m22 - m12 * m12;
    if found < 3 || !(det.abs() > 1e-12) {
        return [a, thirds[0], thirds[1], b];
    }
    let p1 = (r1 * m22 - r2 * m12) / det;
    let p2 = (r2 * m11 - r1 * m12) / det;
    if !(p1.is_finite() && p2.is_finite()) || !in_order(a, p1, p2, b) {
        return [a, thirds[0], thirds[1], b];
    }
    [a, p1, p2, b]
}

/// Do the inner control points lie in order along the chord, well between its ends, and not far
/// off it? A side fitted to points that bunch at one end can otherwise turn back on itself (a
/// cusp), which no tessellation of the face can follow.
fn in_order(a: Vec3, p1: Vec3, p2: Vec3, b: Vec3) -> bool {
    let d = b - a;
    let l2 = d.dot(d);
    if !(l2 > 0.0) {
        return false;
    }
    let (s1, s2) = ((p1 - a).dot(d) / l2, (p2 - a).dot(d) / l2);
    let off = |p: Vec3, s: f64| (p - (a + d * s)).len();
    let reach = l2.sqrt();
    0.05 < s1 && s1 < s2 && s2 < 0.95 && off(p1, s1) <= reach && off(p2, s2) <= reach
}

/// The Coons patch of four cubic sides, as a 4 × 4 net (u fastest): `bottom` (v = 0) and `top`
/// (v = 1) run along u, `left` (u = 0) and `right` (u = 1) along v.
fn coons(bottom: &[Vec3; 4], top: &[Vec3; 4], left: &[Vec3; 4], right: &[Vec3; 4]) -> [Vec3; 16] {
    let mut net = [Vec3::ZERO; 16];
    for j in 0..4 {
        for i in 0..4 {
            let (u, v) = (i as f64 / 3.0, j as f64 / 3.0);
            let ruled_v = bottom[i] * (1.0 - v) + top[i] * v;
            let ruled_u = left[j] * (1.0 - u) + right[j] * u;
            let corners = bottom[0] * ((1.0 - u) * (1.0 - v)) + bottom[3] * (u * (1.0 - v)) + top[0] * ((1.0 - u) * v) + top[3] * (u * v);
            net[j * 4 + i] = ruled_v + ruled_u - corners;
        }
    }
    net
}

fn eval(net: &[Vec3; 16], u: f64, v: f64) -> Vec3 {
    let (bu, bv) = (bern(u), bern(v));
    let mut p = Vec3::ZERO;
    for j in 0..4 {
        for i in 0..4 {
            p += net[j * 4 + i] * (bu[i] * bv[j]);
        }
    }
    p
}

/// The four inner points (net indices 5, 6, 9, 10) fitted to the points under a grid of places,
/// held lightly to their starting places; twice, the places moved to their feet in between.
fn fit_inner(under: &Under, net: &mut [Vec3; 16], facing: Vec3) {
    const INNER: [usize; 4] = [5, 6, 9, 10];
    for _ in 0..2 {
        let mut m = [[0.0f64; 4]; 4];
        let mut r = [Vec3::ZERO; 4];
        let mut found = 0;
        for a in 0..PATCH_PLACES {
            for b in 0..PATCH_PLACES {
                let (u, v) = ((a as f64 + 0.5) / PATCH_PLACES as f64, (b as f64 + 0.5) / PATCH_PLACES as f64);
                let Some(q) = under.under(eval(net, u, v), facing) else { continue };
                let (bu, bv) = (bern(u), bern(v));
                let w: [f64; 16] = std::array::from_fn(|k| bu[k % 4] * bv[k / 4]);
                let mut rest = q;
                for k in 0..16 {
                    if !INNER.contains(&k) {
                        rest -= net[k] * w[k];
                    }
                }
                for (x, &kx) in INNER.iter().enumerate() {
                    for (y, &ky) in INNER.iter().enumerate() {
                        m[x][y] += w[kx] * w[ky];
                    }
                    r[x] += rest * w[kx];
                }
                found += 1;
            }
        }
        if found < 4 {
            return;
        }
        let hold = HOLD * found as f64 / 16.0;
        for (x, &k) in INNER.iter().enumerate() {
            m[x][x] += hold;
            r[x] += net[k] * hold;
        }
        let Some(sol) = solve4(m, r) else { return };
        if sol.iter().all(|p| p.is_finite()) {
            for (x, &k) in INNER.iter().enumerate() {
                net[k] = sol[x];
            }
        }
    }
}

/// `m x = r` for a symmetric positive definite 4 × 4 `m` (three right-hand sides at once). Indices
/// read as the textbook Cholesky does.
#[allow(clippy::needless_range_loop)]
fn solve4(mut m: [[f64; 4]; 4], r: [Vec3; 4]) -> Option<[Vec3; 4]> {
    for j in 0..4 {
        let mut d = m[j][j];
        for k in 0..j {
            d -= m[j][k] * m[j][k];
        }
        if !(d > 1e-300) {
            return None;
        }
        let d = d.sqrt();
        m[j][j] = d;
        for i in j + 1..4 {
            let mut s = m[i][j];
            for k in 0..j {
                s -= m[i][k] * m[j][k];
            }
            m[i][j] = s / d;
        }
    }
    let mut y = [Vec3::ZERO; 4];
    for i in 0..4 {
        let mut s = r[i];
        for k in 0..i {
            s -= y[k] * m[i][k];
        }
        y[i] = s / m[i][i];
    }
    let mut x = [Vec3::ZERO; 4];
    for i in (0..4).rev() {
        let mut s = y[i];
        for k in i + 1..4 {
            s -= x[k] * m[k][i];
        }
        x[i] = s / m[i][i];
    }
    Some(x)
}

/// The patches laid on a coarse mesh and fitted to the scan, in an order that keeps neighbours
/// together (the coarse triangles walked breadth first, three patches each), so a run of them is
/// one connected piece.
/// Bicubic nets (u fastest) as the patches' surfaces.
fn surfaces(nets: &[[Vec3; 16]]) -> Vec<NurbsSurface> {
    let _span = solidcraft_profile::span("scan", "wrap: surfaces");
    let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    nets.iter().filter_map(|net| NurbsSurface::new([3, 3], [knots.clone(), knots.clone()], net, &[1.0; 16]).ok()).collect()
}

/// The layout's quads (four layout points each, and the way the quad faces) and each one's net,
/// its sides fitted one by one and then its inner points.
fn layout(under: &Under, positions: &[Vec3], triangles: &[[u32; 3]], tolerance: f64) -> (Vec<([u32; 4], Vec3)>, Vec<[Vec3; 16]>) {
    let _span = solidcraft_profile::span("scan", "wrap: layout");
    let cp = positions;
    // Layout points: the coarse corners, then each edge's midpoint, then each triangle's middle.
    let mut points: Vec<Vec3> = cp.to_vec();
    let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
    let mut quads: Vec<([u32; 4], Vec3)> = Vec::with_capacity(triangles.len() * 3);
    let partner = pairs(cp, triangles);
    for t in walked(triangles) {
        let Some(&[a, b, c]) = triangles.get(t) else { continue };
        if [a, b, c].iter().any(|&v| v as usize >= cp.len()) {
            continue;
        }
        let (pa, pb, pc) = (cp[a as usize], cp[b as usize], cp[c as usize]);
        let n = (pb - pa).cross(pc - pa);
        let len = n.len();
        if !(len > 0.0) {
            continue;
        }
        let mut m = |x: u32, y: u32| -> u32 {
            *mid.entry((x.min(y), x.max(y))).or_insert_with(|| {
                points.push((cp[x as usize] + cp[y as usize]) / 2.0);
                (points.len() - 1) as u32
            })
        };
        match partner.get(t).copied().flatten() {
            // The second of a pair: laid with the first.
            Some((u, _)) if u < t => {}
            // A pair: the quad a d b c round their shared side a b, cut in four at its middle.
            Some((u, [qa, qd, qb, qc])) => {
                let Some(other) = triangles.get(u) else { continue };
                let n2 = (cp[other[1] as usize] - cp[other[0] as usize]).cross(cp[other[2] as usize] - cp[other[0] as usize]);
                let sum = n / len + n2 / n2.len().max(1e-300);
                let facing = sum / sum.len().max(1e-300);
                let corners = [qa, qd, qb, qc];
                let (m0, m1, m2, m3) = (m(qa, qd), m(qd, qb), m(qb, qc), m(qc, qa));
                points.push(corners.iter().fold(Vec3::ZERO, |acc, &v| acc + cp[v as usize]) / 4.0);
                let centre = (points.len() - 1) as u32;
                quads.push(([qa, m0, centre, m3], facing));
                quads.push(([qd, m1, centre, m0], facing));
                quads.push(([qb, m2, centre, m1], facing));
                quads.push(([qc, m3, centre, m2], facing));
            }
            None => {
                let facing = n / len;
                let (mab, mbc, mca) = (m(a, b), m(b, c), m(c, a));
                points.push(inner_point(pa, pb, pc));
                let ct = (points.len() - 1) as u32;
                quads.push(([a, mab, ct, mca], facing));
                quads.push(([b, mbc, ct, mab], facing));
                quads.push(([c, mca, ct, mbc], facing));
            }
        }
    }
    // Every layout point onto the scan, facing the first quad that uses it.
    let mut facing_of = vec![Vec3::ZERO; points.len()];
    for (q, f) in &quads {
        for &p in q {
            if facing_of[p as usize] == Vec3::ZERO {
                facing_of[p as usize] = *f;
            }
        }
    }
    // How far each point may move onto the scan: a share of the shortest side of the quads under
    // [`PLACE_SMALL`] tolerances it is a corner of ([`PLACE_SHARE`]); a larger quad's points move
    // onto the scan as they are placed.
    let mut reach = vec![f64::INFINITY; points.len()];
    for (q, _) in &quads {
        let shortest = (0..4).map(|s| points[q[s] as usize].dist(points[q[(s + 1) % 4] as usize])).fold(f64::INFINITY, f64::min);
        if shortest >= PLACE_SMALL * tolerance {
            continue;
        }
        for &p in q {
            reach[p as usize] = reach[p as usize].min(PLACE_SHARE * shortest);
        }
    }
    let mut placed: Vec<Vec3> = par::map(points.len(), |k| placed_within(points[k], under.under(points[k], facing_of[k]), reach[k]));
    // Each side once, from its lower point to its higher one.
    let mut sides: HashMap<(u32, u32), Vec3> = HashMap::new();
    for (q, f) in &quads {
        for s in 0..4 {
            let (x, y) = (q[s], q[(s + 1) % 4]);
            sides.entry((x.min(y), x.max(y))).or_insert(*f);
        }
    }
    let keys: Vec<(u32, u32)> = sides.keys().copied().collect();
    let curves: Vec<[Vec3; 4]> = par::map(keys.len(), |k| {
        let (x, y) = keys[k];
        side(under, placed[x as usize], placed[y as usize], sides.get(&(x, y)).copied().unwrap_or(Vec3::Z))
    });
    let mut curve: HashMap<(u32, u32), [Vec3; 4]> = keys.into_iter().zip(curves).collect();
    straighten_sharp_corners(&mut curve, &quads, &placed);
    // Every patch regular: its normal never vanishes, so it does not fold over itself (a folded
    // patch is no surface a face can lie on, and the tessellator refines one without end). As
    // the kernel certifies it, from the cheapest mend to the dearest:
    // - a fitted net that folds is laid as the Coons net of its sides (its own inner points);
    // - a Coons net that folds has its curved sides made straight (sides are shared: both patches
    //   on one see the same, and both are laid again);
    // - a patch that still folds lies on a layout quad that is not convex, its inner point (its
    //   triangle's or pair's alone) placed past a side: that point goes back to where the
    //   layout put it, inside the triangle, and its patches are laid again.
    let mut nets: Vec<[Vec3; 16]> = vec![[Vec3::ZERO; 16]; quads.len()];
    let mut todo: Vec<usize> = (0..quads.len()).collect();
    for round in 0..=MEND_ROUNDS {
        let laid: Vec<([Vec3; 16], [Vec3; 16])> = par::map(todo.len(), |i| lay(under, &quads[todo[i]], &curve, &placed));
        let fitted: Vec<[Vec3; 16]> = laid.iter().map(|(fitted, _)| *fitted).collect();
        let fitted_ok = regular_nets(&fitted);
        let coons_wanted: Vec<usize> = (0..todo.len()).filter(|&i| !fitted_ok[i]).collect();
        let coons_nets: Vec<[Vec3; 16]> = coons_wanted.iter().map(|&i| laid[i].1).collect();
        let coons_ok = regular_nets(&coons_nets);
        let mut folded: Vec<usize> = Vec::new();
        for (i, (fitted, _)) in laid.iter().enumerate() {
            nets[todo[i]] = *fitted;
        }
        for (k, &i) in coons_wanted.iter().enumerate() {
            nets[todo[i]] = laid[i].1;
            if !coons_ok[k] {
                folded.push(todo[i]);
            }
        }
        if folded.is_empty() || round == MEND_ROUNDS {
            break;
        }
        // Sides first; once a folded patch's sides are all straight, its inner point.
        let mut moved: std::collections::HashSet<u32> = std::collections::HashSet::new();
        let mut changed: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();
        for &k in &folded {
            let q = quads[k].0;
            let mut curved = false;
            for s in 0..4 {
                let key = (q[s].min(q[(s + 1) % 4]), q[s].max(q[(s + 1) % 4]));
                let (a, b) = (placed[key.0 as usize], placed[key.1 as usize]);
                let line = [a, a + (b - a) / 3.0, a + (b - a) * (2.0 / 3.0), b];
                if curve.get(&key).is_some_and(|c| *c != line) {
                    curve.insert(key, line);
                    changed.insert(key);
                    curved = true;
                }
            }
            if !curved && placed.get(q[2] as usize).is_some_and(|p| Some(p) != points.get(q[2] as usize)) {
                moved.insert(q[2]);
            }
        }
        for &v in &moved {
            if let (Some(p), Some(&at)) = (placed.get_mut(v as usize), points.get(v as usize)) {
                *p = at;
            }
            // Its patches' sides to it run from points that have not moved: laid straight again.
            for (q, _) in &quads {
                if q[2] == v {
                    for key in [(q[1].min(q[2]), q[1].max(q[2])), (q[2].min(q[3]), q[2].max(q[3]))] {
                        let (a, b) = (placed[key.0 as usize], placed[key.1 as usize]);
                        curve.insert(key, [a, a + (b - a) / 3.0, a + (b - a) * (2.0 / 3.0), b]);
                        changed.insert(key);
                    }
                }
            }
        }
        if changed.is_empty() {
            break;
        }
        todo = (0..quads.len())
            .filter(|&k| {
                let q = quads[k].0;
                (0..4).any(|s| changed.contains(&(q[s].min(q[(s + 1) % 4]), q[s].max(q[(s + 1) % 4]))))
            })
            .collect();
    }
    (quads, nets)
}

/// A layout point of a quad shorter than [`PLACE_SMALL`] tolerances moves onto the scan by at most
/// this share of the quad's shortest side ([`placed_within`]). Held for every quad, the points
/// near any smallish quad were held off the scan and a water pump's wrap lost 3.6 points within
/// the tolerance (2026-12-12).
const PLACE_SHARE: f64 = 0.25;
const PLACE_SMALL: f64 = 2.0;

/// `p` moved toward its place on the scan `on` by at most `reach`. Placing a point moves it by as
/// much as the coarse mesh lies off the scan, the tolerance; on a triangle smaller than that the
/// points cross, and the patch laid on them folds (a water pump's sliver, 0.3 mm across: a patch
/// whose corners faced opposite ways, refused by the kernel's check, 2026-12-12). Held to a share
/// of its own patches' size, no point crosses another; a triangle that small is within the
/// tolerance of the scan where it lies.
fn placed_within(p: Vec3, on: Option<Vec3>, reach: f64) -> Vec3 {
    let Some(q) = on else { return p };
    let d = (q - p).len();
    if d <= reach || !(d > 0.0) { q } else { p + (q - p) * (reach / d) }
}

/// A piece of the coarse mesh this many tolerances across or less is a speck ([`without_specks`]).
const SPECK_TOLERANCES: f64 = 5.0;

/// `triangles` without the pieces (joined through their sides, not their corners alone) whose box
/// is no more than `size` across, when a larger piece is left. A speck can touch the part at one
/// corner (a water pump's two did): joined through corners it is the part's, and the sew then
/// parts it off there as a shell of its own.
fn without_specks(positions: &[Vec3], triangles: &mut Vec<[u32; 3]>, size: f64) {
    let n = triangles.len();
    let mut sets = crate::UnionFind::new(n);
    let mut by_side: HashMap<(u32, u32), usize> = HashMap::new();
    for (t, tri) in triangles.iter().enumerate() {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            match by_side.entry((a.min(b), a.max(b))) {
                std::collections::hash_map::Entry::Occupied(o) => sets.join(*o.get(), t),
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(t);
                }
            }
        }
    }
    // Each piece's box: least x, y, z then most.
    let mut boxes: HashMap<usize, [f64; 6]> = HashMap::new();
    for (t, tri) in triangles.iter().enumerate() {
        let b = boxes.entry(sets.find(t)).or_insert([
            f64::INFINITY,
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ]);
        for &v in tri {
            if let Some(&p) = positions.get(v as usize) {
                for (i, c) in [p.x, p.y, p.z].into_iter().enumerate() {
                    b[i] = b[i].min(c);
                    b[i + 3] = b[i + 3].max(c);
                }
            }
        }
    }
    let speck = |b: &[f64; 6]| Vec3::new(b[3] - b[0], b[4] - b[1], b[5] - b[2]).len() <= size;
    if boxes.values().all(speck) {
        return;
    }
    let roots: Vec<usize> = (0..n).map(|t| sets.find(t)).collect();
    let mut t = 0;
    triangles.retain(|_| {
        let keep = boxes.get(&roots[t]).is_none_or(|b| !speck(b));
        t += 1;
        keep
    });
}

/// Rounds of the network fit ([`refit`]): each solves every point of the network at once, then
/// moves each scan point's place on its patch to its foot there (Hoschek's parameter correction,
/// as [`crate::net_fit`] makes for one net).
const REFIT_ROUNDS: usize = 3;
/// The bending of each net (its second differences and twice its twist, the discrete thin plate
/// energy, as [`crate::net_fit`] weighs it) against the scan, as a share of the mean weight the
/// scan gives one point.
const REFIT_BEND: f64 = 0.002;
/// How lightly every point is held where it was, against the same mean weight: enough that a
/// point no scan point sees has an answer, too little to move a fit.
const REFIT_HOLD: f64 = 1e-6;
/// A net the fit folds has its bending made this many times stiffer and the network solved again,
/// up to [`STIFFER_TRIES`] times; one that still folds has its four inner points (its own alone)
/// laid as the Coons net of its sides.
const STIFFER: f64 = 3.0;
const STIFFER_TRIES: usize = 8;
/// Conjugate gradient steps at most, and the residual (against the right-hand side) it stops at.
const CG_STEPS: usize = 400;
const CG_TOLERANCE: f64 = 1e-10;
/// A scan point whose foot is held at a patch's side is no data for that patch when its offset
/// from there leans more than this from the surface's normal (a cosine: 60°): its foot lies past
/// the side.
const ALONG_SIDE: f64 = 0.5;
/// A scan point farther than this many tolerances from the patches is no data for them (a speck,
/// or the scan's far side across a gap).
const REFIT_REACH: f64 = 10.0;

/// The 16 network points of each quad's net (u fastest), each shared point once: the corners by
/// their layout point, a side's two inner points by the side (in order from its lower layout point
/// to its higher one, whichever way a quad runs along it), the four inner points by the quad. And
/// how many points there are.
fn network_ids(quads: &[([u32; 4], Vec3)]) -> (Vec<[usize; 16]>, usize) {
    let mut corner: HashMap<u32, usize> = HashMap::new();
    let mut side: HashMap<(u32, u32), [usize; 2]> = HashMap::new();
    let mut next = 0usize;
    let mut fresh = || {
        next += 1;
        next - 1
    };
    let mut out = Vec::with_capacity(quads.len());
    for (q, _) in quads {
        let mut ids = [0usize; 16];
        for (k, &slot) in [0usize, 3, 15, 12].iter().enumerate() {
            ids[slot] = *corner.entry(q[k]).or_insert_with(&mut fresh);
        }
        // Each side's net slots from its first point to its second: bottom q0 → q1, right q1 → q2,
        // top q3 → q2, left q0 → q3.
        for (x, y, slots) in [(q[0], q[1], [1usize, 2]), (q[1], q[2], [7, 11]), (q[3], q[2], [13, 14]), (q[0], q[3], [4, 8])] {
            let pair = *side.entry((x.min(y), x.max(y))).or_insert_with(|| [fresh(), fresh()]);
            let (a, b) = if x < y { (pair[0], pair[1]) } else { (pair[1], pair[0]) };
            ids[slots[0]] = a;
            ids[slots[1]] = b;
        }
        for slot in [5, 6, 9, 10] {
            ids[slot] = fresh();
        }
        out.push(ids);
    }
    (out, next)
}

/// A bicubic net's point, and its derivatives along u and v, at (u, v).
fn eval_d(net: &[Vec3; 16], u: f64, v: f64) -> (Vec3, Vec3, Vec3) {
    let d = |t: f64| {
        let s = 1.0 - t;
        [-3.0 * s * s, 3.0 * s * s - 6.0 * t * s, 6.0 * t * s - 3.0 * t * t, 3.0 * t * t]
    };
    let (bu, bv, du, dv) = (bern(u), bern(v), d(u), d(v));
    let (mut p, mut pu, mut pv) = (Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
    for j in 0..4 {
        for i in 0..4 {
            let c = net[j * 4 + i];
            p += c * (bu[i] * bv[j]);
            pu += c * (du[i] * bv[j]);
            pv += c * (bu[i] * dv[j]);
        }
    }
    (p, pu, pv)
}

/// Each scan point of `sampled` on the patch nearest it, and its place there moved to its foot:
/// (patch, u, v, point). Points farther than `reach` from every patch are left out.
fn feet(scan: &Scan, nets: &[[Vec3; 16]], sampled: &[usize], reach: f64) -> Vec<(usize, f64, f64, Vec3)> {
    let _span = solidcraft_profile::span("scan", "wrap: feet");
    const G: usize = 6;
    let mut positions = Vec::with_capacity(nets.len() * (G + 1) * (G + 1));
    let mut triangles = Vec::with_capacity(nets.len() * G * G * 2);
    for net in nets {
        let base = positions.len() as u32;
        for j in 0..=G {
            for i in 0..=G {
                positions.push(eval(net, i as f64 / G as f64, j as f64 / G as f64));
            }
        }
        let at = |i: usize, j: usize| base + (j * (G + 1) + i) as u32;
        for j in 0..G {
            for i in 0..G {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
    }
    let tree = TriangleTree::of(&positions, &triangles);
    let found: Vec<Option<(usize, f64, f64, Vec3)>> = par::map(sampled.len(), |k| {
        let p = *scan.positions.get(*sampled.get(k)?)?;
        let (d, t) = tree.nearest(p)?;
        if !(d <= reach) {
            return None;
        }
        let t = t as usize;
        let patch = t / (2 * G * G);
        let net = nets.get(patch)?;
        let cell = (t % (2 * G * G)) / 2;
        let (i, j) = (cell % G, cell / G);
        let (mut u, mut v) = ((i as f64 + 0.5) / G as f64, (j as f64 + 0.5) / G as f64);
        for _ in 0..4 {
            let (s, su, sv) = eval_d(net, u, v);
            let r = p - s;
            let (a, b, c) = (su.dot(su), su.dot(sv), sv.dot(sv));
            let det = a * c - b * b;
            if !(det.abs() > 1e-18) {
                break;
            }
            let (ru, rv) = (r.dot(su), r.dot(sv));
            let (du, dv) = ((c * ru - b * rv) / det, (a * rv - b * ru) / det);
            if !(du.is_finite() && dv.is_finite()) {
                break;
            }
            u = (u + du).clamp(0.0, 1.0);
            v = (v + dv).clamp(0.0, 1.0);
        }
        // A point whose foot was held at the patch's side, its offset mostly along the surface,
        // has its foot past that side, on the patch beside it: here it would pull the side's
        // points along the surface (the hook a side curls into), so it is no data for this round.
        if u == 0.0 || u == 1.0 || v == 0.0 || v == 1.0 {
            let (s, su, sv) = eval_d(net, u, v);
            let r = p - s;
            let n = su.cross(sv);
            let (rl, nl) = (r.len(), n.len());
            if rl > 0.0 && nl > 0.0 && r.dot(n).abs() < ALONG_SIDE * rl * nl {
                return None;
            }
        }
        Some((patch, u, v, p))
    });
    found.into_iter().flatten().collect()
}

/// The network's points for `data` (patch, u, v, scan point): least squares, each net's bending
/// weighed [`REFIT_BEND`] times its `stiff`, every point held [`REFIT_HOLD`] to `start`; solved by
/// conjugate gradients from `from`, the three coordinates at once (they share one matrix), each
/// step preconditioned by the matrix's diagonal. `None` when the answer is not finite.
#[allow(clippy::too_many_arguments)]
fn solve_network(
    data: &[(usize, f64, f64, Vec3)],
    ids: &[[usize; 16]],
    count: usize,
    start: &[Vec3],
    from: &[Vec3],
    bend: &[(Vec<(usize, f64)>, f64, usize)],
    stiff: &[f64],
    aspect: &[[f64; 3]],
) -> Option<Vec<Vec3>> {
    let _span = solidcraft_profile::span("scan", "wrap: solve_network");
    let n = ids.len();
    let mut blocks = vec![[[0.0f64; 16]; 16]; n];
    let mut rhs = vec![[Vec3::ZERO; 16]; n];
    for &(patch, u, v, p) in data {
        let (bu, bv) = (bern(u), bern(v));
        let w: [f64; 16] = std::array::from_fn(|k| bu[k % 4] * bv[k / 4]);
        let (Some(block), Some(r)) = (blocks.get_mut(patch), rhs.get_mut(patch)) else { continue };
        for a in 0..16 {
            for b in 0..16 {
                block[a][b] += w[a] * w[b];
            }
            r[a] += p * w[a];
        }
    }
    let mean = blocks.iter().map(|b| (0..16).map(|k| b[k][k]).sum::<f64>()).sum::<f64>() / (16 * n.max(1)) as f64;
    if !(mean > 0.0) {
        return None;
    }
    let hold = REFIT_HOLD * mean;
    for ((block, s), shape) in blocks.iter_mut().zip(stiff).zip(aspect) {
        let lambda = REFIT_BEND * mean * s;
        for (row, w, kind) in bend {
            let w = w * shape.get(*kind).copied().unwrap_or(1.0);
            for &(a, wa) in row {
                for &(b, wb) in row {
                    block[a][b] += lambda * w * wa * wb;
                }
            }
        }
    }
    let mut b = vec![Vec3::ZERO; count];
    let mut diag = vec![hold; count];
    for ((block, r), id) in blocks.iter().zip(&rhs).zip(ids) {
        for k in 0..16 {
            b[id[k]] += r[k];
            diag[id[k]] += block[k][k];
        }
    }
    for (bi, si) in b.iter_mut().zip(start) {
        *bi += *si * hold;
    }
    let apply = |v: &[Vec3]| -> Vec<Vec3> {
        let mut out: Vec<Vec3> = v.iter().map(|p| *p * hold).collect();
        for (block, id) in blocks.iter().zip(ids) {
            let local: [Vec3; 16] = std::array::from_fn(|k| v[id[k]]);
            for a in 0..16 {
                let mut sum = Vec3::ZERO;
                for c in 0..16 {
                    sum += local[c] * block[a][c];
                }
                out[id[a]] += sum;
            }
        }
        out
    };
    let dot =
        |a: &[Vec3], b: &[Vec3]| -> [f64; 3] { a.iter().zip(b).fold([0.0; 3], |s, (p, q)| [s[0] + p.x * q.x, s[1] + p.y * q.y, s[2] + p.z * q.z]) };
    let precondition = |r: &[Vec3]| -> Vec<Vec3> { r.iter().zip(&diag).map(|(ri, d)| *ri / *d).collect() };
    let mut x = from.to_vec();
    let ax = apply(&x);
    let mut r: Vec<Vec3> = b.iter().zip(&ax).map(|(bi, ai)| *bi - *ai).collect();
    let mut z = precondition(&r);
    let mut dir = z.clone();
    let mut rz = dot(&r, &z);
    let scale = dot(&b, &b).map(|v| v.max(1e-300));
    for _ in 0..CG_STEPS {
        let ad = apply(&dir);
        let dad = dot(&dir, &ad);
        let alpha = [0, 1, 2].map(|k| if dad[k] > 0.0 { rz[k] / dad[k] } else { 0.0 });
        for i in 0..count {
            x[i] += Vec3::new(dir[i].x * alpha[0], dir[i].y * alpha[1], dir[i].z * alpha[2]);
            r[i] -= Vec3::new(ad[i].x * alpha[0], ad[i].y * alpha[1], ad[i].z * alpha[2]);
        }
        let rr = dot(&r, &r);
        if (0..3).all(|k| rr[k] <= CG_TOLERANCE * scale[k]) {
            break;
        }
        z = precondition(&r);
        let rz_next = dot(&r, &z);
        let beta = [0, 1, 2].map(|k| if rz[k] > 0.0 { rz_next[k] / rz[k] } else { 0.0 });
        for i in 0..count {
            dir[i] = Vec3::new(z[i].x + beta[0] * dir[i].x, z[i].y + beta[1] * dir[i].y, z[i].z + beta[2] * dir[i].z);
        }
        rz = rz_next;
    }
    x.iter().all(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite()).then_some(x)
}

/// The whole network fitted to the scan at once: every point shared by the patches that share it
/// (a corner, a side's inner points), so a side is fitted by the scan either side of it, not by a
/// line of places along it; the corners free, not pinned to the scan's nearest point; each scan
/// point at its foot on its patch (rounds of parameter correction); each net held smooth by its
/// bending. `None` when it cannot be solved. Laid from `nets` (as [`layout`] fitted them), which it
/// starts from and is held lightly to.
/// Cancel stops it between its rounds.
fn refit(
    scan: &Scan,
    quads: &[([u32; 4], Vec3)],
    nets: &[[Vec3; 16]],
    sampled: &[usize],
    tolerance: f64,
) -> Result<Option<Vec<[Vec3; 16]>>, WrapError> {
    let mut cancelled = false;
    let fitted = refit_rounds(scan, quads, nets, sampled, tolerance, &mut cancelled);
    if cancelled { Err(WrapError::Cancelled) } else { Ok(fitted) }
}

/// [`refit`], `cancelled` set where Cancel stopped it.
fn refit_rounds(
    scan: &Scan,
    quads: &[([u32; 4], Vec3)],
    nets: &[[Vec3; 16]],
    sampled: &[usize],
    tolerance: f64,
    cancelled: &mut bool,
) -> Option<Vec<[Vec3; 16]>> {
    let _span = solidcraft_profile::span("scan", "wrap: refit");
    let mut answers = NetAnswers::default();
    if quads.len() != nets.len() || nets.is_empty() {
        return None;
    }
    let (ids, count) = network_ids(quads);
    // Where every point starts: its first patch's.
    let mut x = vec![Vec3::ZERO; count];
    let mut set = vec![false; count];
    for (net, id) in nets.iter().zip(&ids) {
        for k in 0..16 {
            if !set[id[k]] {
                x[id[k]] = net[k];
                set[id[k]] = true;
            }
        }
    }
    let start = x.clone();
    let mut current: Vec<[Vec3; 16]> = nets.to_vec();
    // The bending's rows on a 4 × 4 net: second differences along u and v, and the twist twice.
    // Each row tagged by what it bends: 0 along u, 1 along v, 2 the twist.
    let mut bend: Vec<(Vec<(usize, f64)>, f64, usize)> = Vec::new();
    for j in 0..4 {
        for i in 1..3 {
            bend.push((vec![(j * 4 + i - 1, 1.0), (j * 4 + i, -2.0), (j * 4 + i + 1, 1.0)], 1.0, 0));
            bend.push((vec![((i - 1) * 4 + j, 1.0), (i * 4 + j, -2.0), ((i + 1) * 4 + j, 1.0)], 1.0, 1));
        }
    }
    for j in 0..3 {
        for i in 0..3 {
            bend.push((vec![(j * 4 + i, 1.0), (j * 4 + i + 1, -1.0), ((j + 1) * 4 + i, -1.0), ((j + 1) * 4 + i + 1, 1.0)], 2.0, 2));
        }
    }
    let aspect: Vec<[f64; 3]> = nets.iter().map(bend_shape).collect();
    let mut stiff = vec![1.0f64; nets.len()];
    let mut data = Vec::new();
    for round in 0..REFIT_ROUNDS + STIFFER_TRIES {
        if go_on().is_err() {
            *cancelled = true;
            return None;
        }
        if round < REFIT_ROUNDS {
            data = feet(scan, &current, sampled, REFIT_REACH * tolerance);
        } else {
            // The places are kept; the nets that fold or that the kernel's check would refuse, and
            // those round them, are made stiffer.
            let folded: Vec<usize> = sound_nets_known(&current, &mut answers).iter().enumerate().filter(|(_, ok)| !**ok).map(|(k, _)| k).collect();
            if folded.is_empty() {
                break;
            }
            for k in folded {
                if let Some(s) = stiff.get_mut(k) {
                    *s *= STIFFER;
                }
            }
        }
        if data.is_empty() {
            return None;
        }
        x = solve_network(&data, &ids, count, &start, &x, &bend, &stiff, &aspect)?;
        current = ids.iter().map(|id| std::array::from_fn(|k| x[id[k]])).collect();
    }
    // A net that still folds: first its own inner points laid as the Coons net of its sides; then
    // its sides made straight (they are shared: the nets beside them are checked again).
    let mut laid_coons = vec![false; nets.len()];
    for _ in 0..=MEND_ROUNDS {
        let folded: Vec<usize> = sound_nets_known(&current, &mut answers).iter().enumerate().filter(|(_, ok)| !**ok).map(|(k, _)| k).collect();
        if folded.is_empty() {
            return Some(current);
        }
        for k in folded {
            let (Some(id), Some(net)) = (ids.get(k), current.get(k)) else { continue };
            if !laid_coons[k] {
                let row = |a: usize| [net[a], net[a + 1], net[a + 2], net[a + 3]];
                let col = |a: usize| [net[a], net[a + 4], net[a + 8], net[a + 12]];
                let coons_net = coons(&row(0), &row(12), &col(0), &col(3));
                for slot in [5, 6, 9, 10] {
                    x[id[slot]] = coons_net[slot];
                }
                laid_coons[k] = true;
            } else {
                for (a, b, inner) in [(0usize, 3usize, [1usize, 2]), (3, 15, [7, 11]), (12, 15, [13, 14]), (0, 12, [4, 8])] {
                    let (pa, pb) = (net[a], net[b]);
                    x[id[inner[0]]] = pa + (pb - pa) / 3.0;
                    x[id[inner[1]]] = pa + (pb - pa) * (2.0 / 3.0);
                }
                laid_coons[k] = false;
            }
        }
        current = ids.iter().map(|id| std::array::from_fn(|k| x[id[k]])).collect();
    }
    // A net that folds even so is laid as it was before the fit, its sides with it: the nets
    // beside it share them and are checked again. The few that will not fit do not cost the rest
    // their fit (two of a wrap's 30,853 folded still, and all of it was laid unfitted).
    let mut before: Vec<usize> = Vec::new();
    for _ in 0..UNFIT_ROUNDS {
        let folded: Vec<usize> = sound_nets_known(&current, &mut answers).iter().enumerate().filter(|(_, ok)| !**ok).map(|(k, _)| k).collect();
        if folded.is_empty() {
            return Some(current);
        }
        // The same nets as last round: they are as they were laid, and no better for it.
        if folded == before {
            break;
        }
        before.clone_from(&folded);
        for k in folded {
            let Some(id) = ids.get(k) else { continue };
            for &point in id {
                x[point] = start[point];
            }
        }
        current = ids.iter().map(|id| std::array::from_fn(|k| x[id[k]])).collect();
    }
    // A net laid as before the fit that is still not sound (a layout's inner row doubling back on
    // a patch 0.06 mm across, a water pump's wrap, 2026-12-10) has its own four inner points laid
    // as the Coons net of its sides: no neighbour shares them.
    for (k, ok) in sound_nets_known(&current, &mut answers).into_iter().enumerate() {
        let (false, Some(id), Some(net)) = (ok, ids.get(k), current.get(k)) else { continue };
        let row = |a: usize| [net[a], net[a + 1], net[a + 2], net[a + 3]];
        let col = |a: usize| [net[a], net[a + 4], net[a + 8], net[a + 12]];
        let coons_net = coons(&row(0), &row(12), &col(0), &col(3));
        for slot in [5, 6, 9, 10] {
            x[id[slot]] = coons_net[slot];
        }
    }
    current = ids.iter().map(|id| std::array::from_fn(|k| x[id[k]])).collect();
    regular_nets_known(&current, &mut answers).iter().all(|ok| *ok).then_some(current)
}

/// The most a net's bending along one direction is weighed against a square net's ([`bend_shape`]).
const SHAPE_MOST: f64 = 100.0;

/// How a net's bending along u, along v and its twist are weighed against a square net's: the thin
/// plate's energy in lengths, not in control points. Its rows along u, `lu` long, and columns along
/// v, `lv` long, bend at `S_uu / lu²` over an area `lu · lv`, so a second difference along u is
/// weighed `lv / lu³` and along v `lu / lv³`, the twist `1 / (lu · lv)`; each times `lu · lv`, a
/// square net's own scale, so a square net is weighed as before at any size: `(lv / lu)²`,
/// `(lu / lv)²`, 1. A long thin net (11.5 by 1.2 mm on a rim's wrap) then bends along its short
/// sides about 90 times as stiffly as a square one, where a uniform weight let a short side hook
/// almost for nothing. Held within [`SHAPE_MOST`] either way.
fn bend_shape(net: &[Vec3; 16]) -> [f64; 3] {
    let lu = 0.5 * ((net[3] - net[0]).len() + (net[15] - net[12]).len());
    let lv = 0.5 * ((net[12] - net[0]).len() + (net[15] - net[3]).len());
    if !(lu > 0.0 && lv > 0.0) {
        return [1.0; 3];
    }
    let r = (lv / lu).clamp(1.0 / SHAPE_MOST.sqrt(), SHAPE_MOST.sqrt());
    [r * r, 1.0 / (r * r), 1.0]
}

/// Rounds of laying a net that still folds, and then those beside it that fold for it, as before the fit.
const UNFIT_ROUNDS: usize = 12;

/// Rounds of mending folded patches: their sides, then their inner points, with room to spare.
const MEND_ROUNDS: usize = 4;

/// The quad `q` laid as a patch: its fitted net, and the Coons net of its sides alone.
fn lay(under: &Under, q: &([u32; 4], Vec3), curve: &HashMap<(u32, u32), [Vec3; 4]>, placed: &[Vec3]) -> ([Vec3; 16], [Vec3; 16]) {
    let at = |v: u32| placed.get(v as usize).copied().unwrap_or(Vec3::ZERO);
    let along = |x: u32, y: u32| -> [Vec3; 4] {
        match curve.get(&(x.min(y), x.max(y))) {
            Some(c) if x < y => *c,
            Some(c) => [c[3], c[2], c[1], c[0]],
            None => {
                let (a, b) = (at(x), at(y));
                [a, a + (b - a) / 3.0, a + (b - a) * (2.0 / 3.0), b]
            }
        }
    };
    let ([q0, q1, q2, q3], facing) = *q;
    let (bottom, top, left, right) = (along(q0, q1), along(q3, q2), along(q0, q3), along(q1, q2));
    let start = coons(&bottom, &top, &left, &right);
    let mut net = start;
    fit_inner(under, &mut net, facing);
    (net, start)
}

/// The most subdivided pieces the kernel examines to certify one patch regular here: past it
/// the patch is mended as one that folds (its normal comes that near vanishing). A patch that
/// folds took the kernel's whole budget, 20,000, about a second each.
const REGULAR_BUDGET: usize = 1_000;

/// Whether each net (u fastest) is a regular patch, as the kernel certifies it within
/// [`REGULAR_BUDGET`] (`solidcraft_kernel::services::surface::regular_within`), in batches across the
/// threads. Where the kernel cannot say, a net counts as regular: sewing asks again with the
/// kernel's whole budget, and refuses a folded patch by name.
fn regular_nets(nets: &[[Vec3; 16]]) -> Vec<bool> {
    let _span = solidcraft_profile::span("scan", "wrap: regular_nets");
    in_groups(nets, |part| {
        let surfaces: Vec<solidcore_record::brep::Surface> = part.iter().map(bicubic_record).collect();
        kernel_surface::regular_within(&surfaces, REGULAR_BUDGET)
    })
}

/// Two successive steps of a net's row or column of control points double back when they lean
/// more than this against each other (a cosine: 160°). The kernel's check refuses a net as
/// doubling back on itself past about 170° (of a wrap's 48,480 nets the twelve it refused were
/// the twelve past 170°, and no other); the margin is the fit's.
const BACK: f64 = -0.94;
/// A net's corner is flat when its two sides there lean within this of one line (a cosine: 2°,
/// of the angle or of what is left of a straight one). The kernel's check refuses one within half
/// a degree.
const FLAT_CORNER: f64 = 0.99939;

/// Whether a net is one the kernel's validity check takes, by the two tests a fitted net fails:
/// no row or column of its control points doubles back ([`BACK`]), and no corner is flat
/// ([`FLAT_CORNER`]).
fn checks_out(net: &[Vec3; 16]) -> bool {
    let lines = (0..4).flat_map(|k| [[4 * k, 4 * k + 1, 4 * k + 2, 4 * k + 3], [k, k + 4, k + 8, k + 12]]);
    for line in lines {
        let steps: Vec<Option<Vec3>> = line.windows(2).map(|w| (net[w[1]] - net[w[0]]).normalized()).collect();
        if steps.windows(2).any(|w| matches!((w[0], w[1]), (Some(a), Some(b)) if a.dot(b) < BACK)) {
            return false;
        }
    }
    // Each corner with the control points next to it along its two sides.
    [(0, 1, 4), (3, 2, 7), (12, 13, 8), (15, 14, 11)].into_iter().all(|(corner, along, up)| {
        match ((net[along] - net[corner]).normalized(), (net[up] - net[corner]).normalized()) {
            (Some(a), Some(b)) => a.dot(b).abs() < FLAT_CORNER,
            _ => false,
        }
    })
}

/// A patch curls when it bends tighter than this share of its shortest side (corner to corner)
/// anywhere. A fitted bicubic has no reason to bend a thousand times tighter than its own size;
/// one the network fit hooks does: a rim wrap's patch whose 1.18 mm side turned back on itself
/// at radius 0.0001 mm (0.00009 of the side) failed the kernel's check, which measures an edge
/// against its surface and lands on the hook's other leaf. Of the other 79 patches round it the
/// tightest bent at 0.0085 of its side; the bound sits between them, ten times from each.
const CURL: f64 = 1e-3;

/// Whether each net (u fastest) is regular and does not curl ([`CURL`]): its offsets by
/// [`CURL`] times its shortest side regular too, as the kernel certifies it within
/// [`REGULAR_BUDGET`] (`solidcraft_kernel::services::surface::regular_to_radius_within`), in
/// batches across the threads. Where the kernel cannot say, a net counts as sound, as in
/// [`regular_nets`].
fn uncurled_nets(nets: &[[Vec3; 16]]) -> Vec<bool> {
    let _span = solidcraft_profile::span("scan", "wrap: uncurled_nets");
    in_groups(nets, |part| {
        let surfaces: Vec<solidcore_record::brep::Surface> = part.iter().map(bicubic_record).collect();
        let radii: Vec<f64> = part
            .iter()
            .map(|n| CURL * [(0, 3), (3, 15), (15, 12), (12, 0)].iter().map(|&(a, b)| (n[b] - n[a]).len()).fold(f64::INFINITY, f64::min))
            .collect();
        kernel_surface::regular_to_radius_within(&surfaces, &radii, REGULAR_BUDGET)
    })
}

/// Nets asked about in groups of [`NET_GROUP`]: where the kernel cannot say for one net of a
/// group, every net of the group counts as sound (sewing asks again with the kernel's whole
/// budget). Each group is asked in chunks of [`NET_CHUNK`] side by side, so the threads stay busy
/// to the end (a group of 256 as one task left half of them idle at the tail of each of a fit's
/// 46 asks, 2026-12-13); a net's answer is its own, so the answers are those of a group asked
/// whole.
fn in_groups<E>(nets: &[[Vec3; 16]], ask: impl Fn(&[[Vec3; 16]]) -> Result<Vec<bool>, E> + Sync + Send) -> Vec<bool> {
    let chunks = nets.len().div_ceil(NET_CHUNK);
    let answers: Vec<Option<Vec<bool>>> = par::map(chunks, |c| {
        let part = nets.get(c * NET_CHUNK..((c + 1) * NET_CHUNK).min(nets.len())).unwrap_or_default();
        ask(part).ok().filter(|a| a.len() == part.len())
    });
    let per_group = NET_GROUP / NET_CHUNK;
    let mut out = Vec::with_capacity(nets.len());
    for (g, group) in answers.chunks(per_group).enumerate() {
        let len = nets.len().min((g + 1) * NET_GROUP) - g * NET_GROUP;
        if group.iter().all(Option::is_some) {
            out.extend(group.iter().flatten().flatten().copied());
        } else {
            out.extend(std::iter::repeat_n(true, len));
        }
    }
    out
}

/// See [`in_groups`].
const NET_GROUP: usize = 256;
const NET_CHUNK: usize = 32;

/// Whether each net is one the fit keeps as it is: regular and not curled ([`uncurled_nets`]),
/// and taken by the kernel's check ([`checks_out`]).
#[cfg(test)]
fn sound_nets(nets: &[[Vec3; 16]]) -> Vec<bool> {
    sound_nets_known(nets, &mut NetAnswers::default())
}

/// The kernel's answers for nets already asked about, by each net's control points bit for bit:
/// a fit's rounds ask again of every net while only those it moved have changed (a water pump's
/// refit asked 48 times of 12,000 nets, 74 s, 2026-12-13). A net's answer is its own (the kernel
/// examines each within its own budget), so the answers are those asked afresh.
#[derive(Default)]
struct NetAnswers {
    regular: HashMap<[u64; 48], bool>,
    uncurled: HashMap<[u64; 48], bool>,
}

fn net_key(net: &[Vec3; 16]) -> [u64; 48] {
    std::array::from_fn(|i| {
        let p = net[i / 3];
        [p.x, p.y, p.z][i % 3].to_bits()
    })
}

/// `ask` of the nets not yet in `known` (each once, in their order), then every net's answer.
fn known_answers(nets: &[[Vec3; 16]], known: &mut HashMap<[u64; 48], bool>, ask: impl Fn(&[[Vec3; 16]]) -> Vec<bool>) -> Vec<bool> {
    let keys: Vec<[u64; 48]> = nets.iter().map(net_key).collect();
    let mut fresh: Vec<usize> = Vec::new();
    let mut seen: std::collections::HashSet<[u64; 48]> = std::collections::HashSet::new();
    for (k, key) in keys.iter().enumerate() {
        if !known.contains_key(key) && seen.insert(*key) {
            fresh.push(k);
        }
    }
    if !fresh.is_empty() {
        let asked: Vec<[Vec3; 16]> = fresh.iter().map(|&k| nets[k]).collect();
        for (&k, answer) in fresh.iter().zip(ask(&asked)) {
            known.insert(keys[k], answer);
        }
    }
    keys.iter().map(|key| known.get(key).copied().unwrap_or(true)).collect()
}

/// [`regular_nets`], asking only of nets not asked about before.
fn regular_nets_known(nets: &[[Vec3; 16]], answers: &mut NetAnswers) -> Vec<bool> {
    known_answers(nets, &mut answers.regular, regular_nets)
}

/// [`sound_nets`], asking only of nets not asked about before.
fn sound_nets_known(nets: &[[Vec3; 16]], answers: &mut NetAnswers) -> Vec<bool> {
    known_answers(nets, &mut answers.uncurled, uncurled_nets).into_iter().zip(nets).map(|(sound, net)| sound && checks_out(net)).collect()
}

/// A bicubic net (u fastest) as the record's surface: one Bézier patch on [0, 1]².
fn bicubic_record(net: &[Vec3; 16]) -> solidcore_record::brep::Surface {
    let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let points: Vec<Vec<[f64; 3]>> = (0..4).map(|i| (0..4).map(|j| net[j * 4 + i]).map(|p| [p.x, p.y, p.z]).collect()).collect();
    solidcore_record::brep::Surface::Spline { u_knots: knots.clone(), v_knots: knots, points }
}

/// Where two fitted sides leave a patch corner at under [`SHARP_CORNER`] and under half the angle
/// of their straight chords (each side's end tangent swung toward the other, as where a side
/// crosses a crease), both sides are made straight: the corner keeps its chords' angle, which the
/// mesher can fill. The sides are shared, so both patches on each side see the same curve.
fn straighten_sharp_corners(curve: &mut HashMap<(u32, u32), [Vec3; 4]>, quads: &[([u32; 4], Vec3)], placed: &[Vec3]) {
    let _span = solidcraft_profile::span("scan", "wrap: straighten_sharp_corners");
    let at = |v: u32| placed.get(v as usize).copied().unwrap_or(Vec3::ZERO);
    let angle = |u: Vec3, v: Vec3| {
        let l = u.len() * v.len();
        if l > 0.0 { (u.dot(v) / l).clamp(-1.0, 1.0).det_acos() } else { 0.0 }
    };
    // The side from `x` to `y` as stored, its first leg from `x`.
    let leg = |curve: &HashMap<(u32, u32), [Vec3; 4]>, x: u32, y: u32| {
        curve.get(&(x.min(y), x.max(y))).map(|c| if x < y { c[1] - c[0] } else { c[2] - c[3] })
    };
    let mut straight: Vec<(u32, u32)> = Vec::new();
    for (q, _) in quads {
        for s in 0..4 {
            let (o, next, prev) = (q[s], q[(s + 1) % 4], q[(s + 3) % 4]);
            let (Some(t1), Some(t2)) = (leg(curve, o, next), leg(curve, o, prev)) else { continue };
            let tangent = angle(t1, t2);
            let chord = angle(at(next) - at(o), at(prev) - at(o));
            if tangent < SHARP_CORNER && tangent < 0.5 * chord {
                straight.push((o.min(next), o.max(next)));
                straight.push((o.min(prev), o.max(prev)));
            }
        }
    }
    for key in straight {
        let (a, b) = (at(key.0), at(key.1));
        curve.insert(key, [a, a + (b - a) / 3.0, a + (b - a) * (2.0 / 3.0), b]);
    }
}

/// A triangle's shape: 4√3 × its area over the sum of its sides' squares, 1 for an equilateral
/// triangle, falling to 0 as it becomes a needle or a sliver.
fn shape(t: [Vec3; 3]) -> f64 {
    let area2 = (t[1] - t[0]).cross(t[2] - t[0]).len();
    let sides = (t[1] - t[0]).dot(t[1] - t[0]) + (t[2] - t[1]).dot(t[2] - t[1]) + (t[0] - t[2]).dot(t[0] - t[2]);
    if sides > 0.0 { 2.0 * 3f64.sqrt() * area2 / sides } else { 0.0 }
}

fn unit_normal(t: [Vec3; 3]) -> Option<Vec3> {
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let len = n.len();
    (len > 0.0).then(|| n / len)
}

/// Edges of the mesh: each side (lower point first) with the faces on it.
fn edge_faces(triangles: &[[u32; 3]]) -> HashMap<(u32, u32), Vec<usize>> {
    let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (t, tri) in triangles.iter().enumerate() {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            by_edge.entry((a.min(b), a.max(b))).or_default().push(t);
        }
    }
    by_edge
}

/// The coarse mesh mended of long needles, which no patch should be laid on: edges flipped where
/// the two faces are nearly flat to each other, the new edge on the scan and the smallest angle
/// grows (a CAD export's fans of long thin faces become fair triangles of the same points); then
/// the longest side of each long needle left split at a point of the scan (a thin strip such as a
/// rounded rim gets points along it). Rounds until nothing changes.
fn tidy(positions: &mut [Vec3], triangles: &mut Vec<[u32; 3]>, under: &Under, tolerance: f64, poor_only: bool) {
    let _span = solidcraft_profile::span("scan", "wrap: tidy");
    let poor = |c: [Vec3; 3]| shape(c) < DEGENERATE || smallest_angle(c) < MIN_ANGLE;
    let on_scan = |p: Vec3| under.tree.nearest(p).is_some_and(|(d, _)| d <= tolerance);
    let corners = |positions: &[Vec3], t: [u32; 3]| t.map(|i| positions.get(i as usize).copied().unwrap_or(Vec3::ZERO));
    // The pass of poor faces only is cheap and a fan of needles (on a flat face) mends a flip at a
    // time: more rounds.
    let rounds = if poor_only { 4 * TIDY_ROUNDS } else { TIDY_ROUNDS };
    for _ in 0..rounds {
        let mut changed = false;
        // Flips, one per face per pass.
        let by_edge = edge_faces(triangles);
        let mut touched = vec![false; triangles.len()];
        // The sides the flips of this pass made: `by_edge` is the mesh before the pass, so two
        // flips across different sides that make the same new side (two pairs with the same two
        // opposite points, as across a wall thinner than the tolerance) would leave it four faces.
        let mut made: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();
        let mut keys: Vec<(u32, u32)> = by_edge.keys().copied().collect();
        keys.sort_unstable();
        for (a, b) in keys {
            let Some(faces) = by_edge.get(&(a, b)) else { continue };
            let &[t1, t2] = faces.as_slice() else { continue };
            if touched[t1] || touched[t2] {
                continue;
            }
            let (f1, f2) = (triangles[t1], triangles[t2]);
            // f1 runs x → y with z opposite; f2 runs y → x with w opposite.
            let Some(k1) = (0..3).find(|&k| (f1[k], f1[(k + 1) % 3]) == (a, b) || (f1[k], f1[(k + 1) % 3]) == (b, a)) else { continue };
            let (x, y, z) = (f1[k1], f1[(k1 + 1) % 3], f1[(k1 + 2) % 3]);
            let Some(k2) = (0..3).find(|&k| (f2[k], f2[(k + 1) % 3]) == (y, x)) else { continue };
            let w = f2[(k2 + 2) % 3];
            if z == w || by_edge.contains_key(&(z.min(w), z.max(w))) || made.contains(&(z.min(w), z.max(w))) {
                continue;
            }
            let (c1, c2) = (corners(positions, f1), corners(positions, f2));
            if poor_only && !poor(c1) && !poor(c2) {
                continue;
            }
            let (q1, q2) = (shape(c1), shape(c2));
            // The way the pair faces: both normals where both faces are fair; only the fair one's
            // where the other is degenerate (three points nearly in a row: its normal is noise,
            // and flipping its long edge is exactly the mend it needs).
            let n = match (unit_normal(c1), unit_normal(c2)) {
                (Some(n1), Some(n2)) if q1 >= DEGENERATE && q2 >= DEGENERATE => {
                    if n1.dot(n2) < FLAT {
                        continue;
                    }
                    n1 + n2
                }
                (Some(n1), _) if q1 >= q2 => n1,
                (_, Some(n2)) => n2,
                (Some(n1), None) => n1,
                (None, None) => continue,
            };
            let (g1, g2) = ([x, w, z], [w, y, z]);
            let (d1, d2) = (corners(positions, g1), corners(positions, g2));
            let (Some(m1), Some(m2)) = (unit_normal(d1), unit_normal(d2)) else { continue };
            if m1.dot(n) < FLAT * n.len() || m2.dot(n) < FLAT * n.len() {
                continue;
            }
            if shape(d1).min(shape(d2)) <= shape(c1).min(shape(c2)) + 1e-9 {
                continue;
            }
            let (pz, pw) = (corners(positions, [z, w, z])[0], corners(positions, [w, z, w])[0]);
            if !on_scan((pz + pw) / 2.0) || !on_scan((d1[0] + d1[1] + d1[2]) / 3.0) || !on_scan((d2[0] + d2[1] + d2[2]) / 3.0) {
                continue;
            }
            // The old edge's middle still covered by the new faces.
            let old_mid = (c1[k1] + c1[(k1 + 1) % 3]) / 2.0;
            let near = |q: [Vec3; 3]| closest_on_triangle(old_mid, q[0], q[1], q[2]).dist(old_mid);
            if near(d1).min(near(d2)) > tolerance {
                continue;
            }
            triangles[t1] = g1;
            triangles[t2] = g2;
            touched[t1] = true;
            touched[t2] = true;
            made.insert((z.min(w), z.max(w)));
            changed = true;
        }
        // Caps: a face whose middle point lies on its longest side is taken out, and the face
        // across that side split at the point, so nothing moves.
        if remove_caps(positions, triangles, tolerance) {
            changed = true;
        }
        // Collapses: a degenerate face's middle point (the one off its longest side) moved onto the
        // nearer end of that side, where flipping cannot mend it (across a rounded edge the flipped
        // side would cut inside the part).
        if collapse_degenerate(positions, triangles, under, tolerance) {
            changed = true;
        }
        if !changed {
            break;
        }
    }
    // Last, the points relaxed: each moved toward the middle of its neighbours, in its own tangent
    // plane, and back onto the scan, which spreads crowded points and fattens thin faces.
    for _ in 0..RELAX_ROUNDS {
        if !relax(positions, triangles, under, tolerance) {
            break;
        }
    }
}

/// One pass of tangential relaxation (see [`tidy`]); whether any point moved. Points on the open
/// rim or on a crease (two faces bending more than 30°) stay; a move is kept only when no face it
/// touches turns over or grows worse in shape below [`NEEDLE`], every such face's middle lies
/// within the tolerance of the scan, and the old place is still covered.
fn relax(positions: &mut [Vec3], triangles: &[[u32; 3]], under: &Under, tolerance: f64) -> bool {
    let _span = solidcraft_profile::span("scan", "wrap: relax");
    let n = positions.len();
    let mut around: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (t, tri) in triangles.iter().enumerate() {
        for &v in tri {
            if let Some(a) = around.get_mut(v as usize) {
                a.push(t);
            }
        }
    }
    let by_edge = edge_faces(triangles);
    let mut fixed = vec![false; n];
    for ((a, b), faces) in &by_edge {
        let creased = match faces.as_slice() {
            [f1, f2] => {
                let c = |t: usize| triangles[t].map(|i| positions[i as usize]);
                match (unit_normal(c(*f1)), unit_normal(c(*f2))) {
                    (Some(n1), Some(n2)) => n1.dot(n2) < CREASE,
                    _ => false,
                }
            }
            _ => true,
        };
        if creased {
            fixed[*a as usize] = true;
            fixed[*b as usize] = true;
        }
    }
    let mut moved = false;
    for v in 0..n {
        if fixed[v] || around[v].is_empty() {
            continue;
        }
        let p = positions[v];
        let faces = &around[v];
        let mut nb: Vec<u32> = faces.iter().flat_map(|&f| triangles[f]).filter(|&x| x as usize != v).collect();
        nb.sort_unstable();
        nb.dedup();
        if nb.is_empty() {
            continue;
        }
        let mid = nb.iter().fold(Vec3::ZERO, |acc, &x| acc + positions[x as usize]) / nb.len() as f64;
        let normal = faces.iter().filter_map(|&f| unit_normal(triangles[f].map(|i| positions[i as usize]))).fold(Vec3::ZERO, |acc, m| acc + m);
        let Some(normal) = (normal.len() > 0.0).then(|| normal / normal.len()) else { continue };
        let step = (mid - p) - normal * (mid - p).dot(normal);
        let target = p + step * RELAX_STEP;
        let Some(on) =
            under.tree.nearest(target).and_then(|(_, s)| under.scan.corners(s as usize)).map(|[a, b, c]| closest_on_triangle(target, a, b, c))
        else {
            continue;
        };
        let mut ok = true;
        let mut fan = Vec::new();
        for &f in faces {
            let before = triangles[f].map(|i| positions[i as usize]);
            let after = triangles[f].map(|i| if i as usize == v { on } else { positions[i as usize] });
            let (qb, qa) = (shape(before), shape(after));
            let turned = match (unit_normal(before), unit_normal(after)) {
                (Some(x), Some(y)) => x.dot(y) < 0.5,
                _ => true,
            };
            let off = under.tree.nearest((after[0] + after[1] + after[2]) / 3.0).is_none_or(|(d, _)| d > tolerance);
            if turned || off || (qa < qb && qa < NEEDLE) {
                ok = false;
                break;
            }
            fan.push(after);
        }
        let covered = fan.iter().any(|t| closest_on_triangle(p, t[0], t[1], t[2]).dist(p) <= tolerance);
        if ok && covered && on.dist(p) > 1e-9 {
            positions[v] = on;
            moved = true;
        }
    }
    moved
}

/// One pass of cap removals (see [`tidy`]); whether any was made. A cap is a degenerate face whose
/// angle at its middle point is above [`CAP_ANGLE`]: the point lies on the face's longest side, so
/// the face is taken out and the face across that side split at the point: the surface does not
/// move, and the two new sides are the cap's own, so the mesh stays manifold.
fn remove_caps(positions: &[Vec3], triangles: &mut Vec<[u32; 3]>, tolerance: f64) -> bool {
    let corners = |t: [u32; 3]| t.map(|i| positions.get(i as usize).copied().unwrap_or(Vec3::ZERO));
    let by_edge = edge_faces(triangles);
    let mut gone = vec![false; triangles.len()];
    let mut touched = vec![false; triangles.len()];
    let mut added = Vec::new();
    for t in 0..triangles.len() {
        if touched[t] {
            continue;
        }
        let tri = triangles[t];
        let c = corners(tri);
        if shape(c) >= DEGENERATE {
            continue;
        }
        let Some(k) = (0..3).max_by(|&i, &j| c[i].dist(c[(i + 1) % 3]).total_cmp(&c[j].dist(c[(j + 1) % 3]))) else { continue };
        let (a, b, m) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
        let (pa, pb, pm) = (c[k], c[(k + 1) % 3], c[(k + 2) % 3]);
        let (u, v) = (pa - pm, pb - pm);
        let (lu, lv) = (u.len(), v.len());
        if !(lu > 0.0 && lv > 0.0) || u.dot(v) / (lu * lv) > CAP_ANGLE.det_cos() {
            continue;
        }
        // Only a point that lies on the side to within a quarter of the tolerance: splitting the
        // face across there must not move it (across a corner it would pull a thin rim in).
        let side = pb - pa;
        let off = (pm - pa).cross(side).len() / side.len().max(1e-300);
        if off > 0.25 * tolerance {
            continue;
        }
        let Some(faces) = by_edge.get(&(a.min(b), a.max(b))) else { continue };
        let &[f1, f2] = faces.as_slice() else { continue };
        let other = if f1 == t { f2 } else { f1 };
        if touched[other] {
            continue;
        }
        // The face across runs b → a with d opposite.
        let g = triangles[other];
        let Some(i) = (0..3).find(|&i| g[i] == b && g[(i + 1) % 3] == a) else { continue };
        let d = g[(i + 2) % 3];
        if d == m || by_edge.contains_key(&(m.min(d), m.max(d))) {
            continue;
        }
        triangles[other] = [b, m, d];
        added.push([m, a, d]);
        gone[t] = true;
        touched[t] = true;
        touched[other] = true;
    }
    if added.is_empty() {
        return false;
    }
    let mut k = 0;
    triangles.retain(|_| {
        let keep = !gone[k];
        k += 1;
        keep
    });
    triangles.extend(added);
    true
}

/// Coarse triangles paired across a shared side into quads (each its partner and the quad's
/// corners `a d b c`, counter-clockwise, `a b` the side they share): worst-shaped triangles first,
/// each with the neighbour across its longest side, else across another, when the two bend by
/// less than [`PAIR_BEND`]
/// and the quad's corners all lie between [`PAIR_CORNER`] and 180° less it (so it is convex). Two long thin
/// triangles along a rounded edge make a long rectangle, which four patches follow well, where
/// three to a triangle would meet at near-zero and near-straight corners.
fn pairs(cp: &[Vec3], triangles: &[[u32; 3]]) -> Vec<Option<(usize, [u32; 4])>> {
    let at = |v: u32| cp.get(v as usize).copied().unwrap_or(Vec3::ZERO);
    let by_edge = edge_faces(triangles);
    let mut order: Vec<usize> = (0..triangles.len()).collect();
    order.sort_by(|&x, &y| shape(triangles[x].map(at)).total_cmp(&shape(triangles[y].map(at))));
    let mut partner: Vec<Option<(usize, [u32; 4])>> = vec![None; triangles.len()];
    let angle = |o: Vec3, p: Vec3, q: Vec3| {
        let (u, v) = (p - o, q - o);
        let l = u.len() * v.len();
        if l > 0.0 { (u.dot(v) / l).clamp(-1.0, 1.0).det_acos() } else { 0.0 }
    };
    for t in order {
        if partner[t].is_some() {
            continue;
        }
        let tri = triangles[t];
        let c3 = tri.map(at);
        // Its sides, longest first: the longest makes a rectangle of a strip; the others, next
        // to a sharp corner, give that corner the neighbour's angle too.
        let mut sides = [0usize, 1, 2];
        sides.sort_by(|&i, &j| c3[(j + 1) % 3].dist(c3[j]).total_cmp(&c3[(i + 1) % 3].dist(c3[i])));
        let found = sides.iter().find_map(|&k| {
            let (a, b, c) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
            let faces = by_edge.get(&(a.min(b), a.max(b)))?;
            let &[f1, f2] = faces.as_slice() else { return None };
            let u = if f1 == t { f2 } else { f1 };
            if partner[u].is_some() {
                return None;
            }
            let g = triangles[u];
            let i = (0..3).find(|&i| g[i] == b && g[(i + 1) % 3] == a)?;
            let d = g[(i + 2) % 3];
            let (n1, n2) = (unit_normal(c3)?, unit_normal(g.map(at))?);
            if n1.dot(n2) < PAIR_BEND.det_cos() {
                return None;
            }
            let q = [at(a), at(d), at(b), at(c)];
            // The quad's corners: at d and c the triangles' own; at a and b, the ends of the side
            // they share, the sum of the two triangles' angles there. (The angle between the quad's
            // two sides there reads a reflex corner, 210°, as 150°: a concave quad, whose patches
            // fold over themselves.)
            let corners = [
                angle(q[0], q[3], q[2]) + angle(q[0], q[2], q[1]),
                angle(q[1], q[2], q[0]),
                angle(q[2], q[0], q[3]) + angle(q[2], q[1], q[0]),
                angle(q[3], q[0], q[2]),
            ];
            let fair = corners.iter().all(|x| (PAIR_CORNER..std::f64::consts::PI - PAIR_CORNER).contains(x));
            // The four quads it is cut into (round its middle) must have fair corners too: a
            // lopsided quad gives sharp ones at its sides' middles.
            let centre = (q[0] + q[1] + q[2] + q[3]) / 4.0;
            let mid = |k: usize| (q[k] + q[(k + 1) % 4]) / 2.0;
            let quarters = (0..4).all(|k| {
                let sub = [q[k], mid(k), centre, mid((k + 3) % 4)];
                (0..4).all(|j| {
                    let x = angle(sub[j], sub[(j + 1) % 4], sub[(j + 3) % 4]);
                    (SUB_CORNER..std::f64::consts::PI - SUB_CORNER).contains(&x)
                })
            });
            (fair && quarters).then_some((u, [a, d, b, c]))
        });
        let Some((u, [a, d, b, c])) = found else { continue };
        partner[t] = Some((u, [a, d, b, c]));
        partner[u] = Some((t, [a, d, b, c]));
    }
    partner
}

/// The point inside a coarse triangle its three quads meet at: of the middle, the incentre and
/// points drawn toward each corner, the one whose quads' worst corner (furthest from a right angle)
/// is best. The middle of an obtuse triangle gives a quad a corner near 180°, which the kernel's
/// check refuses (its edges part from its faces there).
fn inner_point(a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let (la, lb, lc) = (b.dist(c), c.dist(a), a.dist(b));
    let perimeter = la + lb + lc;
    let mut candidates = vec![(a + b + c) / 3.0];
    if perimeter > 0.0 {
        candidates.push((a * la + b * lb + c * lc) / perimeter);
    }
    for (w0, w1, w2) in [(0.5, 0.25, 0.25), (0.25, 0.5, 0.25), (0.25, 0.25, 0.5), (0.4, 0.4, 0.2), (0.4, 0.2, 0.4), (0.2, 0.4, 0.4)] {
        candidates.push(a * w0 + b * w1 + c * w2);
    }
    let (mab, mbc, mca) = ((a + b) / 2.0, (b + c) / 2.0, (c + a) / 2.0);
    let angle = |o: Vec3, p: Vec3, q: Vec3| {
        let (u, v) = (p - o, q - o);
        let l = u.len() * v.len();
        if l > 0.0 { (u.dot(v) / l).clamp(-1.0, 1.0).det_acos() } else { 0.0 }
    };
    let worst = |g: Vec3| -> f64 {
        let quads = [[a, mab, g, mca], [b, mbc, g, mab], [c, mca, g, mbc]];
        quads
            .iter()
            .flat_map(|q| (0..4).map(move |k| angle(q[k], q[(k + 1) % 4], q[(k + 3) % 4])))
            .map(|x| (x - std::f64::consts::FRAC_PI_2).abs())
            .fold(0.0, f64::max)
    };
    candidates.into_iter().min_by(|x, y| worst(*x).total_cmp(&worst(*y))).unwrap_or((a + b + c) / 3.0)
}

/// A triangle's smallest angle, in radians.
fn smallest_angle(t: [Vec3; 3]) -> f64 {
    (0..3)
        .map(|k| {
            let (u, v) = (t[(k + 1) % 3] - t[k], t[(k + 2) % 3] - t[k]);
            let l = u.len() * v.len();
            if l > 0.0 { (u.dot(v) / l).clamp(-1.0, 1.0).det_acos() } else { 0.0 }
        })
        .fold(std::f64::consts::PI, f64::min)
}

/// The corners every patch of the layout keeps: each between this (10°) and 180° less it. A
/// patch with a sharper or flatter corner is one no tessellation follows well (its neighbour's
/// sides are split beside it without end) and no surface an engineer wants.
const FAIR: f64 = 0.1745;
/// Rounds of the fair-corner phase ([`fair_corners`]).
const FAIR_ROUNDS: usize = 8;
/// Steps of a longest-side propagation path ([`fair_corners`]'s split).
const LONGEST_STEPS: usize = 16;

/// The angle at `o` between the directions to `p` and `q` (radians; 0 where one is empty).
fn corner_angle(o: Vec3, p: Vec3, q: Vec3) -> f64 {
    let (u, v) = (p - o, q - o);
    let l = u.len() * v.len();
    if l > 0.0 { (u.dot(v) / l).clamp(-1.0, 1.0).det_acos() } else { 0.0 }
}

/// The inner corner at `o` of a polygon running `prev`, `o`, `next` counter-clockwise about `n`
/// (radians, in (0, 2π)): past half a turn where the polygon is concave there. An unsigned angle
/// between the two sides reads a reflex 200° corner as 160°, and the patches that do not mesh are
/// exactly such concave quads (a car rim's slowest patches meshed alone, research H).
fn inner_corner(prev: Vec3, o: Vec3, next: Vec3, n: Vec3) -> f64 {
    let (into, out) = (o - prev, next - o);
    std::f64::consts::PI - into.cross(out).dot(n).det_atan2(into.dot(out))
}

/// How far quads (each counter-clockwise about `n`) fall outside the fair corners: 0 when every
/// inner corner lies within [`FAIR`] and 180° less it, else the largest excess (radians).
fn quads_unfair(quads: &[[Vec3; 4]], n: Vec3) -> f64 {
    quads
        .iter()
        .flat_map(|q| (0..4).map(move |k| inner_corner(q[(k + 3) % 4], q[k], q[(k + 1) % 4], n)))
        .map(|x| (FAIR - x).max(x - (std::f64::consts::PI - FAIR)).max(0.0))
        .fold(0.0, f64::max)
}

/// How far the three patches a triangle is laid as when it is not paired fall outside the fair
/// corners ([`quads_unfair`]), judged as they will be laid: its corners, the middles of its sides
/// and its [`inner_point`] each placed onto the scan along its normal ([`Under::under`]), as
/// [`patches`] places them. Placing moves a short side's ends by as much as the coarse mesh
/// strays from the scan, which can make a fair layout quad concave. A triangle's own angles are
/// three of its patches' corners, so a needle or a cap is never fair alone; paired into a fair
/// quad it may be ([`pair_unfair`]). A degenerate triangle is unfair by [`FAIR`].
fn unfair(under: &Under, c: [Vec3; 3]) -> f64 {
    let [a, b, d] = c;
    let Some(n) = unit_normal(c) else { return FAIR };
    let put = |p: Vec3| under.under(p, n).unwrap_or(p);
    let g = put(inner_point(a, b, d));
    let (mab, mbd, mda) = (put((a + b) / 2.0), put((b + d) / 2.0), put((d + a) / 2.0));
    let (a, b, d) = (put(a), put(b), put(d));
    quads_unfair(&[[a, mab, g, mda], [b, mbd, g, mab], [d, mda, g, mbd]], n)
}

/// The same for a pair laid as one quad `q` (counter-clockwise, `a d b c` as [`pairs`] gives it)
/// cut in four round its middle, facing `n`.
fn pair_unfair(under: &Under, q: [Vec3; 4], n: Vec3) -> f64 {
    let put = |p: Vec3| under.under(p, n).unwrap_or(p);
    let centre = put((q[0] + q[1] + q[2] + q[3]) / 4.0);
    let mid = |k: usize| put((q[k] + q[(k + 1) % 4]) / 2.0);
    let corner = q.map(put);
    let quarters: Vec<[Vec3; 4]> = (0..4).map(|k| [corner[k], mid(k), centre, mid((k + 3) % 4)]).collect();
    quads_unfair(&quarters, n)
}

/// Each coarse triangle's unfairness as the layout will lay it: alone ([`unfair`]) or with its
/// pair ([`pair_unfair`], the same for both).
fn layout_unfair(under: &Under, positions: &[Vec3], triangles: &[[u32; 3]], partner: &[Option<(usize, [u32; 4])>]) -> Vec<f64> {
    let at = |v: u32| positions.get(v as usize).copied().unwrap_or(Vec3::ZERO);
    par::map(triangles.len(), |f| {
        let c = triangles[f].map(at);
        match partner.get(f).copied().flatten() {
            Some((u, quad)) => {
                let other = triangles.get(u).map(|t| t.map(at));
                let n = unit_normal(c).zip(other.and_then(unit_normal)).map(|(n1, n2)| n1 + n2).filter(|n| n.len() > 0.0).map(|n| n / n.len());
                n.map_or(FAIR, |n| pair_unfair(under, quad.map(at), n))
            }
            None => unfair(under, c),
        }
    })
}

/// The coarse mesh mended until every patch the layout lays on it has fair corners ([`FAIR`]),
/// held within `tolerance` of the scan: Hu, Yan, Bommes, Alliez and Benes's angle improvement
/// ("Error-bounded and feature preserving surface remeshing with minimal angle improvement", TVCG
/// 2017, §3.2), with the patches' corners in place of the triangles' angles. The unfair triangles
/// (not paired, see [`unfair`]), worst first, each by the first of these that works:
/// - the side opposite its smallest angle collapsed, either way round (a needle's short side, a
///   cap's point onto an end of its long side);
/// - the side opposite its largest angle flipped (a cap's long side: Botsch and Kobbelt's mend,
///   which subdividing cannot make);
/// - one of its points moved toward the middle of its neighbours and back onto the scan;
/// - the longest side along its longest-side path (Rivara) split at the scan's point nearest its
///   middle, which may mend nothing at once but gives the next round points to work with.
///
/// Each is made only when the mesh stays manifold, no point on the open rim moves, no face turns
/// over, every face it makes lies on the scan within `tolerance` and covers what it replaces, and
/// the worst patch corner of the faces it changes, as laid ([`unfair`]), becomes fairer than it
/// was (for the split: no worse): no new corner is worse than the one being mended. Splits add at
/// most `room` triangles, so the patches stay within the most allowed. Rounds until none is unfair
/// or [`FAIR_ROUNDS`]; how many triangles are still unfair.
fn fair_corners(positions: &mut Vec<Vec3>, triangles: &mut Vec<[u32; 3]>, under: &Under, tolerance: f64, room: usize) -> usize {
    let _span = solidcraft_profile::span("scan", "wrap: fair_corners");
    // The triangles splits may add: a split adds one for each face on its side (two, or one on
    // the rim), about three patches each.
    let mut room = room;
    let on_scan = |p: Vec3| under.tree.nearest(p).is_some_and(|(d, _)| d <= tolerance);
    let onto_scan =
        |p: Vec3| under.tree.nearest(p).and_then(|(_, s)| under.scan.corners(s as usize)).map(|[a, b, c]| closest_on_triangle(p, a, b, c));
    for _ in 0..FAIR_ROUNDS {
        let partner = pairs(positions, triangles);
        let corners_of = |positions: &[Vec3], t: [u32; 3]| t.map(|i| positions.get(i as usize).copied().unwrap_or(Vec3::ZERO));
        // A face's unfairness as laid now: none when it is paired.
        let status = layout_unfair(under, positions, triangles, &partner);
        let mut bad: Vec<usize> = (0..triangles.len()).filter(|&f| status[f] > 0.0).collect();
        if bad.is_empty() {
            break;
        }
        bad.sort_by(|&x, &y| status[y].total_cmp(&status[x]).then(x.cmp(&y)));
        let by_edge = edge_faces(triangles);
        let mut around: Vec<Vec<usize>> = vec![Vec::new(); positions.len()];
        for (f, tri) in triangles.iter().enumerate() {
            for &v in tri {
                if let Some(a) = around.get_mut(v as usize) {
                    a.push(f);
                }
            }
        }
        // A point on the open rim, or on a crease (two faces bending more than 30°), stays.
        let mut fixed = vec![false; positions.len()];
        for ((a, b), faces) in &by_edge {
            let keep = match faces.as_slice() {
                [f1, f2] => match (unit_normal(corners_of(positions, triangles[*f1])), unit_normal(corners_of(positions, triangles[*f2]))) {
                    (Some(n1), Some(n2)) => n1.dot(n2) < CREASE,
                    _ => false,
                },
                _ => true,
            };
            if keep {
                fixed[*a as usize] = true;
                fixed[*b as usize] = true;
            }
        }
        let mut touched = vec![false; triangles.len()];
        let mut gone = vec![false; triangles.len()];
        let mut added: Vec<[u32; 3]> = Vec::new();
        let mut changed = false;
        for t in bad {
            if touched[t] || gone[t] {
                continue;
            }
            let tri = triangles[t];
            let c = corners_of(positions, tri);
            let angles = [0, 1, 2].map(|k| corner_angle(c[k], c[(k + 1) % 3], c[(k + 2) % 3]));
            let smallest = (0..3).min_by(|&i, &j| angles[i].total_cmp(&angles[j])).unwrap_or(0);
            let largest = (0..3).max_by(|&i, &j| angles[i].total_cmp(&angles[j])).unwrap_or(0);
            // The faces an operation changes, each with the face it becomes (`None`: taken out),
            // and the faces it adds; it is made only if `accept` says so.
            let mut done: Option<(Vec<(usize, Option<[u32; 3]>)>, Vec<[u32; 3]>, Option<(u32, Vec3)>)> = None;
            // 1. Collapse the side opposite the smallest angle, either way round.
            let (x, y) = (tri[(smallest + 1) % 3], tri[(smallest + 2) % 3]);
            for (m, to) in [(x, y), (y, x)] {
                if done.is_some() || fixed[m as usize] {
                    continue;
                }
                let fan = &around[m as usize];
                if fan.iter().any(|&f| touched[f] || gone[f]) {
                    continue;
                }
                let neighbours = |v: u32| -> Vec<u32> {
                    let mut n: Vec<u32> = around[v as usize].iter().flat_map(|&f| triangles[f]).filter(|&w| w != v).collect();
                    n.sort_unstable();
                    n.dedup();
                    n
                };
                let shared: Vec<usize> = fan.iter().copied().filter(|&f| triangles[f].contains(&to)).collect();
                let opposite = shared.iter().flat_map(|&f| triangles[f]).filter(|&w| w != m && w != to).count();
                let (nm, nt) = (neighbours(m), neighbours(to));
                if shared.is_empty() || nm.iter().filter(|w| nt.contains(w)).count() != opposite {
                    continue;
                }
                let pm = positions[m as usize];
                let mut ok = true;
                let mut ops: Vec<(usize, Option<[u32; 3]>)> = shared.iter().map(|&f| (f, None)).collect();
                for &f in fan.iter().filter(|f| !shared.contains(f)) {
                    let after = triangles[f].map(|w| if w == m { to } else { w });
                    let (cb, ca) = (corners_of(positions, triangles[f]), corners_of(positions, after));
                    let turned = match (unit_normal(cb), unit_normal(ca)) {
                        (Some(nb), Some(na)) => nb.dot(na) < 0.0,
                        (_, None) => true,
                        (None, Some(_)) => false,
                    };
                    if turned || !on_scan((ca[0] + ca[1] + ca[2]) / 3.0) {
                        ok = false;
                        break;
                    }
                    ops.push((f, Some(after)));
                }
                let covered = ops.iter().filter_map(|(_, a)| *a).any(|a| {
                    let q = corners_of(positions, a);
                    closest_on_triangle(pm, q[0], q[1], q[2]).dist(pm) <= tolerance
                });
                if ok && covered {
                    done = Some((ops, Vec::new(), None));
                }
            }
            // 2. Flip the side opposite the largest angle.
            if done.is_none() {
                let (a, b) = (tri[(largest + 1) % 3], tri[(largest + 2) % 3]);
                let z = tri[largest];
                if let Some(&[f1, f2]) = by_edge.get(&(a.min(b), a.max(b))).map(Vec::as_slice) {
                    let u = if f1 == t { f2 } else { f1 };
                    let g = triangles[u];
                    // t runs a → b with z opposite; u runs b → a with w opposite.
                    let w = (0..3).find(|&i| g[i] == b && g[(i + 1) % 3] == a).map(|i| g[(i + 2) % 3]);
                    if let Some(w) = w
                        && !touched[u]
                        && w != z
                        && !by_edge.contains_key(&(z.min(w), z.max(w)))
                    {
                        let (g1, g2) = ([a, w, z], [w, b, z]);
                        let (d1, d2) = (corners_of(positions, g1), corners_of(positions, g2));
                        let (cu, ct) = (corners_of(positions, g), c);
                        // The way the pair faces: by the fairer of the two (a cap's own normal is noise).
                        let n = if shape(ct) >= shape(cu) { unit_normal(ct) } else { unit_normal(cu) };
                        let old_mid = (positions[a as usize] + positions[b as usize]) / 2.0;
                        let near = |q: [Vec3; 3]| closest_on_triangle(old_mid, q[0], q[1], q[2]).dist(old_mid);
                        let faces_ok = match (n, unit_normal(d1), unit_normal(d2)) {
                            (Some(n), Some(m1), Some(m2)) => m1.dot(n) >= FLAT && m2.dot(n) >= FLAT,
                            _ => false,
                        };
                        if faces_ok
                            && on_scan((d1[0] + d1[1] + d1[2]) / 3.0)
                            && on_scan((d2[0] + d2[1] + d2[2]) / 3.0)
                            && near(d1).min(near(d2)) <= tolerance
                        {
                            done = Some((vec![(t, Some(g1)), (u, Some(g2))], Vec::new(), None));
                        }
                    }
                }
            }
            // 3. Move one of its points toward the middle of its neighbours, onto the scan.
            if done.is_none() {
                for &v in &tri {
                    if done.is_some() || fixed[v as usize] {
                        continue;
                    }
                    let fan = &around[v as usize];
                    if fan.iter().any(|&f| touched[f] || gone[f]) {
                        continue;
                    }
                    let p = positions[v as usize];
                    let mut nb: Vec<u32> = fan.iter().flat_map(|&f| triangles[f]).filter(|&w| w != v).collect();
                    nb.sort_unstable();
                    nb.dedup();
                    if nb.is_empty() {
                        continue;
                    }
                    let mid = nb.iter().fold(Vec3::ZERO, |acc, &w| acc + positions[w as usize]) / nb.len() as f64;
                    let normal = fan.iter().filter_map(|&f| unit_normal(corners_of(positions, triangles[f]))).fold(Vec3::ZERO, |acc, m| acc + m);
                    let Some(normal) = (normal.len() > 0.0).then(|| normal / normal.len()) else { continue };
                    for step in [1.0, 0.5] {
                        let target = p + ((mid - p) - normal * (mid - p).dot(normal)) * step;
                        let Some(on) = onto_scan(target) else { continue };
                        let moved = |w: u32| if w == v { on } else { positions[w as usize] };
                        let mut ok = true;
                        let mut after_faces = Vec::new();
                        for &f in fan {
                            let (before, after) = (corners_of(positions, triangles[f]), triangles[f].map(moved));
                            let turned = match (unit_normal(before), unit_normal(after)) {
                                (Some(x), Some(y)) => x.dot(y) < 0.5,
                                (_, None) => true,
                                (None, Some(_)) => false,
                            };
                            if turned || !on_scan((after[0] + after[1] + after[2]) / 3.0) {
                                ok = false;
                                break;
                            }
                            after_faces.push(after);
                        }
                        let covered = after_faces.iter().any(|q| closest_on_triangle(p, q[0], q[1], q[2]).dist(p) <= tolerance);
                        let worse_before = fan.iter().map(|&f| status[f]).fold(0.0, f64::max);
                        let worse_after = after_faces.iter().map(|&q| unfair(under, q)).fold(0.0, f64::max);
                        if ok && covered && worse_after < worse_before {
                            done = Some((fan.iter().map(|&f| (f, Some(triangles[f]))).collect(), Vec::new(), Some((v, on))));
                            break;
                        }
                    }
                }
            }
            // Collapses and flips: only when fairer than before (the move checked its own).
            if let Some((ops, _, None)) = &done {
                let before = ops.iter().map(|(f, _)| status[*f]).fold(0.0, f64::max);
                let after = ops.iter().filter_map(|(_, a)| *a).map(|a| unfair(under, corners_of(positions, a))).fold(0.0, f64::max);
                if !(after < before) {
                    done = None;
                }
            }
            // 4. Split the longest side along the longest-side path, while the patches fit.
            if done.is_none() && room >= 2 {
                let longest = |f: usize| {
                    let q = corners_of(positions, triangles[f]);
                    (0..3).max_by(|&i, &j| q[(i + 1) % 3].dist(q[i]).total_cmp(&q[(j + 1) % 3].dist(q[j]))).map(|k| {
                        let (x, y) = (triangles[f][k], triangles[f][(k + 1) % 3]);
                        ((x, y), q[k].dist(q[(k + 1) % 3]))
                    })
                };
                let mut f = t;
                for _ in 0..LONGEST_STEPS {
                    let Some(((x, y), len)) = longest(f) else { break };
                    let across = by_edge.get(&(x.min(y), x.max(y))).and_then(|fs| fs.iter().copied().find(|&g| g != f));
                    match across.and_then(|g| longest(g).map(|l| (g, l))) {
                        Some((g, (_, l))) if l > len * (1.0 + 1e-9) => f = g,
                        _ => break,
                    }
                }
                if let Some(((x, y), _)) = longest(f) {
                    let faces: Vec<usize> = by_edge.get(&(x.min(y), x.max(y))).cloned().unwrap_or_default();
                    let mid = (positions[x as usize] + positions[y as usize]) / 2.0;
                    if faces.iter().all(|&g| !touched[g] && !gone[g])
                        && let Some(q) = onto_scan(mid)
                        && let Ok(n) = u32::try_from(positions.len())
                    {
                        let mut ops = Vec::new();
                        let mut new = Vec::new();
                        let mut ok = true;
                        for &g in &faces {
                            let tri_g = triangles[g];
                            // g runs i → j along the side with o opposite.
                            let Some(k) = (0..3).find(|&k| {
                                let (i, j) = (tri_g[k], tri_g[(k + 1) % 3]);
                                (i == x && j == y) || (i == y && j == x)
                            }) else {
                                ok = false;
                                break;
                            };
                            let (i, j, o) = (tri_g[k], tri_g[(k + 1) % 3], tri_g[(k + 2) % 3]);
                            let old = corners_of(positions, tri_g);
                            for half in [[i, n, o], [n, j, o]] {
                                let h = half.map(|w| if w == n { q } else { positions[w as usize] });
                                let flat = match (unit_normal(old), unit_normal(h)) {
                                    (Some(a), Some(b)) => a.dot(b) > 0.0,
                                    _ => false,
                                };
                                if !flat || !on_scan((h[0] + h[1] + h[2]) / 3.0) {
                                    ok = false;
                                }
                            }
                            ops.push((g, Some([i, n, o])));
                            new.push([n, j, o]);
                        }
                        // No face it makes less fair, as laid, than the worst it replaces.
                        let placed = |f: [u32; 3]| unfair(under, f.map(|w| if w == n { q } else { positions[w as usize] }));
                        let before = faces.iter().map(|&g| status[g]).fold(0.0, f64::max);
                        let after = ops.iter().filter_map(|(_, a)| *a).chain(new.iter().copied()).map(placed).fold(0.0, f64::max);
                        if ok && !faces.is_empty() && after <= before {
                            done = Some((ops, new, Some((n, q))));
                        }
                    }
                }
            }
            let Some((ops, new, point)) = done else { continue };
            // Every face round a point of a face it changed is taken as changed this round (their
            // fans are no longer what `around` says).
            if let Some((v, p)) = point {
                if v as usize == positions.len() {
                    positions.push(p);
                    fixed.push(false);
                    around.push(Vec::new());
                } else if let Some(slot) = positions.get_mut(v as usize) {
                    *slot = p;
                }
            }
            let mut ring: Vec<u32> = ops.iter().flat_map(|(f, _)| triangles[*f]).collect();
            ring.extend(new.iter().flatten());
            for (f, after) in &ops {
                match after {
                    Some(a) => triangles[*f] = *a,
                    None => gone[*f] = true,
                }
            }
            for &v in &ring {
                for &f in around.get(v as usize).map_or(&[][..], Vec::as_slice) {
                    if let Some(x) = touched.get_mut(f) {
                        *x = true;
                    }
                }
            }
            room = room.saturating_sub(new.len());
            added.extend(new);
            changed = true;
        }
        if !changed {
            break;
        }
        let mut k = 0;
        triangles.retain(|_| {
            let keep = !gone[k];
            k += 1;
            keep
        });
        triangles.extend(added);
    }
    // How many are unfair as the mesh is left.
    let partner = pairs(positions, triangles);
    layout_unfair(under, positions, triangles, &partner).iter().filter(|&&x| x > 0.0).count()
}

/// One pass of collapses of poor faces (see [`tidy`]); whether any was made. A face is poor when
/// its smallest angle is below [`MIN_ANGLE`] (or it is degenerate). A cap (a point near its longest
/// side) has that point moved onto the nearer end of the side; a needle (a short side) has the short
/// side collapsed, either way round. A collapse is made only when the mesh stays manifold (the link
/// condition), no point on the open rim moves, no face is turned over or left poorer than it was,
/// the faces it changes stay on the scan, and the old point is still covered.
fn collapse_degenerate(positions: &[Vec3], triangles: &mut Vec<[u32; 3]>, under: &Under, tolerance: f64) -> bool {
    let _span = solidcraft_profile::span("scan", "wrap: collapse_degenerate");
    let corners = |t: [u32; 3]| t.map(|i| positions.get(i as usize).copied().unwrap_or(Vec3::ZERO));
    let on_scan = |p: Vec3| under.tree.nearest(p).is_some_and(|(d, _)| d <= tolerance);
    let point = |v: u32| positions.get(v as usize).copied().unwrap_or(Vec3::ZERO);
    let mut around: Vec<Vec<usize>> = vec![Vec::new(); positions.len()];
    for (t, tri) in triangles.iter().enumerate() {
        for &v in tri {
            if let Some(a) = around.get_mut(v as usize) {
                a.push(t);
            }
        }
    }
    let mut gone = vec![false; triangles.len()];
    let mut touched = vec![false; triangles.len()];
    let mut any = false;
    for t in 0..triangles.len() {
        if gone[t] || touched[t] {
            continue;
        }
        let tri = triangles[t];
        let c = corners(tri);
        if shape(c) >= DEGENERATE && smallest_angle(c) >= MIN_ANGLE {
            continue;
        }
        let side = |k: usize| c[k].dist(c[(k + 1) % 3]);
        let (Some(long), Some(short)) = ((0..3).max_by(|&i, &j| side(i).total_cmp(&side(j))), (0..3).min_by(|&i, &j| side(i).total_cmp(&side(j))))
        else {
            continue;
        };
        // A cap: its middle point onto the nearer end of the longest side. A needle: the short side.
        let m_cap = tri[(long + 2) % 3];
        let (u, v) = (point(m_cap) - c[long], point(m_cap) - c[(long + 1) % 3]);
        let is_cap = u.len() > 0.0 && v.len() > 0.0 && u.dot(v) / (u.len() * v.len()) < CAP_ANGLE.det_cos();
        let mut pairs: Vec<(u32, u32)> = if is_cap {
            let (a, b) = (tri[long], tri[(long + 1) % 3]);
            vec![(m_cap, a), (m_cap, b)]
        } else {
            let (a, b) = (tri[short], tri[(short + 1) % 3]);
            vec![(a, b), (b, a)]
        };
        pairs.sort_by(|x, y| point(x.0).dist(point(x.1)).total_cmp(&point(y.0).dist(point(y.1))));
        'pairs: for (m, to) in pairs {
            let pm = point(m);
            let fan = around.get(m as usize).cloned().unwrap_or_default();
            if fan.iter().any(|&f| touched[f] || gone[f]) {
                continue;
            }
            // A point on the open rim stays where it is: moving it would move the rim.
            let mut rim_count: HashMap<u32, usize> = HashMap::new();
            for &f in &fan {
                for &x in &triangles[f] {
                    if x != m {
                        *rim_count.entry(x).or_default() += 1;
                    }
                }
            }
            if rim_count.values().any(|&n| n == 1) {
                continue;
            }
            // The link condition: m and `to` share no neighbour but the third points of the faces
            // on their side.
            let neighbours = |v: u32| -> Vec<u32> {
                let mut n: Vec<u32> =
                    around.get(v as usize).into_iter().flatten().filter(|&&f| !gone[f]).flat_map(|&f| triangles[f]).filter(|&x| x != v).collect();
                n.sort_unstable();
                n.dedup();
                n
            };
            let (nm, nt) = (neighbours(m), neighbours(to));
            let shared_faces: Vec<usize> = fan.iter().copied().filter(|&f| triangles[f].contains(&to)).collect();
            let opposite: Vec<u32> = shared_faces.iter().flat_map(|&f| triangles[f]).filter(|&x| x != m && x != to).collect();
            let common = nm.iter().filter(|x| nt.contains(x)).count();
            if common != opposite.len() || shared_faces.is_empty() {
                continue;
            }
            let mut new = Vec::new();
            for &f in &fan {
                if shared_faces.contains(&f) {
                    continue;
                }
                let before = triangles[f];
                let after = before.map(|x| if x == m { to } else { x });
                let (cb, ca) = (corners(before), corners(after));
                let turned = match (unit_normal(cb), unit_normal(ca)) {
                    (Some(nb), Some(na)) => shape(cb) >= DEGENERATE && nb.dot(na) < 0.0,
                    _ => false,
                };
                let poorer = smallest_angle(ca) < MIN_ANGLE && smallest_angle(ca) < smallest_angle(cb);
                if turned || poorer || !on_scan((ca[0] + ca[1] + ca[2]) / 3.0) {
                    continue 'pairs;
                }
                new.push((f, after));
            }
            // What is taken away must still be covered: the old point within the tolerance of the
            // faces it leaves (a thin rim must not be pulled in).
            let covered = new.iter().any(|(_, after)| {
                let q = corners(*after);
                closest_on_triangle(pm, q[0], q[1], q[2]).dist(pm) <= tolerance
            });
            if !covered {
                continue;
            }
            for f in shared_faces {
                gone[f] = true;
            }
            for (f, after) in new {
                triangles[f] = after;
                touched[f] = true;
                if let Some(a) = around.get_mut(to as usize) {
                    a.push(f);
                }
            }
            any = true;
            break;
        }
    }
    if any {
        let mut k = 0;
        triangles.retain(|_| {
            let keep = !gone[k];
            k += 1;
            keep
        });
    }
    any
}

/// The triangles' indices walked breadth first across shared edges, each piece in turn.
fn walked(triangles: &[[u32; 3]]) -> Vec<usize> {
    let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (t, tri) in triangles.iter().enumerate() {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            by_edge.entry((a.min(b), a.max(b))).or_default().push(t);
        }
    }
    let mut seen = vec![false; triangles.len()];
    let mut order = Vec::with_capacity(triangles.len());
    for start in 0..triangles.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut queue = std::collections::VecDeque::from([start]);
        while let Some(t) = queue.pop_front() {
            order.push(t);
            let tri = triangles[t];
            for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                for &u in by_edge.get(&(a.min(b), a.max(b))).map_or(&[][..], Vec::as_slice) {
                    if !seen[u] {
                        seen[u] = true;
                        queue.push_back(u);
                    }
                }
            }
        }
    }
    order
}

/// The whole scan wrapped in patches (see the module): rounds of reduce, lay, fit and measure,
/// detail kept round the scan points the patches miss, until they meet the share or the cap.
pub fn wrap(scan: &Scan, settings: &Settings) -> Result<Wrap, WrapError> {
    if let Some(thin) = thinned(scan, settings) {
        let reduced = Scan::new(&thin.positions, &thin.triangles);
        if let Some(w) = wrap_fitted(&reduced, scan, settings, thin.wanted)? {
            return Ok(w);
        }
    }
    wrap_whole(scan, settings)
}

/// [`wrap`] of the scan as it is, never of a reduction of it ([`thinned`]): for a caller that
/// asked [`thinned`] itself.
pub fn wrap_whole(scan: &Scan, settings: &Settings) -> Result<Wrap, WrapError> {
    let _span = solidcraft_profile::span("scan", "wrap: wrap_whole");
    wrap_on(scan, scan, settings, 0)
}

/// A scan reduced within the tolerance, when even that asks for far more patches than a wrap may
/// have ([`thinned`]).
pub struct Thinned {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// About how many patches the tolerance asks for: what the layout would lay on this.
    pub wanted: usize,
}

/// How many times the most patches a wrap may have ([`MOST_HELD`], or the settings' if more) a
/// scan reduced within the tolerance must still ask for, for the wrap to be made of that
/// reduction. The count is an estimate (collapses within the tolerance by their mean error, not
/// held to it point by point: on a 4 m scan 1,420,000 patches where the held reduction said
/// 1,090,000), so only a scan far over is taken this way; any other is wrapped as before.
const THIN_OVER: usize = 4;

/// Whether the tolerance is out of a wrap's reach on this scan, found before the wrap's own work:
/// the scan reduced by edge collapses within the tolerance (quick: none is held against the scan
/// point by point), when the patches that would take are over [`THIN_OVER`] times the most a wrap
/// may have. Such a wrap is bounded by its patches, not its tolerance, and holds the scan tens or
/// hundreds of times looser than asked: [`wrap_fitted`] reduces it from this, a few hundred
/// thousand triangles, and not from the scan's millions, and fits its patches to the scan itself.
/// On a 4 m scan of 8,000,000 triangles asking for 0.1 mm: 54 s for 97, 3.7 GB for 6.1, and 51 %
/// of the scan within the tolerance for 42 % (99 % of it within 4.7 mm for 14.4 mm). `None`
/// where the tolerance is within reach or nearly: that scan is wrapped as it always was.
pub fn thinned(scan: &Scan, settings: &Settings) -> Option<Thinned> {
    let _span = solidcraft_profile::span("scan", "wrap: thinned");
    let tol = settings.tolerance;
    if !(tol.is_finite() && tol > 0.0) || scan.triangle_count() == 0 {
        return None;
    }
    let most = MOST_HELD.max(settings.max_patches);
    // Under three patches a triangle, the scan itself cannot ask for that many.
    if scan.triangle_count() < THIN_OVER * most / 3 {
        return None;
    }
    // Stopped by Cancel, it is none: the caller asks the watch before going on.
    let r = reduce::reduce_watched(scan, reduce::Settings { target: 0, max_error: tol, keep_rim: true })?;
    if r.stopped == reduce::Stopped::Cancelled {
        return None;
    }
    let wanted = patches_laid(&r.positions, &r.triangles);
    (wanted > THIN_OVER * most).then_some(Thinned { positions: r.positions, triangles: r.triangles, wanted })
}

/// [`wrap`] with its coarse mesh reduced from `reduced`, a reduction of `scan` ([`thinned`], its
/// small tunnels closed or not), and its patches fitted to and measured against `scan` itself.
/// `wanted` is about how many patches the tolerance asks for ([`Thinned::wanted`]). `None` when
/// the most patches did not bound the wrap after all: the scan is then wrapped by [`wrap`].
pub fn wrap_fitted(reduced: &Scan, scan: &Scan, settings: &Settings, wanted: usize) -> Result<Option<Wrap>, WrapError> {
    let _span = solidcraft_profile::span("scan", "wrap: wrap_fitted");
    let w = wrap_on(reduced, scan, settings, wanted)?;
    Ok(w.coarse.capped.then_some(w))
}

/// The wrap: its coarse mesh reduced from `scan`, its patches fitted to and measured against
/// `fit` (the same scan, or the one `scan` was thinned from: then one round, as the most patches
/// bound it, and at least `wanted` patches said to be asked for).
fn wrap_on(scan: &Scan, fit: &Scan, settings: &Settings, wanted_at_least: usize) -> Result<Wrap, WrapError> {
    let same = std::ptr::eq(scan.positions, fit.positions) && std::ptr::eq(scan.triangles, fit.triangles);
    // A tolerance known to be out of reach: the holes are closed before anything is reduced.
    if wanted_at_least > settings.max_patches.max(12)
        && let Some((positions, triangles, closed)) = without_small_holes(scan, settings.max_patches.max(12))
    {
        return wrap_core(&Scan::new(&positions, &triangles), fit, settings, wanted_at_least, same, closed, false);
    }
    wrap_core(scan, fit, settings, wanted_at_least, same, 0, true)
}

/// `scan` with its holes no wider than a side of the triangles `cap` patches afford closed
/// ([`even::close_small_holes`]; the side of equal-sided triangles covering the scan, two and a
/// half patches each), and how many were; none when it has no such hole.
///
/// The reduction keeps every hole's rim, so a scan of many small holes cannot be reduced past
/// them: the own scan's 1,219 took about 30,000 patches whatever was asked (asked 12,000 it laid
/// 30,853; asked 30,000, by the unheld cut, 99 % of it lay within 51 mm). With the holes closed
/// first the cap is kept and the triangles go to the surface: 26,402 patches held 70.5 % of it
/// within 0.1 mm and 99 % within 2.14 mm, where 30,853 had held 57.6 % and 8.2 mm.
fn without_small_holes(scan: &Scan, cap: usize) -> Option<(Vec<Vec3>, Vec<[u32; 3]>, usize)> {
    let _span = solidcraft_profile::span("scan", "wrap: without_small_holes");
    let whole: f64 = (0..scan.triangles.len()).filter_map(|t| scan.corners(t)).map(|[a, b, c]| (b - a).cross(c - a).len() / 2.0).sum();
    let triangles = (cap * 2 / 5).max(1);
    let side = (whole / triangles as f64 * 4.0 / 3f64.sqrt()).sqrt();
    if !(side > 0.0 && side.is_finite()) {
        return None;
    }
    let (mut positions, mut kept) = (scan.positions.to_vec(), scan.triangles.to_vec());
    let closed = crate::even::close_small_holes(&mut positions, &mut kept, side);
    (closed > 0).then_some((positions, kept, closed))
}

/// [`wrap_on`] on the scan as it is to be reduced: `same` when it is the scan fitted to, `closed`
/// the holes already closed in it, `may_close` whether they are still to be closed if the most
/// patches bound it.
fn wrap_core(
    scan: &Scan,
    fit: &Scan,
    settings: &Settings,
    wanted_at_least: usize,
    same: bool,
    closed: usize,
    may_close: bool,
) -> Result<Wrap, WrapError> {
    let _span = solidcraft_profile::span("scan", "wrap: wrap_core");
    let tol = settings.tolerance;
    if !(tol.is_finite() && tol > 0.0) || !(settings.share > 0.0 && settings.share <= 1.0) {
        return Err(WrapError::Input("the tolerance must be above zero and the share in (0, 1]"));
    }
    if scan.triangle_count() == 0 {
        return Err(WrapError::Input("the scan has no triangles"));
    }
    let tree = TriangleTree::of(scan.positions, scan.triangles);
    let under = Under { scan: fit, tree: TriangleTree::of(fit.positions, fit.triangles) };
    let rep = welded(scan.positions);
    let rings = rings(scan, &rep);
    // The points measured are the scan's own; the budgets are the reduced scan's.
    let nf = fit.positions.len();
    let n = scan.positions.len();
    let mut used = vec![false; nf];
    for t in fit.triangles {
        for &v in t {
            if let Some(x) = used.get_mut(v as usize) {
                *x = true;
            }
        }
    }
    let used: Vec<usize> = (0..nf).filter(|&v| used[v]).collect();
    let sampled: Vec<usize> = evenly(used.len(), SAMPLES).into_iter().filter_map(|k| used.get(k).copied()).collect();
    // Each sampled point stands for a third of its triangles' area, so the share within is a
    // share of the surface (as a reader measures it), not of the points: a scan's points are
    // densest where it is detailed, and counting them hid misses on its broad faces.
    let mut area = vec![0.0; nf];
    for t in fit.triangles {
        let c = t.map(|v| fit.positions.get(v as usize).copied().unwrap_or(Vec3::ZERO));
        let third = (c[1] - c[0]).cross(c[2] - c[0]).len() / 6.0;
        for &v in t {
            if let Some(a) = area.get_mut(v as usize) {
                *a += third;
            }
        }
    }
    let weight: Vec<f64> = sampled.iter().map(|&v| area.get(v).copied().unwrap_or(0.0)).collect();
    let cap = settings.max_patches.max(12);
    let mut budget = vec![START * tol; n];
    let mut mark = vec![0usize; n];
    let mut best: Option<Wrap> = None;
    // Where a round's coarse mesh had a side of more than two faces (the first such round's).
    let mut joined: Option<Vec3> = None;
    let mut reductions = 0;
    for round in 1..=ROUNDS {
        go_on()?;
        crate::progress::stage("Auto Surface: reducing the scan, round", round - 1, ROUNDS);
        let (mut r, capped, scale, wanted, made) = reduce_once(scan, &tree, &budget, cap)?;
        reductions += made;
        if r.triangles.is_empty() {
            return Err(WrapError::Reduce);
        }
        // The most patches bound it: its small holes are closed and it is reduced again, once.
        if capped
            && may_close
            && let Some((positions, triangles, closed)) = without_small_holes(scan, cap)
        {
            return wrap_core(&Scan::new(&positions, &triangles), fit, settings, wanted_at_least.max(wanted), same, closed, false);
        }
        // The coarse mesh tidied, its patches laid and fitted: the patches, the scan's distances
        // from them, and the triangles left unfair; or where a side has more than two faces.
        // `Err(None)`: cancelled.
        let lay = |r: &mut reduce::Reduced| -> Result<(Vec<NurbsSurface>, Vec<f64>, Spread, usize), Option<Vec3>> {
            let laying = || go_on().map_err(|_| None);
            crate::progress::stage("Auto Surface: tidying the coarse mesh", round - 1, ROUNDS);
            // A capped mesh lies off the scan by the scaled budgets: its tidying is held to them too,
            // or every repair of a sliver would look like leaving the scan and none would be made.
            tidy(&mut r.positions, &mut r.triangles, &under, tol * scale.max(1.0), false);
            // Slivers it could not mend within that (a needle whose collapse or a cap whose flip
            // misses the scan by a little) are mended within three times it: they cover next to no
            // area, and left in, the mesher splits their long sides without end.
            tidy(&mut r.positions, &mut r.triangles, &under, POOR_SLACK * tol * scale.max(1.0), true);
            // Every patch the layout will lay given fair corners, held to the scaled budgets.
            // Its splits held to the most patches: none where the coarse mesh already lays as many.
            let room = cap.saturating_sub(patches_laid(&r.positions, &r.triangles)) / 3;
            laying()?;
            let unfair = fair_corners(&mut r.positions, &mut r.triangles, &under, tol * scale.max(1.0), room);
            // Last, the few triangles still degenerate, whatever holds their vertices.
            crate::even::without_degenerate(&mut r.positions, &mut r.triangles, &|p| under.normal(p));
            // A side of more than two faces can't be sewn.
            if let Some(at) = overfull_side(&r.positions, &r.triangles) {
                return Err(Some(at));
            }
            // Specks the reduction left apart from the part, smaller across than a few tolerances,
            // are no part of it: laid, each is a closed blob of patches the sew takes as a void
            // inside the part, and the kernel's check refuses the body (a water pump's wrap,
            // two of six patches 0.2 mm across, 2026-12-12).
            without_specks(&r.positions, &mut r.triangles, SPECK_TOLERANCES * tol);
            laying()?;
            crate::progress::stage("Auto Surface: laying the patches", round - 1, ROUNDS);
            let (quads, nets) = layout(&under, &r.positions, &r.triangles, tol);
            laying()?;
            let mut faces = surfaces(&nets);
            let mut d = distances(fit, &faces, &sampled);
            let mut spread = self::spread(&d, &weight, tol);
            // The whole network fitted at once, kept where it lies nearer the scan and no patch folds.
            laying()?;
            crate::progress::stage("Auto Surface: fitting the patches to the scan", round - 1, ROUNDS);
            if let Some(fitted) = refit(fit, &quads, &nets, &sampled, tol).map_err(|_| None)? {
                let refaced = surfaces(&fitted);
                let d2 = distances(fit, &refaced, &sampled);
                let spread2 = self::spread(&d2, &weight, tol);
                if spread2.within > spread.within || (spread2.within == spread.within && spread2.p99 < spread.p99) {
                    (faces, d, spread) = (refaced, d2, spread2);
                }
            }
            laying()?;
            Ok((faces, d, spread, unfair))
        };
        // A capped mesh still mostly slivers is laid made even as well, and that kept if it holds
        // more of the scan: even triangles lay better patches, but a reduction by error has its
        // triangles where the error is, and holds more wherever it is sound.
        let mut made_even = r.clone();
        let also = if capped { evened(&mut made_even, &under)? } else { None };
        let mut holes_closed = closed;
        let mut laid = lay(&mut r);
        if matches!(laid, Err(None)) {
            return Err(WrapError::Cancelled);
        }
        if let Some(more) = also {
            match lay(&mut made_even) {
                Err(None) => return Err(WrapError::Cancelled),
                Ok(even) if laid.as_ref().map_or(true, |own| even.2.within > own.2.within) => {
                    (r, laid, holes_closed) = (made_even, Ok(even), closed + more);
                }
                _ => {}
            }
        }
        // A round with a side of more than two faces is not kept (a later one, its budgets
        // tighter, may keep the wall's sides apart).
        let (faces, d, spread, unfair) = match laid {
            Ok(laid) => laid,
            Err(None) => return Err(WrapError::Cancelled),
            Err(Some(at)) => {
                joined.get_or_insert(at);
                if capped || round == ROUNDS {
                    break;
                }
                // Detail kept round it next round, as round a miss.
                if let Some(t) = tree.nearest(at).and_then(|(_, t)| scan.triangles.get(t as usize)) {
                    for &v in t {
                        tighten(v as usize, &rep, &rings, &mut budget, &mut mark, round);
                    }
                }
                continue;
            }
        };
        let mut order: Vec<usize> = (0..d.len()).collect();
        order.sort_by(|&x, &y| d[y].total_cmp(&d[x]));
        let worst: Vec<(Vec3, f64)> =
            order.into_iter().take(WORST).filter_map(|k| sampled.get(k).and_then(|&v| fit.positions.get(v)).map(|&p| (p, d[k]))).collect();
        let met = spread.within >= settings.share && spread.max <= 3.0 * tol;
        let better = best.as_ref().is_none_or(|b| spread.within > b.scan_to_patches.within);
        let coarse = Coarse {
            positions: r.positions,
            triangles: r.triangles,
            rounds: round,
            met,
            capped,
            wanted: wanted.max(wanted_at_least),
            unfair,
            reductions,
            holes_closed,
        };
        if better {
            best = Some(Wrap { faces, coarse, scan_to_patches: spread, worst });
        } else if let Some(b) = best.as_mut() {
            b.coarse.rounds = round;
            b.coarse.reductions = reductions;
        }
        // A wrap of a thinned scan is one round: the budgets tightened below are the scan's own
        // points', which a thinned scan's are not.
        if met || capped || round == ROUNDS || !same {
            break;
        }
        // Keep detail round every scan point the patches miss.
        for (k, &dk) in d.iter().enumerate() {
            if dk > tol
                && let Some(&v) = sampled.get(k)
            {
                tighten(v, &rep, &rings, &mut budget, &mut mark, round);
            }
        }
    }
    match (best, joined) {
        (Some(best), _) => Ok(best),
        (None, Some(at)) => Err(WrapError::Sides(at)),
        (None, None) => Err(WrapError::Reduce),
    }
}

/// The middle of the first side (in order) that more than two of `triangles` share, if any.
fn overfull_side(positions: &[Vec3], triangles: &[[u32; 3]]) -> Option<Vec3> {
    let by_edge = edge_faces(triangles);
    let mut over: Vec<(u32, u32)> = by_edge.iter().filter(|(_, f)| f.len() > 2).map(|(k, _)| *k).collect();
    over.sort_unstable();
    let &(a, b) = over.first()?;
    Some((*positions.get(a as usize)? + *positions.get(b as usize)?) / 2.0)
}

/// The sampled scan points' distances to the patches, each patch drawn as a 6 × 6 grid of triangles.
fn distances(scan: &Scan, faces: &[NurbsSurface], sampled: &[usize]) -> Vec<f64> {
    let _span = solidcraft_profile::span("scan", "wrap: distances");
    const G: usize = 6;
    let mut positions = Vec::with_capacity(faces.len() * (G + 1) * (G + 1));
    let mut triangles = Vec::with_capacity(faces.len() * G * G * 2);
    for f in faces {
        let base = positions.len() as u32;
        for j in 0..=G {
            for i in 0..=G {
                positions.push(f.eval(i as f64 / G as f64, j as f64 / G as f64).unwrap_or(Vec3::ZERO));
            }
        }
        let at = |i: usize, j: usize| base + (j * (G + 1) + i) as u32;
        for j in 0..G {
            for i in 0..G {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
    }
    let tree = TriangleTree::of(&positions, &triangles);
    par::map(sampled.len(), |k| scan.positions.get(sampled[k]).and_then(|&p| tree.nearest(p)).map_or(f64::INFINITY, |(d, _)| d))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A UV sphere of radius `r` with `rings` × `segments` cells, closed, faces outward.
    fn sphere(r: f64, rings: u32, segments: u32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut p = vec![Vec3::new(0.0, 0.0, r)];
        for i in 1..rings {
            let th = std::f64::consts::PI * i as f64 / rings as f64;
            for j in 0..segments {
                let ph = 2.0 * std::f64::consts::PI * j as f64 / segments as f64;
                p.push(Vec3::new(r * th.det_sin() * ph.det_cos(), r * th.det_sin() * ph.det_sin(), r * th.det_cos()));
            }
        }
        p.push(Vec3::new(0.0, 0.0, -r));
        let bottom = (p.len() - 1) as u32;
        let at = |i: u32, j: u32| 1 + (i - 1) * segments + j % segments;
        let mut t = Vec::new();
        for j in 0..segments {
            t.push([0, at(1, j), at(1, j + 1)]);
            t.push([at(rings - 1, j), bottom, at(rings - 1, j + 1)]);
        }
        for i in 1..rings - 1 {
            for j in 0..segments {
                t.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                t.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        (p, t)
    }

    /// A closed box `size` with each side cut into an `n` × `n` grid, two triangles a cell, wound
    /// out of it; its points rounded to f32 as an STL import rounds them.
    fn boxed(size: Vec3, n: usize) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let sides = [
            (Vec3::ZERO, Vec3::new(0.0, size.y, 0.0), Vec3::new(size.x, 0.0, 0.0)),
            (Vec3::new(0.0, 0.0, size.z), Vec3::new(size.x, 0.0, 0.0), Vec3::new(0.0, size.y, 0.0)),
            (Vec3::ZERO, Vec3::new(size.x, 0.0, 0.0), Vec3::new(0.0, 0.0, size.z)),
            (Vec3::new(0.0, size.y, 0.0), Vec3::new(0.0, 0.0, size.z), Vec3::new(size.x, 0.0, 0.0)),
            (Vec3::ZERO, Vec3::new(0.0, 0.0, size.z), Vec3::new(0.0, size.y, 0.0)),
            (Vec3::new(size.x, 0.0, 0.0), Vec3::new(0.0, size.y, 0.0), Vec3::new(0.0, 0.0, size.z)),
        ];
        let mut index: HashMap<[u32; 3], u32> = HashMap::new();
        let (mut p, mut t) = (Vec::new(), Vec::new());
        for (o, u, v) in sides {
            for i in 0..n {
                for j in 0..n {
                    let mut id = |a: usize, b: usize| {
                        let q = o + u * (a as f64 / n as f64) + v * (b as f64 / n as f64);
                        let q = Vec3::new(q.x as f32 as f64, q.y as f32 as f64, q.z as f32 as f64);
                        *index.entry([q.x, q.y, q.z].map(|x| (x as f32).to_bits())).or_insert_with(|| {
                            p.push(q);
                            (p.len() - 1) as u32
                        })
                    };
                    let c = [id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1)];
                    t.push([c[0], c[1], c[2]]);
                    t.push([c[0], c[2], c[3]]);
                }
            }
        }
        (p, t)
    }

    /// A closed slab 0.05 mm thick wrapped at 0.2 mm: its coarse mesh's flips can join the slab's
    /// two sides across it, the scan's other side being within the tolerance. Two flips of one pass
    /// that made the same new side left it four faces, and the patches could not be sewn
    /// ("nonmanifold edge contact"). No side of the coarse mesh has more than two faces, and each
    /// patch side is used by exactly two patches.
    #[test]
    fn a_wall_thinner_than_the_tolerance_leaves_no_side_of_more_than_two_faces() {
        let (p, t) = boxed(Vec3::new(40.0, 30.0, 0.05), 40);
        let scan = Scan::new(&p, &t);
        let w = wrap(&scan, &Settings { tolerance: 0.2, ..Settings::default() }).expect("wrapped");
        assert!(overfull_side(&w.coarse.positions, &w.coarse.triangles).is_none(), "a side of more than two faces");
        let key = |q: Vec3| [q.x, q.y, q.z].map(|x| (x * 1e6).round() as i64);
        let mut uses: HashMap<([i64; 3], [i64; 3], [i64; 3]), usize> = HashMap::new();
        for f in &w.faces {
            let at = |u: f64, v: f64| f.eval(u, v).unwrap_or(Vec3::ZERO);
            for (a, b, m) in [
                ((0.0, 0.0), (1.0, 0.0), (0.5, 0.0)),
                ((1.0, 0.0), (1.0, 1.0), (1.0, 0.5)),
                ((1.0, 1.0), (0.0, 1.0), (0.5, 1.0)),
                ((0.0, 1.0), (0.0, 0.0), (0.0, 0.5)),
            ] {
                let (ka, kb) = (key(at(a.0, a.1)), key(at(b.0, b.1)));
                *uses.entry((ka.min(kb), ka.max(kb), key(at(m.0, m.1)))).or_default() += 1;
            }
        }
        assert!(uses.values().all(|&n| n == 2), "sides used other than twice: {:?}", uses.values().filter(|&&n| n != 2).collect::<Vec<_>>());
    }

    #[test]
    fn a_held_reduction_stays_within_its_budget_and_goes_far() {
        let (p, t) = sphere(20.0, 60, 120);
        let scan = Scan::new(&p, &t);
        let tree = TriangleTree::of(&p, &t);
        let (r, capped, _, _, _) = reduce_once(&scan, &tree, &vec![0.1; p.len()], usize::MAX).expect("reduce");
        assert!(!capped);
        // Every coarse point lies within its budget of the scan, by the guard.
        let worst = r.positions.iter().map(|q| tree.nearest(*q).map_or(f64::INFINITY, |(d, _)| d)).fold(0.0, f64::max);
        assert!(worst <= 0.1 + 1e-9, "a coarse point {worst} mm off the scan");
        // Chord sag on R 20 within 0.1 mm allows edges of about 2·sqrt(2·20·0.1) = 4 mm: far fewer
        // triangles than the 14,160 of the input.
        assert!(r.triangles.len() < 3_000, "{} triangles", r.triangles.len());
    }

    #[test]
    fn a_side_that_would_turn_back_is_kept_straight() {
        let (a, b) = (Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
        assert!(in_order(a, Vec3::new(3.0, 1.0, 0.0), Vec3::new(7.0, 1.0, 0.0), b));
        // Inner points swapped (a loop), past an end (a cusp), or far off the chord: refused.
        assert!(!in_order(a, Vec3::new(7.0, 1.0, 0.0), Vec3::new(3.0, 1.0, 0.0), b));
        assert!(!in_order(a, Vec3::new(-1.0, 1.0, 0.0), Vec3::new(7.0, 1.0, 0.0), b));
        assert!(!in_order(a, Vec3::new(3.0, 30.0, 0.0), Vec3::new(7.0, 1.0, 0.0), b));
        assert!(!in_order(a, a, a, a));
    }

    #[test]
    fn a_cap_on_the_rim_is_mended_until_every_patch_corner_is_fair() {
        // The scan: the plane z = 0 over 40 × 40 mm, 1 mm cells.
        let n = 41u32;
        let p: Vec<Vec3> = (0..n * n).map(|k| Vec3::new(f64::from(k % n), f64::from(k / n), 0.0)).collect();
        let mut t = Vec::new();
        for j in 0..n - 1 {
            for i in 0..n - 1 {
                let at = |i: u32, j: u32| j * n + i;
                t.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                t.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        let scan = Scan::new(&p, &t);
        let under = Under { scan: &scan, tree: TriangleTree::of(&p, &t) };
        // The coarse mesh: the square fanned round its middle E, with F 0.4 mm inside its lower
        // side, so A B F is a cap of 178° on the rim (its patches' corners 1.1° and 177.7°).
        let (a, b, c, d, e, f) = (0u32, 1, 2, 3, 4, 5);
        let mut q = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(40.0, 0.0, 0.0),
            Vec3::new(40.0, 40.0, 0.0),
            Vec3::new(0.0, 40.0, 0.0),
            Vec3::new(20.0, 20.0, 0.0),
            Vec3::new(20.0, 0.4, 0.0),
        ];
        let mut tris = vec![[a, b, f], [a, f, e], [f, b, e], [b, c, e], [c, d, e], [d, a, e]];
        assert!(unfair(&under, tris[0].map(|i| q[i as usize])) > 0.0, "the cap starts unfair");
        let left = fair_corners(&mut q, &mut tris, &under, 0.1, usize::MAX);
        assert_eq!(left, 0, "{tris:?}");
        for tri in &tris {
            let c = tri.map(|i| q[i as usize]);
            assert!(unfair(&under, c) == 0.0, "{tri:?}: corners {}", unfair(&under, c).to_degrees());
            assert!(unit_normal(c).is_some_and(|m| m.z > 0.99), "{tri:?} turned over");
        }
        // The rim stays: the square's corners where they were, its area all covered.
        assert_eq!(&q[..4], &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(40.0, 0.0, 0.0), Vec3::new(40.0, 40.0, 0.0), Vec3::new(0.0, 40.0, 0.0)]);
        let area: f64 =
            tris.iter().map(|tri| 0.5 * (q[tri[1] as usize] - q[tri[0] as usize]).cross(q[tri[2] as usize] - q[tri[0] as usize]).len()).sum();
        assert!((area - 1600.0).abs() < 1e-9, "area {area}");
    }

    #[test]
    fn a_face_of_three_points_in_a_row_is_flipped_away() {
        // A square 10 × 10 split by a diagonal into a fair face and, beside it, a face whose third
        // point lies 0.001 off the diagonal: the flip leaves no degenerate face.
        let p = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(10.0, 10.0, 0.0),
            Vec3::new(5.0, 5.001, 0.0),
            Vec3::new(0.0, 10.0, 0.0),
        ];
        let t = vec![[0, 1, 2], [0, 2, 3], [0, 3, 4], [3, 2, 4]];
        let scan = Scan::new(&p, &t);
        let under = Under { scan: &scan, tree: TriangleTree::of(&p, &t) };
        let (mut q, mut f) = (p.clone(), t.clone());
        tidy(&mut q, &mut f, &under, 0.2, false);
        let worst = f.iter().map(|tri| shape(tri.map(|i| q[i as usize]))).fold(1.0, f64::min);
        assert!(worst >= DEGENERATE, "{f:?}: worst shape {worst}");
    }

    #[test]
    fn a_point_in_a_row_on_a_rounded_edge_is_collapsed() {
        // A strip folded 90° along x = 0 (two faces meeting at the fold), with an extra point on
        // the fold making a face of three points in a row: no flip mends it (the flipped side would
        // cut the corner), a collapse does.
        let p = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 10.0, 0.0),
            Vec3::new(0.0, 5.0005, 0.0),
            Vec3::new(5.0, 5.0, 0.0),
            Vec3::new(0.0, 5.0, 5.0),
        ];
        let t = vec![[0, 3, 1], [0, 1, 2], [0, 2, 4], [2, 1, 4]];
        let scan = Scan::new(&p, &t);
        let under = Under { scan: &scan, tree: TriangleTree::of(&p, &t) };
        let mut f = t.clone();
        assert!(collapse_degenerate(&p, &mut f, &under, 0.2));
        let worst = f.iter().map(|tri| shape(tri.map(|i| p[i as usize]))).fold(1.0, f64::min);
        assert!(worst >= DEGENERATE, "{f:?}: worst shape {worst}");
    }

    #[test]
    fn a_cap_on_a_rounded_edge_is_taken_out_without_moving_anything() {
        // The folded strip of the collapse test: the face with its third point on the fold goes,
        // the face across the fold is split there; same area, no degenerate face, still closed
        // round the point (each side of the new faces used by two faces or on the rim).
        let p = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 10.0, 0.0),
            Vec3::new(0.0, 5.0005, 0.0),
            Vec3::new(5.0, 5.0, 0.0),
            Vec3::new(0.0, 5.0, 5.0),
        ];
        let mut f = vec![[0, 3, 1], [0, 1, 2], [0, 2, 4], [2, 1, 4]];
        let area = |f: &[[u32; 3]]| -> f64 {
            f.iter().map(|t| (p[t[1] as usize] - p[t[0] as usize]).cross(p[t[2] as usize] - p[t[0] as usize]).len() / 2.0).sum()
        };
        let before = area(&f);
        assert!(remove_caps(&p, &mut f, 0.2));
        let worst = f.iter().map(|tri| shape(tri.map(|i| p[i as usize]))).fold(1.0, f64::min);
        assert!(worst >= DEGENERATE, "{f:?}: worst shape {worst}");
        assert!((area(&f) - before).abs() < 1e-3, "area {} against {before}", area(&f));
        assert!(edge_faces(&f).values().all(|v| v.len() <= 2));
    }

    /// A flat net on the unit grid is regular, and still is with the second point of row 1 moved
    /// past the third (x 2.5 where the third is at 2): at any v the surface's row is the rows'
    /// Bernstein blend, whose second point's x is 1 + 1.5 · 3v(1 − v)² ≤ 1.67 < 2, so S_u keeps
    /// running +x and S_u × S_v keeps +z (the old row-and-column test refused this patch). The
    /// bicubic of the bilinear map over the dart (0, 0), (10, 0), (2, 2), (0, 10) folds: S_u × S_v
    /// is 10 × 10 = +100 along z at (0, 0) and (2, −8) × (−8, 2) = −60 at (1, 1).
    #[test]
    fn a_net_regular_where_its_normal_never_vanishes() {
        let flat: [Vec3; 16] = std::array::from_fn(|k| Vec3::new((k % 4) as f64, (k / 4) as f64, 0.0));
        let mut doubled = flat;
        doubled[5] = Vec3::new(2.5, 1.0, 0.0);
        let [p00, p10, p11, p01] = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(2.0, 2.0, 0.0), Vec3::new(0.0, 10.0, 0.0)];
        let dart: [Vec3; 16] = std::array::from_fn(|k| {
            let (u, v) = ((k % 4) as f64 / 3.0, (k / 4) as f64 / 3.0);
            p00 * ((1.0 - u) * (1.0 - v)) + p10 * (u * (1.0 - v)) + p11 * (u * v) + p01 * ((1.0 - u) * v)
        });
        assert_eq!(regular_nets(&[flat, doubled, dart]), [true, true, false]);
    }

    /// A point 0.2 off the scan, with room for 0.5 of movement, goes onto it; with room for 0.05
    /// (a sliver's), it moves 0.05 toward it; with no place on the scan it stays.
    #[test]
    fn a_point_moves_onto_the_scan_no_farther_than_its_patches_allow() {
        let (p, on) = (Vec3::new(0.0, 0.0, 0.0), Some(Vec3::new(0.0, 0.0, 0.2)));
        assert_eq!(placed_within(p, on, 0.5), Vec3::new(0.0, 0.0, 0.2));
        assert!((placed_within(p, on, 0.05).z - 0.05).abs() < 1e-12);
        assert_eq!(placed_within(p, None, 0.05), p);
    }

    /// A box 10 mm across and a speck 0.1 mm across apart from it: the speck goes, the box stays
    /// whole; so does a speck that touches the box at one corner; a speck alone (no larger piece)
    /// is left as it is.
    #[test]
    fn a_speck_apart_from_the_part_is_no_part_of_it() {
        let cube = |at: Vec3, size: f64| -> (Vec<Vec3>, Vec<[u32; 3]>) {
            let p: Vec<Vec3> = (0..8).map(|k| at + Vec3::new(f64::from(k & 1), f64::from((k >> 1) & 1), f64::from((k >> 2) & 1)) * size).collect();
            let t = vec![
                [0, 2, 1],
                [1, 2, 3],
                [4, 5, 6],
                [5, 7, 6],
                [0, 1, 4],
                [1, 5, 4],
                [2, 6, 3],
                [3, 6, 7],
                [0, 4, 2],
                [2, 4, 6],
                [1, 3, 5],
                [3, 7, 5],
            ];
            (p, t)
        };
        let (mut positions, mut triangles) = cube(Vec3::new(0.0, 0.0, 0.0), 10.0);
        let (p2, t2) = cube(Vec3::new(20.0, 0.0, 0.0), 0.1);
        let base = positions.len() as u32;
        positions.extend(p2);
        triangles.extend(t2.iter().map(|t| t.map(|v| v + base)));
        without_specks(&positions, &mut triangles, 1.0);
        assert_eq!(triangles.len(), 12, "the box's twelve triangles, none of the speck's");
        assert!(triangles.iter().all(|t| t.iter().all(|&v| v < base)));
        // A speck touching the box at one corner (sharing its vertex) goes too.
        let (mut positions, mut triangles) = cube(Vec3::new(0.0, 0.0, 0.0), 10.0);
        let (p3, t3) = cube(Vec3::new(10.0, 10.0, 10.0), 0.1);
        let base = positions.len() as u32;
        positions.extend(p3.into_iter().skip(1));
        // The speck's first corner is the box's last (10, 10, 10), vertex 7.
        triangles.extend(t3.iter().map(|t| t.map(|v| if v == 0 { 7 } else { v - 1 + base })));
        without_specks(&positions, &mut triangles, 1.0);
        assert_eq!(triangles.len(), 12, "a speck on one corner of the box is no part of it");
        let (sp, mut st) = cube(Vec3::new(0.0, 0.0, 0.0), 0.1);
        without_specks(&sp, &mut st, 1.0);
        assert_eq!(st.len(), 12, "a speck alone stays");
    }

    /// A square net bends as before; a net 10 long along u and 1 along v bends along v 100 times
    /// as stiffly and along u a hundredth as stiffly, its twist as before; a net 100 by 1 is held at
    /// the same 100; a net with a side of no length is weighed as a square one.
    #[test]
    fn a_long_thin_net_bends_stiffly_along_its_short_sides() {
        let grid = |lu: f64, lv: f64| -> [Vec3; 16] { std::array::from_fn(|k| Vec3::new(lu * (k % 4) as f64 / 3.0, lv * (k / 4) as f64 / 3.0, 0.0)) };
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= 1e-9 * y.abs().max(1.0));
        assert!(near(bend_shape(&grid(4.0, 4.0)), [1.0, 1.0, 1.0]));
        assert!(near(bend_shape(&grid(10.0, 1.0)), [0.01, 100.0, 1.0]));
        assert!(near(bend_shape(&grid(100.0, 1.0)), [0.01, 100.0, 1.0]));
        assert!(near(bend_shape(&grid(0.0, 1.0)), [1.0, 1.0, 1.0]));
    }

    /// The time of the nets' checks on a wrap's nets (`SOLIDCRAFT_WRAP_NETS=…`, one net a line, 16
    /// points u fastest): regular alone, and regular and not curled. Run by hand.
    #[test]
    #[ignore = "reads a wrap's nets from SOLIDCRAFT_WRAP_NETS; run by hand"]
    fn net_check_times() {
        let Ok(path) = std::env::var("SOLIDCRAFT_WRAP_NETS") else { return };
        let nets: Vec<[Vec3; 16]> = std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let v: Vec<f64> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                (v.len() == 48).then(|| std::array::from_fn(|k| Vec3::new(v[3 * k], v[3 * k + 1], v[3 * k + 2])))
            })
            .collect();
        let t = std::time::Instant::now();
        let regular = regular_nets(&nets);
        let regular_s = t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        let uncurled = uncurled_nets(&nets);
        let uncurled_s = t.elapsed().as_secs_f64();
        eprintln!(
            "{} nets: regular {:.2} s ({} not), regular and not curled {:.2} s ({} not)",
            nets.len(),
            regular_s,
            regular.iter().filter(|ok| !**ok).count(),
            uncurled_s,
            uncurled.iter().filter(|ok| !**ok).count()
        );
    }

    /// Two patches of a rim's wrap (`runs/ring-rim-80.txt`, nets 66 and 8, 2026-12-08). Both are
    /// regular. Net 66's 1.18 mm side turns back on itself at radius 0.0001 mm (0.00009 of the
    /// side), and the kernel's check of the wrap failed at that side; net 8 bends no tighter than
    /// 0.027 mm on a 3.17 mm side (0.0085). So 66 curls and is mended; 8 is kept as it is.
    #[test]
    fn a_patch_whose_side_turns_back_on_itself_is_mended() {
        let curled = [
            Vec3::new(-273.043749423633, -137.30011312796825, 445.8334963734824),
            Vec3::new(-274.3400941156741, -134.92432943606732, 448.06857367468723),
            Vec3::new(-275.9213319703748, -132.4064076359568, 450.463332458137),
            Vec3::new(-278.08169845246954, -129.98841389622365, 453.08394409045286),
            Vec3::new(-273.00091932158693, -134.78131225640402, 446.88265836358374),
            Vec3::new(-274.3972168271942, -133.25274061079224, 448.83010020725214),
            Vec3::new(-275.9991846151959, -131.667835995497, 450.8359751855793),
            Vec3::new(-277.99459975399276, -130.1813275926717, 452.96066399538245),
            Vec3::new(-273.1653679831146, -131.94921721592092, 447.97797795457416),
            Vec3::new(-274.53861820798454, -131.19825373729145, 449.6200696074999),
            Vec3::new(-276.0383158349837, -130.47676242750455, 451.2193460474982),
            Vec3::new(-277.74577953617944, -129.85213548228015, 452.83039730158225),
            Vec3::new(-273.33987821971493, -129.28055747468946, 449.0658782454419),
            Vec3::new(-274.62901000338064, -129.1421931386855, 450.39409005629216),
            Vec3::new(-275.9653663089103, -129.11910611005038, 451.5782383066289),
            Vec3::new(-277.3238074120378, -129.1913515980702, 452.6671223536612),
        ];
        let kept = [
            Vec3::new(-238.56162864421046, -126.95604781024018, 422.57880019894003),
            Vec3::new(-239.95516084882357, -126.78890089326843, 424.7692579671825),
            Vec3::new(-244.02103172291666, -124.42139784280101, 423.92691237351085),
            Vec3::new(-244.76475707190187, -128.73410185020182, 431.68935342493984),
            Vec3::new(-239.68346264454024, -126.16015973761996, 423.91189518112463),
            Vec3::new(-240.9472955858728, -127.22373139936896, 426.4470362139759),
            Vec3::new(-243.35888831554195, -126.190325468969, 426.92352353471165),
            Vec3::new(-245.0577914639582, -126.44915793585825, 428.94585226928206),
            Vec3::new(-241.2909758512375, -124.88635157175227, 425.54390299791663),
            Vec3::new(-242.47207006231525, -125.40446184245572, 427.0354271268751),
            Vec3::new(-243.78128136663884, -125.21797020382726, 427.84281323534367),
            Vec3::new(-245.18773239245908, -125.22053177369035, 428.48976875437984),
            Vec3::new(-242.35774052761417, -124.04652994204463, 427.57063832246763),
            Vec3::new(-243.53495992976008, -124.26305430242174, 427.84234103004246),
            Vec3::new(-244.2914351859548, -124.39444279090455, 428.421619929197),
            Vec3::new(-245.17653181068235, -124.74739824593502, 428.8485693451201),
        ];
        assert_eq!(regular_nets(&[curled, kept]), [true, true]);
        assert_eq!(sound_nets(&[curled, kept]), [false, true]);
    }

    /// Two triangles a (0, 0), b (10, 0), c (-6, -12) and b, a, d (0, 1), sharing a b, make a
    /// concave quad a d b c: its corner at a is the sum of their angles there, 116.6° + 90° =
    /// 206.6° (the angle between its sides there reads 153.4°), so they are not paired. With c
    /// at (5, -6) and d at (5, 6) the quad is a rhombus (corners 100.4° and 79.6°) and they are.
    #[test]
    fn two_triangles_making_a_concave_quad_are_not_paired() {
        let at = |x: f64, y: f64| Vec3::new(x, y, 0.0);
        let concave = [at(0.0, 0.0), at(10.0, 0.0), at(-6.0, -12.0), at(0.0, 1.0)];
        let tris = [[0u32, 1, 2], [1, 0, 3]];
        assert_eq!(pairs(&concave, &tris), [None, None]);
        let rhombus = [at(0.0, 0.0), at(10.0, 0.0), at(5.0, -6.0), at(5.0, 6.0)];
        assert!(pairs(&rhombus, &tris).iter().all(Option::is_some));
    }

    #[test]
    fn an_obtuse_triangle_meets_its_quads_away_from_its_middle() {
        // A 150° triangle: at its middle one quad's corner is near 180°; the chosen point is better.
        let (a, b, c) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(5.0 + 10.0, 2.0, 0.0));
        let g = inner_point(a, b, c);
        let worst = |g: Vec3| {
            let (mab, mbc, mca) = ((a + b) / 2.0, (b + c) / 2.0, (c + a) / 2.0);
            [[a, mab, g, mca], [b, mbc, g, mab], [c, mca, g, mbc]]
                .iter()
                .flat_map(|q| {
                    (0..4).map(move |k| {
                        let (u, v) = (q[(k + 1) % 4] - q[k], q[(k + 3) % 4] - q[k]);
                        (u.dot(v) / (u.len() * v.len())).clamp(-1.0, 1.0).det_acos().to_degrees()
                    })
                })
                .fold(0.0, f64::max)
        };
        assert!(worst(g) < worst((a + b + c) / 3.0), "{} against {}", worst(g), worst((a + b + c) / 3.0));
    }

    #[test]
    fn the_patches_come_piece_by_piece() {
        // Two separate triangles' fans: the walk finishes one piece before it starts the other.
        let t = [[0, 1, 2], [10, 11, 12], [0, 2, 3], [10, 12, 13], [0, 3, 1]];
        let order = walked(&t);
        assert_eq!(order.len(), 5);
        let first_piece: Vec<bool> = order.iter().map(|&k| t[k][0] == 0).collect();
        assert_eq!(first_piece, [true, true, true, false, false]);
    }

    #[test]
    fn a_sphere_wraps_within_its_tolerance_with_far_fewer_patches_than_triangles() {
        let (p, t) = sphere(20.0, 60, 120);
        let scan = Scan::new(&p, &t);
        let w = wrap(&scan, &Settings { tolerance: 0.1, ..Settings::default() }).expect("wrap");
        // Three patches to a triangle, four to a pair of them.
        let n = w.coarse.triangles.len();
        assert!((2 * n..=3 * n).contains(&w.faces.len()), "{} patches on {n} triangles", w.faces.len());
        assert!(w.scan_to_patches.within >= 0.99, "{:?}", w.scan_to_patches);
        // A UV sphere's cells are needles near its poles, which the held reduction will not make
        // worse ([`crate::reduce::reduce_held`]): still far below 3 × the 14,160 triangles.
        assert!(w.faces.len() < 10_000, "{} patches", w.faces.len());
    }

    #[test]
    fn noise_averages_out_in_the_patches() {
        // The sphere with 0.05 mm of noise along the normals, wrapped to 0.2 mm: the patches lie
        // nearer the true sphere than the noisy scan does (least squares, not interpolation).
        let (mut p, t) = sphere(20.0, 60, 120);
        let mut seed = 12345u64;
        for q in p.iter_mut() {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let n = ((seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 0.1; // uniform ±0.05
            let len = q.len();
            *q = *q * ((len + n) / len);
        }
        let scan = Scan::new(&p, &t);
        let w = wrap(&scan, &Settings { tolerance: 0.2, ..Settings::default() }).expect("wrap");
        let mut worst = 0.0f64;
        let mut sum = 0.0;
        let mut count = 0.0;
        for f in &w.faces {
            for (u, v) in [(0.5, 0.5), (0.25, 0.75), (0.75, 0.25)] {
                let q = f.eval(u, v).expect("eval");
                let e = (q.len() - 20.0).abs();
                worst = worst.max(e);
                sum += e * e;
                count += 1.0;
            }
        }
        let rms = (sum / count).sqrt();
        // The scan's own rms off the sphere is 0.05 / sqrt(3) ≈ 0.029 mm.
        assert!(rms < 0.029, "patch rms {rms} off the true sphere (worst {worst})");
    }

    /// The cap bounds the wrap: a sphere R 20 at 0.01 mm, whose coarse mesh wants far more than 600
    /// patches, is wrapped with 600 at most. (Whether those meet the tolerance is the fit's: the
    /// scan's points lie on the sphere, and a bicubic patch 8° across, as 600 make, is off its arc
    /// by about R (θ / 2)^6 ≈ 3e-6 mm, so a network fitted to them may well meet it.)
    #[test]
    fn the_most_patches_bound_the_wrap() {
        let (p, t) = sphere(20.0, 60, 120);
        let scan = Scan::new(&p, &t);
        let w = wrap(&scan, &Settings { tolerance: 0.01, max_patches: 600, ..Settings::default() }).expect("wrap");
        assert!(w.coarse.capped, "{:?}", w.coarse);
        assert!(w.faces.len() <= 600, "{} patches", w.faces.len());
        // At 0.01 mm a sphere of R 20 asks for far more than 600 patches.
        assert!(w.coarse.wanted > 600, "wants {}", w.coarse.wanted);
    }

    #[test]
    fn hostile_input_is_refused() {
        let scan = Scan::new(&[], &[]);
        assert!(wrap(&scan, &Settings::default()).is_err());
        let (p, t) = sphere(5.0, 8, 16);
        let scan = Scan::new(&p, &t);
        for tol in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(wrap(&scan, &Settings { tolerance: tol, ..Settings::default() }).is_err());
        }
        assert!(wrap(&scan, &Settings { share: 1.5, ..Settings::default() }).is_err());
    }

    /// The blob below with bumps three times as fine (21 to 39 across), 0.05 mm of noise, wrapped
    /// at 0.05 mm with the patches capped at 2,000. Its triangles fall as about 1 / scale² of the
    /// budgets the cap scales them by; corrected by 1 / scale, the tries swung between 590 and
    /// 5,800 patches and the wrap kept 590 (12.7 % of the scan within the tolerance). It lays at least
    /// 85 % of the cap.
    #[test]
    fn a_capped_wrap_lays_nearly_as_many_patches_as_its_cap() {
        let (mut p, t) = sphere(20.0, 180, 360);
        for q in p.iter_mut() {
            let r = q.len();
            let th = (q.z / r).clamp(-1.0, 1.0).det_acos();
            let ph = q.y.det_atan2(q.x);
            let k = 1.0
                + 0.06 * (21.0 * th).det_sin() * (27.0 * ph).det_cos()
                + 0.04 * (33.0 * ph).det_sin() * th.det_sin()
                + 0.03 * (39.0 * th).det_cos();
            let i = (q.x * 1000.0).to_bits() ^ (q.y * 977.0).to_bits() ^ (q.z * 1013.0).to_bits();
            let noise = ((i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 0.05;
            *q = *q * k + *q / r * noise;
        }
        let scan = Scan::new(&p, &t);
        let w = wrap(&scan, &Settings { tolerance: 0.05, max_patches: 2000, ..Settings::default() }).expect("wrapped");
        assert!(w.coarse.capped, "{:?}", w.coarse.rounds);
        assert!((1700..=2000).contains(&w.faces.len()), "{} patches for a cap of 2,000", w.faces.len());
    }

    /// A closed blob (a sphere R 20 with bumps of 6, 4 and 3 % of its radius, seven to thirteen
    /// across, and 0.02 mm of noise), 115,000 triangles, wrapped at 0.05 mm with the patches capped
    /// at 2,000, so how well each is fitted, not how many there are, decides how much of the scan
    /// they hold. Each patch fitted alone (its sides fitted first from a line of places along each,
    /// its corners on the scan's nearest point) held 97.9 % of it; the network fitted at once holds
    /// 99.5 %, the share other tools reach on a car rim at the same patch count, and no patch
    /// folds (the wrap is certified regular when it is sewn).
    #[test]
    fn the_whole_network_fitted_at_once_holds_the_scan_at_a_capped_patch_count() {
        let (mut p, t) = sphere(20.0, 120, 240);
        for q in p.iter_mut() {
            let r = q.len();
            let th = (q.z / r).clamp(-1.0, 1.0).det_acos();
            let ph = q.y.det_atan2(q.x);
            let k =
                1.0 + 0.06 * (7.0 * th).det_sin() * (9.0 * ph).det_cos() + 0.04 * (11.0 * ph).det_sin() * th.det_sin() + 0.03 * (13.0 * th).det_cos();
            let i = (q.x * 1000.0).to_bits() ^ (q.y * 977.0).to_bits() ^ (q.z * 1013.0).to_bits();
            let noise = ((i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 0.07;
            *q = *q * k + *q / r * noise;
        }
        let scan = Scan::new(&p, &t);
        let w = wrap(&scan, &Settings { tolerance: 0.05, max_patches: 2000, ..Settings::default() }).expect("wrapped");
        assert!(w.faces.len() <= 2000, "{} patches", w.faces.len());
        assert!(w.scan_to_patches.within >= 0.995, "within {}", w.scan_to_patches.within);
        let nets: Vec<[Vec3; 16]> =
            w.faces.iter().map(|f| std::array::from_fn(|k| crate::surface_edit::points(f).get(k).copied().unwrap_or(Vec3::ZERO))).collect();
        assert!(regular_nets(&nets).iter().all(|ok| *ok), "a patch folds");
    }

    /// A ball of radius 20 with bumps 0.3 mm high every 3 mm or so, `n` × `n` cells: more detail
    /// than the most patches can follow within 0.2 mm, so a wrap of it is capped.
    fn bumpy_ball(n: u32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let (mut p, t) = sphere(20.0, n, n);
        for q in &mut p {
            let (th, ph) = ((q.z / 20.0).clamp(-1.0, 1.0).det_acos(), q.y.det_atan2(q.x));
            *q = *q * (1.0 + 0.015 * (19.0 * th).det_sin() * (38.0 * ph).det_sin());
        }
        (p, t)
    }

    /// A tolerance far out of a wrap's reach is found before the wrap's own work, by the scan
    /// reduced within it: a ball of 125,000 triangles with 0.3 mm bumps asked for a ten thousandth
    /// of a millimetre keeps nearly every triangle (three patches each, over four times the most
    /// a wrap may have), and is given thinned, with the patches that asks for; asked for a
    /// twentieth of a millimetre, or as a scan too small to ask for that many, it is not.
    #[test]
    fn a_tolerance_far_out_of_reach_is_found_by_thinning_the_scan() {
        let (p, t) = bumpy_ball(250);
        let scan = Scan::new(&p, &t);
        let far = thinned(&scan, &Settings { tolerance: 1e-4, ..Settings::default() }).expect("out of reach");
        assert!(far.wanted > THIN_OVER * MOST_HELD, "{} patches", far.wanted);
        assert!(far.triangles.len() <= t.len() && !far.triangles.is_empty());
        assert!(thinned(&scan, &Settings { tolerance: 0.05, ..Settings::default() }).is_none(), "within reach");
        let (p, t) = bumpy_ball(60);
        assert!(
            thinned(&Scan::new(&p, &t), &Settings { tolerance: 1e-4, ..Settings::default() }).is_none(),
            "too few triangles to ask for that many"
        );
    }

    /// The triangles of a binary STL file, each with its own three points.
    fn binary_stl(path: &str) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let bytes = std::fs::read(path).expect("the scan file");
        let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
        let (mut p, mut t) = (Vec::with_capacity(3 * count), Vec::with_capacity(count));
        for k in 0..count {
            let at = 84 + 50 * k + 12;
            let f = |i: usize| f64::from(f32::from_le_bytes(bytes[at + 4 * i..at + 4 * i + 4].try_into().unwrap()));
            let base = p.len() as u32;
            for c in 0..3 {
                p.push(Vec3::new(f(3 * c), f(3 * c + 1), f(3 * c + 2)));
            }
            t.push([base, base + 1, base + 2]);
        }
        (p, t)
    }

    /// A sheet 100 mm square, gently domed, 60 cells a side, with one cell in every fifth row and
    /// column left out: 144 pinholes.
    fn pinholed_sheet() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let n = 60u32;
        let step = 100.0 / f64::from(n);
        let mut p = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                let (x, y) = (f64::from(i) * step, f64::from(j) * step);
                p.push(Vec3::new(x, y, 4.0 * ((x - 50.0) / 50.0).det_powi(2) + 4.0 * ((y - 50.0) / 50.0).det_powi(2)));
            }
        }
        let mut t = Vec::new();
        for j in 0..n {
            for i in 0..n {
                if i % 5 == 2 && j % 5 == 2 {
                    continue;
                }
                let a = j * (n + 1) + i;
                t.push([a, a + 1, a + n + 2]);
                t.push([a, a + n + 2, a + n + 1]);
            }
        }
        (p, t)
    }

    /// A scan's holes each keep a ring of triangles round them whatever the budgets, so a scan of
    /// many cannot come under a small cap (scan audit, rank 39: a 4 m scan of 1,219 holes). The
    /// tries stop once the count stops falling and the held mesh is kept, over the cap, every hole
    /// still in it: not the unheld reduction to the cap, which lay 65 mm off that scan.
    #[test]
    fn a_scan_of_many_holes_keeps_its_held_reduction_over_the_cap() {
        let (p, t) = pinholed_sheet();
        let scan = Scan::new(&p, &t);
        let tree = TriangleTree::of(&p, &t);
        let cap = 300;
        let budget = vec![START * 0.2; p.len()];
        let (r, capped, _, _, reductions) = reduce_once(&scan, &tree, &budget, cap).expect("reduce");
        assert!(capped && patches_laid(&r.positions, &r.triangles) > cap, "held over the cap: {} patches", patches_laid(&r.positions, &r.triangles));
        assert!(reductions <= 4, "the tries stop when the count does: {reductions}");
        let rings = crate::holes::survey(&Scan::new(&r.positions, &r.triangles)).rings;
        assert_eq!(rings.iter().filter(|r| !r.rim).count(), 144, "every hole is still a hole");
        assert!(r.triangles.len() < t.len() / 3, "and it is reduced: {} of {}", r.triangles.len(), t.len());
    }

    /// How many times a wrap reduces the scan and how long that takes (scan audit, rank 14: the
    /// sweep's timeouts). Not a check: a timing to compare builds on one machine, on a bumpy ball of
    /// 125,000 triangles (`SOLIDCRAFT_WRAP_BALL`: its cells a side, 250), or on the binary STL
    /// `SOLIDCRAFT_WRAP_STL` names (welded first, as an
    /// import welds it); with `SOLIDCRAFT_WRAP_WHOLE` set, the whole wrap too:
    /// `cargo test -p solidcraft-scan --lib wrap_reduction_times -- --ignored --nocapture`.
    #[test]
    #[ignore = "a timing, run by hand"]
    fn wrap_reduction_times() {
        let (p, t) = match std::env::var("SOLIDCRAFT_WRAP_STL") {
            Ok(path) => {
                let (p, t) = binary_stl(&path);
                let rep = welded(&p);
                let mut id = vec![u32::MAX; p.len()];
                let mut kept = Vec::new();
                for (v, &r) in rep.iter().enumerate() {
                    if r as usize == v {
                        id[v] = kept.len() as u32;
                        kept.push(p[v]);
                    }
                }
                let t: Vec<[u32; 3]> =
                    t.iter().map(|c| c.map(|v| id[rep[v as usize] as usize])).filter(|c| c[0] != c[1] && c[1] != c[2] && c[2] != c[0]).collect();
                (kept, t)
            }
            Err(_) => bumpy_ball(std::env::var("SOLIDCRAFT_WRAP_BALL").ok().and_then(|n| n.parse().ok()).unwrap_or(250)),
        };
        let scan = Scan::new(&p, &t);
        // The most patches: the default, or what `SOLIDCRAFT_WRAP_PATCHES` says (the ball wants about
        // 1,650 at 0.2 mm, so 600 caps it).
        let most = std::env::var("SOLIDCRAFT_WRAP_PATCHES").ok().and_then(|n| n.parse().ok());
        let settings = Settings { max_patches: most.unwrap_or(Settings::default().max_patches), ..Settings::default() };
        let s = |from: std::time::Instant| from.elapsed().as_secs_f64();
        let from = std::time::Instant::now();
        let tree = TriangleTree::of(&p, &t);
        println!("{} triangles, {} points; the scan's tree {:.1} s", t.len(), p.len(), s(from));
        let budget = vec![START * settings.tolerance; p.len()];
        let from = std::time::Instant::now();
        let (r, capped, scale, wanted, reductions) = reduce_once(&scan, &tree, &budget, settings.max_patches).expect("reduce");
        println!(
            "one round's reducing: {:.1} s, {reductions} reductions, {} triangles left (capped {capped}, budgets × {scale:.2}, {wanted} patches wanted of {})",
            s(from),
            r.triangles.len(),
            settings.max_patches
        );
        let worst = par::map(r.positions.len(), |k| tree.nearest(r.positions[k]).map_or(f64::INFINITY, |(d, _)| d)).into_iter().fold(0.0, f64::max);
        println!("its points lie within {worst:.3} mm of the scan (budgets {:.3})", START * settings.tolerance * scale);
        // What holds a reduction that will not come under the cap: with `SOLIDCRAFT_WRAP_REFUSED`
        // a scale, the scan reduced with every budget that many times as large, the collapses
        // each rule refused, and what the mesh left is made of.
        if let Some(scale) = std::env::var("SOLIDCRAFT_WRAP_REFUSED").ok().and_then(|n| n.parse::<f64>().ok()) {
            let from = std::time::Instant::now();
            let loose = vec![START * settings.tolerance * scale; p.len()];
            let held = reduce::Settings { target: 4, max_error: 0.0, keep_rim: true };
            let (r, kept) = reduce::reduce_held_kept(&scan, held, &loose, &tree).expect("reduce");
            println!(
                "budgets × {scale}: {:.1} s, {} triangles left, {} patches; refused {:?}",
                s(from),
                r.triangles.len(),
                patches_laid(&r.positions, &r.triangles),
                kept.refused()
            );
            let mut sides = std::collections::HashMap::<(u32, u32), usize>::new();
            for t in &r.triangles {
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    *sides.entry((a.min(b), a.max(b))).or_default() += 1;
                }
            }
            let mut rim = vec![false; r.positions.len()];
            let mut locked = vec![false; r.positions.len()];
            for (&(a, b), &n) in &sides {
                let mark = if n == 1 {
                    &mut rim
                } else if n > 2 {
                    &mut locked
                } else {
                    continue;
                };
                mark[a as usize] = true;
                mark[b as usize] = true;
            }
            let all = |m: &[bool], t: &[u32; 3]| t.iter().all(|&v| m[v as usize]);
            let any = |m: &[bool], t: &[u32; 3]| t.iter().any(|&v| m[v as usize]);
            println!(
                "left: {} points, {} on the rim, {} on edges of three faces; sides open {}, of three faces {}; triangles with every point on the rim {}, with one or more {}, with one locked {}, with neither {}",
                r.positions.len(),
                rim.iter().filter(|x| **x).count(),
                locked.iter().filter(|x| **x).count(),
                sides.values().filter(|n| **n == 1).count(),
                sides.values().filter(|n| **n > 2).count(),
                r.triangles.iter().filter(|t| all(&rim, t)).count(),
                r.triangles.iter().filter(|t| any(&rim, t)).count(),
                r.triangles.iter().filter(|t| any(&locked, t)).count(),
                r.triangles.iter().filter(|t| !any(&rim, t) && !any(&locked, t)).count(),
            );
            // The pieces of a mesh (joined by shared points): how many, and their triangles.
            let pieces = |points: usize, triangles: &[[u32; 3]]| {
                let mut root: Vec<u32> = (0..points as u32).collect();
                fn find(root: &mut [u32], mut v: u32) -> u32 {
                    while root[v as usize] != v {
                        root[v as usize] = root[root[v as usize] as usize];
                        v = root[v as usize];
                    }
                    v
                }
                for t in triangles {
                    let a = find(&mut root, t[0]);
                    for &v in &t[1..] {
                        let b = find(&mut root, v);
                        root[b as usize] = a;
                    }
                }
                let mut sizes = std::collections::HashMap::<u32, usize>::new();
                for t in triangles {
                    *sizes.entry(find(&mut root, t[0])).or_default() += 1;
                }
                let mut sizes: Vec<usize> = sizes.into_values().collect();
                sizes.sort_unstable_by(|a, b| b.cmp(a));
                let upto = |n: usize| sizes.iter().filter(|s| **s <= n).count();
                format!(
                    "{} pieces: the largest {:?}; of 1 {}, of 3 or fewer {}, of 4 or fewer {}, of 8 or fewer {}, of 20 or fewer {}, of 100 or fewer {}",
                    sizes.len(),
                    &sizes[..sizes.len().min(5)],
                    upto(1),
                    upto(3),
                    upto(4),
                    upto(8),
                    upto(20),
                    upto(100)
                )
            };
            println!("the scan: {}", pieces(p.len(), &t));
            println!("left: {}", pieces(r.positions.len(), &r.triangles));
            // The open edges as loops (rim points joined by open sides): how many, and their sides.
            let loops = |points: usize, triangles: &[[u32; 3]]| {
                let mut sides = std::collections::HashMap::<(u32, u32), usize>::new();
                for t in triangles {
                    for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        *sides.entry((a.min(b), a.max(b))).or_default() += 1;
                    }
                }
                let open: Vec<[u32; 3]> = sides.iter().filter(|(_, n)| **n == 1).map(|(&(a, b), _)| [a, b, b]).collect();
                format!("{} open sides in {}", open.len(), pieces(points, &open))
            };
            println!("the scan's rim: {}", loops(p.len(), &t));
            println!("the rim left: {}", loops(r.positions.len(), &r.triangles));
        }
        if std::env::var("SOLIDCRAFT_WRAP_WHOLE").is_ok() {
            let from = std::time::Instant::now();
            let w = wrap(&scan, &settings).expect("a wrap");
            println!(
                "the whole wrap: {:.1} s, {} rounds, {} reductions, {} patches, {:.1} % within {} mm",
                s(from),
                w.coarse.rounds,
                w.coarse.reductions,
                w.faces.len(),
                100.0 * w.scan_to_patches.within,
                settings.tolerance
            );
        }
    }

    /// A watch that says stop at its `stop_at`-th ask, and counts its asks.
    struct Asks {
        asked: std::sync::atomic::AtomicUsize,
        stop_at: usize,
    }

    impl solidcraft_kernel::watch::Watch for Asks {
        fn cancelled(&self) -> bool {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1 >= self.stop_at
        }
        fn progress(&self, _: &'static str, _: usize, _: usize) {}
    }

    impl Asks {
        fn asked(&self) -> usize {
            self.asked.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    /// Cancel ends a wrap wherever it comes, at the ask that says so (in a reduction, between the
    /// steps of a round), as `Cancelled`; never told, the wrap is the one made unwatched, and it
    /// says its steps as it goes (scan audit #46).
    #[test]
    fn a_cancelled_wrap_stops_at_once_and_an_uncancelled_one_is_the_same() {
        use solidcraft_kernel::watch::watching;
        let (p, t) = sphere(20.0, 60, 120);
        let scan = Scan::new(&p, &t);
        let settings = Settings { tolerance: 0.1, ..Settings::default() };
        let plain = wrap(&scan, &settings).expect("wrap");
        let asks = |stop_at: usize| std::sync::Arc::new(Asks { asked: Default::default(), stop_at });
        let never = asks(usize::MAX);
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let hook: crate::progress::Hook = {
            let heard = heard.clone();
            std::sync::Arc::new(move |stage, _, _| heard.lock().unwrap().push(stage))
        };
        let watched = crate::progress::reporting(hook, || watching(never.clone(), || wrap(&scan, &settings))).expect("wrap");
        let nets = |w: &Wrap| w.faces.iter().flat_map(net_of_bits).collect::<Vec<u64>>();
        assert_eq!(nets(&watched), nets(&plain), "the same patches");
        assert_eq!((&watched.coarse, &watched.scan_to_patches), (&plain.coarse, &plain.scan_to_patches));
        let heard = heard.lock().unwrap();
        for step in ["Auto Surface: reducing the scan, round", "reducing the scan, triangles collapsed", "Auto Surface: laying the patches"] {
            assert!(heard.contains(&step), "{step} said: {:?}", heard.iter().collect::<std::collections::BTreeSet<_>>());
        }
        let all = never.asked();
        assert!(all > 4, "asked {all} times");
        // Told at its first ask, half way and at its last: it stops at that ask, cancelled.
        for stop_at in [1, all / 2, all] {
            let told = asks(stop_at);
            let w = watching(told.clone(), || wrap(&scan, &settings));
            assert_eq!(w.err(), Some(WrapError::Cancelled), "told at ask {stop_at} of {all}");
            assert_eq!(told.asked(), stop_at, "no ask after the one that said stop");
        }
    }

    fn net_of_bits(f: &NurbsSurface) -> Vec<u64> {
        crate::surface_edit::points(f).iter().flat_map(|q| [q.x.to_bits(), q.y.to_bits(), q.z.to_bits()]).collect()
    }
}
