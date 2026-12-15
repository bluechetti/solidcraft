//! A wheel's openings between its spokes, read off the scan seen along the wheel's axis: where the
//! scan, looked through along the axis, has nothing between the hub and the rim. Reconstruct turns
//! a spoked wheel as a whole (the rim and hub with the openings filled); one opening's outline cut
//! through it and patterned round the axis gives the spokes back.

use cad_geom::det::DetMath as _;
use solidcore_record::{Vec2, Vec3};
use solidcraft_geom::prelude::*;

use crate::Scan;
use crate::reconstruct::Axis;

/// One opening: its outline in the plane square to the axis (`x` and `y` there, about the axis),
/// and how far the scan reaches along the axis either way of the axis's point.
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    pub outline: Vec<Vec2>,
    pub x: Vec3,
    pub y: Vec3,
    pub front: f64,
    pub back: f64,
    /// How many openings alike the scan has.
    pub alike: usize,
    /// How far along the axis (from its point, low and high) the opening's own wall runs: the
    /// scan at its outline, away from the outline's ends nearest and farthest from the axis,
    /// where a hub or a barrel taller than the opening stands. `None` when the scan has too
    /// little there to say.
    pub depth: Option<(f64, f64)>,
}

/// The fewest scan points at an opening's outline its depth is read from.
const DEPTH_LEAST: usize = 40;

/// How far along `axis` the wall of the opening `outline` runs ([`Opening::depth`]): the scan's
/// points within `reach` of the outline seen along the axis, in the middle half of the outline's
/// distances from the axis, the lowest and highest hundredth of them left out.
fn opening_depth(scan: &Scan, axis: &Axis, x: Vec3, y: Vec3, outline: &[Vec2], reach: f64) -> Option<(f64, f64)> {
    let (near, far) = outline.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), p| (lo.min(p.len()), hi.max(p.len())));
    if !(far > near) || outline.len() < 3 {
        return None;
    }
    let (inner, outer) = (near + 0.25 * (far - near), far - 0.25 * (far - near));
    let n = outline.len();
    let to_outline = |q: Vec2| {
        (0..n)
            .map(|k| {
                let (a, b) = (outline[k], outline[(k + 1) % n]);
                let ab = b - a;
                let t = if ab.len2() > 0.0 { ((q - a).dot(ab) / ab.len2()).clamp(0.0, 1.0) } else { 0.0 };
                (a + ab * t).dist(q)
            })
            .fold(f64::INFINITY, f64::min)
    };
    let mut heights: Vec<f64> = scan
        .positions
        .iter()
        .filter_map(|&p| {
            let v = p - axis.point;
            let q = Vec2::new(v.dot(x), v.dot(y));
            let r = q.len();
            (r >= inner && r <= outer && to_outline(q) <= reach).then(|| v.dot(axis.direction))
        })
        .collect();
    if heights.len() < DEPTH_LEAST {
        return None;
    }
    heights.sort_by(f64::total_cmp);
    let skip = heights.len() / 100;
    Some((*heights.get(skip)?, *heights.get(heights.len() - 1 - skip)?))
}

/// Cells across the wheel's diameter the scan is looked through on.
const CELLS: usize = 480;
/// An opening covers at least this share of the wheel's disc ...
const LEAST_OPENING: f64 = 0.004;
/// ... and openings alike are within this share of each other's area.
const ALIKE_AREA: f64 = 0.3;

/// The scan seen along an axis: which cells of a grid square to it the scan covers, and the empty
/// pieces between (each a list of cells), those touching the grid's edge (the outside) or holding
/// its middle (the bore) left out.
struct LookedThrough {
    x: Vec3,
    y: Vec3,
    front: f64,
    back: f64,
    /// How far the scan reaches from the axis: the grid spans twice this, a cell of margin round it.
    reach: f64,
    cell: f64,
    /// Cells along each side of the grid.
    n: usize,
    pieces: Vec<Vec<usize>>,
    /// The enclosed empty piece holding the grid's middle (a wheel's bore, with the axis through
    /// it), which is none of the `pieces`.
    bore: Option<Vec<usize>>,
}

impl LookedThrough {
    /// The middle of a cell, in the plane about the axis.
    fn at(&self, c: usize) -> Vec2 {
        let (i, j) = (c % self.n, c / self.n);
        Vec2::new((i as f64 - 1.0 + 0.5) * self.cell - self.reach, (j as f64 - 1.0 + 0.5) * self.cell - self.reach)
    }

    /// The area of a whole disc as far as the scan reaches, in cells.
    fn disc() -> f64 {
        (CELLS * CELLS) as f64 * std::f64::consts::FRAC_PI_4
    }

    /// A piece's middle, and how far its farthest cell lies from that middle.
    fn middle(&self, cells: &[usize]) -> (Vec2, f64) {
        let middle = cells.iter().fold(Vec2::ZERO, |s, &c| s + self.at(c)) / cells.len().max(1) as f64;
        let far = cells.iter().map(|&c| self.at(c).dist(middle)).fold(0.0, f64::max) + 0.5 * self.cell;
        (middle, far)
    }
}

/// The scan seen along `axis` ([`LookedThrough`]); `None` for a scan with no extent about it.
fn looked_through(scan: &Scan, axis: &Axis) -> Option<LookedThrough> {
    let direction = axis.direction.normalized()?;
    let (x, y) = crate::in_plane(direction);
    let flat = |p: Vec3| {
        let d = p - axis.point;
        (Vec2::new(d.dot(x), d.dot(y)), d.dot(direction))
    };
    let mut reach = 0.0_f64;
    let (mut front, mut back) = (f64::NEG_INFINITY, f64::INFINITY);
    for &p in scan.positions {
        let (q, t) = flat(p);
        reach = reach.max(q.len());
        front = front.max(t);
        back = back.min(t);
    }
    if !(reach > 0.0 && reach.is_finite()) {
        return None;
    }
    // The grid: CELLS + 2 across, a cell of margin round the wheel.
    let n = CELLS + 2;
    let cell = 2.0 * reach / CELLS as f64;
    let at = |i: usize, j: usize| Vec2::new((i as f64 - 1.0 + 0.5) * cell - reach, (j as f64 - 1.0 + 0.5) * cell - reach);
    let index = |v: f64| ((v + reach) / cell + 1.0).floor();
    let mut full = vec![false; n * n];
    for t in 0..scan.triangle_count() {
        let Some(corners) = scan.corners(t) else { continue };
        let [a, b, c] = corners.map(|p| flat(p).0);
        let (lo_x, hi_x) = (a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x));
        let (lo_y, hi_y) = (a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y));
        let clamp = |v: f64| v.clamp(0.0, (n - 1) as f64) as usize;
        let (i0, i1, j0, j1) = (clamp(index(lo_x)), clamp(index(hi_x)), clamp(index(lo_y)), clamp(index(hi_y)));
        for j in j0..=j1 {
            for i in i0..=i1 {
                // A cell the triangle covers, or one its edges pass within half a cell of (a
                // triangle seen edge-on, along the barrel, is a thin line).
                let p = at(i, j);
                if inside(p, a, b, c) || [(a, b), (b, c), (c, a)].iter().any(|&(u, v)| to_segment(p, u, v) <= 0.5 * cell) {
                    full[j * n + i] = true;
                }
            }
        }
    }
    // The empty cells in pieces; the outside (touching the grid's edge) and the bore (holding the
    // middle) are no openings.
    let mut piece = vec![usize::MAX; n * n];
    let mut pieces: Vec<Vec<usize>> = Vec::new();
    for start in 0..n * n {
        if full[start] || piece[start] != usize::MAX {
            continue;
        }
        let id = pieces.len();
        let mut cells = vec![start];
        piece[start] = id;
        let mut k = 0;
        while k < cells.len() {
            let c = cells[k];
            k += 1;
            let (i, j) = (c % n, c / n);
            let near = [(i > 0).then(|| c - 1), (i + 1 < n).then(|| c + 1), (j > 0).then(|| c - n), (j + 1 < n).then(|| c + n)];
            for d in near.into_iter().flatten() {
                if !full[d] && piece[d] == usize::MAX {
                    piece[d] = id;
                    cells.push(d);
                }
            }
        }
        pieces.push(cells);
    }
    let middle = (n / 2) * n + n / 2;
    let edge = |c: usize| {
        let (i, j) = (c % n, c / n);
        i == 0 || j == 0 || i + 1 == n || j + 1 == n
    };
    pieces.retain(|cells| !cells.iter().any(|&c| edge(c)));
    let bore = pieces.iter().position(|cells| cells.contains(&middle)).map(|at| pieces.swap_remove(at));
    Some(LookedThrough { x, y, front, back, reach, cell, n, pieces, bore })
}

/// The largest of the openings between a wheel's spokes, when the scan seen along `axis` has at
/// least `count` alike, each enclosed (not the outside, not the bore at the middle). `None` when it
/// has fewer, or the scan is empty.
pub fn opening(scan: &Scan, axis: &Axis, count: usize) -> Option<Opening> {
    let seen = looked_through(scan, axis)?;
    if count < 2 {
        return None;
    }
    let mut openings: Vec<&Vec<usize>> = seen.pieces.iter().filter(|cells| cells.len() as f64 >= LEAST_OPENING * LookedThrough::disc()).collect();
    openings.sort_by_key(|cells| std::cmp::Reverse(cells.len()));
    let largest = openings.first()?;
    let alike = openings.iter().filter(|cells| (cells.len() as f64) >= (1.0 - ALIKE_AREA) * largest.len() as f64).count();
    if alike < count {
        return None;
    }
    let outline = trace(largest, seen.n, seen.cell, seen.reach)?;
    let depth = opening_depth(scan, axis, seen.x, seen.y, &outline, 1.5 * seen.cell);
    Some(Opening { outline, x: seen.x, y: seen.y, front: seen.front, back: seen.back, alike, depth })
}

/// A wheel's spokes as the scan seen along its axis shows them: `count` windows alike between
/// them, at `windows` (radians about the axis, in [`crate::in_plane`]'s directions, low to high).
#[derive(Clone, Debug, PartialEq)]
pub struct SeenSpokes {
    pub count: usize,
    pub windows: Vec<f64>,
}

/// A window is round, a hole and not the space between two spokes, when it fills at least this
/// share of the circle round its middle that holds it (a disc fills it all, a square 64 %).
const ROUND: f64 = 0.75;
/// Windows alike lie this share of the largest's distance from the axis apart at most ...
const ALIKE_REACH: f64 = 0.15;
/// ... and each step round the axis between neighbours is within this share of an even step.
const EVEN_STEP: f64 = 0.15;
/// The most spokes a wheel is read with.
const MOST_SPOKES: usize = 24;

/// The spokes of a wheel seen along `axis`: three or more openings alike (as [`opening`] counts
/// them), none of them round, at about one distance from the axis and evenly round it. A wheel whose
/// barrel and hub hold most of the shapes is read as turned, and its spokes, freeform, are no faces
/// Find All reads (a car wheel, 2026-11-30: five windows seen along the axis, none read as spokes).
/// `None` for a part with no such openings (a turned part, a flange with round holes).
pub fn spokes_seen(scan: &Scan, axis: &Axis) -> Option<SeenSpokes> {
    let seen = looked_through(scan, axis)?;
    let mut windows: Vec<(usize, f64, f64)> = seen
        .pieces
        .iter()
        .filter(|cells| cells.len() as f64 >= LEAST_OPENING * LookedThrough::disc())
        .filter_map(|cells| {
            let (middle, far) = seen.middle(cells);
            let area = cells.len() as f64 * seen.cell * seen.cell;
            let round = area >= ROUND * std::f64::consts::PI * far * far;
            (!round).then_some((cells.len(), middle.len(), middle.y.det_atan2(middle.x).rem_euclid(std::f64::consts::TAU)))
        })
        .collect();
    windows.sort_by_key(|w| std::cmp::Reverse(w.0));
    let &(largest, radius, _) = windows.first()?;
    let mut angles: Vec<f64> = windows
        .iter()
        .filter(|w| (w.0 as f64) >= (1.0 - ALIKE_AREA) * largest as f64 && (w.1 - radius).abs() <= ALIKE_REACH * radius)
        .map(|w| w.2)
        .collect();
    let count = angles.len();
    if !(3..=MOST_SPOKES).contains(&count) {
        return None;
    }
    angles.sort_by(f64::total_cmp);
    let step = std::f64::consts::TAU / count as f64;
    let even = (0..count).all(|k| {
        let next = if k + 1 < count { angles[k + 1] } else { angles[0] + std::f64::consts::TAU };
        ((next - angles[k]) - step).abs() <= EVEN_STEP * step
    });
    even.then_some(SeenSpokes { count, windows: angles })
}

/// A round hole through the part along an axis, as the scan seen along it shows it: on the plane
/// through the axis's point square to it, its middle, and its radius as its area gives it (read
/// small by up to a cell of the look's grid: found, not sized).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeenHole {
    pub middle: Vec3,
    pub radius: f64,
}

/// A hole seen along the axis is this many cells across at least.
const LEAST_HOLE_CELLS: f64 = 3.0;

/// The round holes through the part seen along `axis`: the openings of the scan looked through
/// along it ([`opening`]'s look) that are round, the bore at the middle left out, largest first.
/// A wheel's stud holes, too small for Find All on a scan its size, show as six round openings
/// on their circle (2026-11-30).
pub fn holes_seen(scan: &Scan, axis: &Axis) -> Vec<SeenHole> {
    let Some(seen) = looked_through(scan, axis) else { return Vec::new() };
    let mut holes: Vec<SeenHole> = seen.pieces.iter().filter_map(|cells| round_of(&seen, axis, cells)).collect();
    holes.sort_by(|a, b| b.radius.total_cmp(&a.radius));
    holes
}

/// [`holes_seen`] with the round opening the axis itself passes through, where there is one (a
/// wheel's bore, when the axis is the wheel's): every round hole through the part seen along
/// `axis`, largest first. For reading a bolt pattern, whose bore is one of its sizes and whose
/// axis may be anywhere on the part.
pub fn rounds_seen(scan: &Scan, axis: &Axis) -> Vec<SeenHole> {
    let Some(seen) = looked_through(scan, axis) else { return Vec::new() };
    let mut holes: Vec<SeenHole> = seen.pieces.iter().chain(&seen.bore).filter_map(|cells| round_of(&seen, axis, cells)).collect();
    holes.sort_by(|a, b| b.radius.total_cmp(&a.radius));
    holes
}

/// The round hole a piece of the look is, if it is one: at least [`LEAST_HOLE_CELLS`] across and
/// [`ROUND`].
fn round_of(seen: &LookedThrough, axis: &Axis, cells: &[usize]) -> Option<SeenHole> {
    let least = std::f64::consts::FRAC_PI_4 * LEAST_HOLE_CELLS * LEAST_HOLE_CELLS;
    if (cells.len() as f64) < least {
        return None;
    }
    let (middle, far) = seen.middle(cells);
    let area = cells.len() as f64 * seen.cell * seen.cell;
    (area >= ROUND * std::f64::consts::PI * far * far)
        .then(|| SeenHole { middle: axis.point + seen.x * middle.x + seen.y * middle.y, radius: (area / std::f64::consts::PI).sqrt() })
}

/// [`rounds_seen`], with the openings the scan's grid comes near reading as round holes (at least
/// a quarter of the least size and a third of the roundness) looked at again on a fine grid of their own
/// centred on them ([`round_here`]) and judged there, not by where the grid happens to fall; the
/// holes the grid reads are kept as it reads them. The scan's grid has its cells where the look's point puts
/// them, and a hole near the least size or roundness was seen from one point and not from another
/// 0.7 mm away: a water pump's ninth bolt hole (2026-12-14). The holes, largest first, each once.
pub fn rounds_seen_here(scan: &Scan, axis: &Axis) -> Vec<SeenHole> {
    rounds_and_maybes_seen_here(scan, axis).0
}

/// [`rounds_seen_here`], and the openings its fine look finds but reads as not round, at least
/// the least size, each with the circle of its area: maybe holes whose wall leans, so that their
/// way through, seen along the axis, is narrower and not round (a water pump's bolt hole leaning
/// 11°, its way through seen 5.3 mm across where it is 7.2, 2026-12-14). Its wall decides.
pub fn rounds_and_maybes_seen_here(scan: &Scan, axis: &Axis) -> (Vec<SeenHole>, Vec<SeenHole>) {
    let Some(seen) = looked_through(scan, axis) else { return (Vec::new(), Vec::new()) };
    let least_cells = std::f64::consts::FRAC_PI_4 * LEAST_HOLE_CELLS * LEAST_HOLE_CELLS;
    let least_radius = 0.5 * LEAST_HOLE_CELLS * seen.cell;
    // A round hole the grid reads is kept as it reads it; one it comes near reading is looked at
    // again where it is.
    let mut holes: Vec<SeenHole> = Vec::new();
    let mut near: Vec<(Vec2, f64)> = Vec::new();
    for cells in seen.pieces.iter().chain(&seen.bore) {
        if let Some(h) = round_of(&seen, axis, cells) {
            holes.push(h);
            continue;
        }
        let (middle, far) = seen.middle(cells);
        let area = cells.len() as f64 * seen.cell * seen.cell;
        if (cells.len() as f64) < NEAR_SIZE * least_cells {
            continue;
        }
        if area >= NEAR_ROUND * ROUND * std::f64::consts::PI * far * far {
            near.push((middle, far));
        }
    }
    let looked = crate::par::map(near.len(), |k| {
        let (middle, far) = near[k];
        // Looked at again where the first look found it, then where that look found it.
        let first = round_here(scan, axis.point, seen.x, seen.y, middle, far)?;
        round_here(scan, axis.point, seen.x, seen.y, first.0, first.1)
    });
    let mut maybes: Vec<SeenHole> = Vec::new();
    for (middle, radius, round) in looked.into_iter().flatten() {
        if radius < least_radius {
            continue;
        }
        let h = SeenHole { middle: axis.point + seen.x * middle.x + seen.y * middle.y, radius };
        let apart = |list: &[SeenHole]| list.iter().all(|o| o.middle.dist(h.middle) > o.radius.max(h.radius));
        if round && apart(&holes) {
            holes.push(h);
        } else if !round && apart(&holes) && apart(&maybes) {
            maybes.push(h);
        }
    }
    holes.sort_by(|a, b| b.radius.total_cmp(&a.radius));
    maybes.sort_by(|a, b| b.radius.total_cmp(&a.radius));
    (holes, maybes)
}

/// An opening judged by [`rounds_seen_here`] from a quarter of the least size ...
const NEAR_SIZE: f64 = 0.25;
/// ... and from a third of the roundness a hole needs: the fine look is cheap, and it decides.
const NEAR_ROUND: f64 = 0.33;
/// The fine grid's cells across: a hole's width some 40 of them.
const HERE_CELLS: usize = 96;

/// The opening whose middle seen from `point` (in the plane's directions `x` and `y`) is about `middle`, of about `far` reach, looked at on a grid of its own centred there,
/// [`HERE_CELLS`] across two and a half reaches each way: its middle, its radius (the circle of its
/// area) and whether it is round ([`ROUND`]). `None` where the empty space there runs out of that
/// window (no opening of that size) or there is none.
fn round_here(scan: &Scan, point: Vec3, x: Vec3, y: Vec3, middle: Vec2, far: f64) -> Option<(Vec2, f64, bool)> {
    let half = 2.5 * far;
    if !(half > 0.0 && half.is_finite()) {
        return None;
    }
    let n = HERE_CELLS;
    let cell = 2.0 * half / n as f64;
    let origin = middle - Vec2::new(half, half);
    let at = |i: usize, j: usize| origin + Vec2::new((i as f64 + 0.5) * cell, (j as f64 + 0.5) * cell);
    let flat = |p: Vec3| {
        let d = p - point;
        Vec2::new(d.dot(x), d.dot(y))
    };
    // The cells each triangle covers or whose middle its edges pass within half a cell of, as the
    // scan's look marks them; only the triangles over the window.
    let runs = crate::par::threads().max(1) * 4;
    let count = scan.triangle_count();
    let size = count.div_ceil(runs).max(1);
    let marked: Vec<Vec<usize>> = crate::par::map(count.div_ceil(size), |r| {
        let mut full = Vec::new();
        for t in r * size..((r + 1) * size).min(count) {
            let Some(corners) = scan.corners(t) else { continue };
            let [a, b, c] = corners.map(flat);
            let (lo, hi) = (Vec2::new(a.x.min(b.x).min(c.x), a.y.min(b.y).min(c.y)), Vec2::new(a.x.max(b.x).max(c.x), a.y.max(b.y).max(c.y)));
            let reach = 0.5 * cell;
            let index = |v: f64, o: f64| ((v - o) / cell).floor();
            let (i0, i1) = (index(lo.x - reach, origin.x), index(hi.x + reach, origin.x));
            let (j0, j1) = (index(lo.y - reach, origin.y), index(hi.y + reach, origin.y));
            if i1 < 0.0 || j1 < 0.0 || i0 >= n as f64 || j0 >= n as f64 {
                continue;
            }
            let clamp = |v: f64| v.clamp(0.0, (n - 1) as f64) as usize;
            for j in clamp(j0)..=clamp(j1) {
                for i in clamp(i0)..=clamp(i1) {
                    let p = at(i, j);
                    if inside(p, a, b, c) || [(a, b), (b, c), (c, a)].iter().any(|&(u, v)| to_segment(p, u, v) <= reach) {
                        full.push(j * n + i);
                    }
                }
            }
        }
        full
    });
    let mut full = vec![false; n * n];
    for c in marked.into_iter().flatten() {
        full[c] = true;
    }
    // The empty cells joined to the window's middle; none that reach its edge.
    let start = (n / 2) * n + n / 2;
    if full[start] {
        return None;
    }
    let mut cells = vec![start];
    let mut taken = vec![false; n * n];
    taken[start] = true;
    let mut k = 0;
    while k < cells.len() {
        let c = cells[k];
        k += 1;
        let (i, j) = (c % n, c / n);
        if i == 0 || j == 0 || i + 1 == n || j + 1 == n {
            return None;
        }
        for d in [c - 1, c + 1, c - n, c + n] {
            if !full[d] && !taken[d] {
                taken[d] = true;
                cells.push(d);
            }
        }
    }
    let centre = cells.iter().fold(Vec2::ZERO, |s, &c| s + at(c % n, c / n)) / cells.len() as f64;
    let reach = cells.iter().map(|&c| at(c % n, c / n).dist(centre)).fold(0.0, f64::max) + 0.5 * cell;
    let area = cells.len() as f64 * cell * cell;
    Some((centre, (area / std::f64::consts::PI).sqrt(), area >= ROUND * std::f64::consts::PI * reach * reach))
}

/// A point on the wall of a hole seen along `along` (a unit direction): the middle of the triangle
/// facing square to it that lies nearest the hole's radius from its line, within half the radius
/// of it. `None` where the scan holds no such wall (the hole was seen through a thin sheet).
pub fn wall_point(scan: &Scan, hole: &SeenHole, along: Vec3) -> Option<Vec3> {
    (0..scan.triangle_count())
        .filter_map(|t| {
            let [a, b, c] = scan.corners(t)?;
            let n = (b - a).cross(c - a).normalized()?;
            let middle = (a + b + c) / 3.0;
            let v = middle - hole.middle;
            let off = ((v - along * v.dot(along)).len() - hole.radius).abs();
            (n.dot(along).abs() <= 0.5 && off <= 0.5 * hole.radius).then_some((middle, off))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(middle, _)| middle)
}

/// Whether `p` lies inside the triangle `a`, `b`, `c` (either way round).
fn inside(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let (d1, d2, d3) = ((b - a).cross(p - a), (c - b).cross(p - b), (a - c).cross(p - c));
    (d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0) || (d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0)
}

fn to_segment(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let t = if len2 > 0.0 { ((p - a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + ab * t)
}

/// The outline round `cells` (a piece of the grid), along the cells' sides, its corners in the
/// plane: the longest loop (the piece's outer edge).
fn trace(cells: &[usize], n: usize, cell: f64, reach: f64) -> Option<Vec<Vec2>> {
    let member: std::collections::HashSet<usize> = cells.iter().copied().collect();
    // Each side between a member and a non-member, run with the member on its left: from grid
    // corner to grid corner (corner (i, j) is the cell's lower left). Kept in order, so each loop
    // is walked from its lowest corner: walked from whichever corner a hash map gave first, the
    // outline began somewhere else in every run, and the sums over it rounded otherwise (a car
    // rim's window wall, and so its model, a little different each time, 2026-12-13).
    let mut next: std::collections::BTreeMap<(usize, usize), (usize, usize)> = std::collections::BTreeMap::new();
    for &c in cells {
        let (i, j) = (c % n, c / n);
        let out = |di: i64, dj: i64| {
            let (a, b) = (i as i64 + di, j as i64 + dj);
            a < 0 || b < 0 || a >= n as i64 || b >= n as i64 || !member.contains(&(b as usize * n + a as usize))
        };
        if out(0, -1) {
            next.insert((i, j), (i + 1, j));
        }
        if out(1, 0) {
            next.insert((i + 1, j), (i + 1, j + 1));
        }
        if out(0, 1) {
            next.insert((i + 1, j + 1), (i, j + 1));
        }
        if out(-1, 0) {
            next.insert((i, j + 1), (i, j));
        }
    }
    let mut loops: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut left = next.clone();
    while let Some((&start, _)) = left.first_key_value() {
        let mut ring = vec![start];
        let mut here = start;
        while let Some(to) = left.remove(&here) {
            if to == start {
                break;
            }
            ring.push(to);
            here = to;
        }
        loops.push(ring);
    }
    let ring = loops.into_iter().max_by_key(Vec::len)?;
    let corner = |(i, j): (usize, usize)| Vec2::new((i as f64 - 1.0) * cell - reach, (j as f64 - 1.0) * cell - reach);
    // The staircase's straight runs kept as their ends only.
    let count = ring.len();
    let points: Vec<Vec2> = (0..count)
        .filter(|&k| {
            let (p, q, r) = (ring[(k + count - 1) % count], ring[k], ring[(k + 1) % count]);
            (q.0 as i64 - p.0 as i64, q.1 as i64 - p.1 as i64) != (r.0 as i64 - q.0 as i64, r.1 as i64 - q.1 as i64)
        })
        .map(|k| corner(ring[k]))
        .collect();
    (points.len() >= 4).then_some(points)
}

/// A window's wall between the spokes, read through all the wheel's web: its outline low on the
/// web and high on it (each [`WALL_POINTS`] points in the opening's plane directions, about the
/// axis, at a height along the axis from its point), the wall between them straight at every
/// angle: what a loft between the two cuts.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowWall {
    pub low: (f64, Vec<Vec2>),
    pub high: (f64, Vec<Vec2>),
    /// How far the scan's wall lies from the straight one, root mean square, mm.
    pub rms: f64,
    /// At how many heights the window was read.
    pub heights: usize,
}

/// Heights a window's wall is read at through the web.
const WALL_HEIGHTS: usize = 40;
/// Angles about the window's middle each height is read at.
const WALL_RAYS: usize = 256;
/// The wall's shape round the window: a Fourier series up to this term.
const WALL_HARMONICS: usize = 12;
/// Points of each outline given.
const WALL_POINTS: usize = 48;
/// The fewest heights with the window's own loop that a wall is read from.
const WALL_LEAST_HEIGHTS: usize = 6;
/// A loop this many times the smallest one read is not the window's wall any more: the plane cuts
/// the round or the crown the wall runs out into at the web's faces.
const WALL_WIDEST: f64 = 1.6;
/// How far past the web's faces the outlines are given, in shares of the web's thickness, so the
/// cut leaves no skin on a face.
const WALL_PAST: f64 = 0.05;

/// Solves the symmetric positive definite `a x = b` (Cholesky); `None` when it is not.
fn solve_spd(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for j in 0..n {
        let d = a[j][j] - (0..j).map(|k| a[j][k] * a[j][k]).sum::<f64>();
        if !(d > 0.0 && d.is_finite()) {
            return None;
        }
        let d = d.sqrt();
        a[j][j] = d;
        for i in j + 1..n {
            a[i][j] = (a[i][j] - (0..j).map(|k| a[i][k] * a[j][k]).sum::<f64>()) / d;
        }
    }
    for i in 0..n {
        b[i] = (b[i] - (0..i).map(|k| a[i][k] * b[k]).sum::<f64>()) / a[i][i];
    }
    for i in (0..n).rev() {
        b[i] = (b[i] - (i + 1..n).map(|k| a[k][i] * b[k]).sum::<f64>()) / a[i][i];
    }
    Some(b)
}

/// How far from `o` a ray at angle `a` first meets the closed `ring`.
fn ray_reach(ring: &[Vec2], o: Vec2, a: f64) -> Option<f64> {
    let d = Vec2::new(a.det_cos(), a.det_sin());
    let n = ring.len();
    (0..n)
        .filter_map(|k| {
            let (p, q) = (ring[k], ring[(k + 1) % n]);
            let e = q - p;
            let den = d.cross(e);
            if den.abs() < 1e-15 {
                return None;
            }
            let w = p - o;
            let (t, u) = (w.cross(e) / den, w.cross(d) / den);
            (t > 0.0 && (0.0..=1.0).contains(&u)).then_some(t)
        })
        .min_by(f64::total_cmp)
}

/// The wall of the window `opening` shows ([`WindowWall`]). The web's own heights are where the
/// scan lies at the middle half of the window's distances from the axis (the hub and the barrel
/// stand nearer and farther); the scan is cut square to the axis at [`WALL_HEIGHTS`] heights
/// through them, and at each the closed loop round the window's middle is the window there. Its
/// distance from the middle at each angle is modelled straight along the axis and smooth round
/// the window, r(θ, z) = Σ (a_k + b_k z) φ_k(θ) with φ the Fourier terms, fitted by least squares
/// over every height at once (so the scan's noise averages out; the kernel's wheel cases read a
/// lofted pocket back within 0.13 mm this way, two loops alone 0.32), samples over five times the
/// root mean square off left out once. `None` when too few heights show the window closed.
pub fn window_wall(scan: &Scan, axis: &Axis, opening: &Opening) -> Option<WindowWall> {
    let direction = axis.direction.normalized()?;
    let n = opening.outline.len();
    let twice: f64 = (0..n).map(|k| opening.outline[k].cross(opening.outline[(k + 1) % n])).sum();
    if n < 3 || twice.abs() <= 0.0 {
        return None;
    }
    let middle = (0..n).fold(Vec2::ZERO, |s, k| {
        let (a, b) = (opening.outline[k], opening.outline[(k + 1) % n]);
        s + (a + b) * a.cross(b)
    }) / (3.0 * twice);
    let seen = 0.5 * twice.abs();
    // The web's heights.
    let (near, far) = opening.outline.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), p| (lo.min(p.len()), hi.max(p.len())));
    let (inner, outer) = (near + 0.25 * (far - near), far - 0.25 * (far - near));
    let mut heights: Vec<f64> = scan
        .positions
        .iter()
        .filter_map(|&p| {
            let v = p - axis.point;
            let r = Vec2::new(v.dot(opening.x), v.dot(opening.y)).len();
            (r >= inner && r <= outer).then(|| v.dot(direction))
        })
        .collect();
    if heights.len() < DEPTH_LEAST {
        return None;
    }
    heights.sort_by(f64::total_cmp);
    let skip = heights.len() / 100;
    let (low, high) = (*heights.get(skip)?, *heights.get(heights.len() - 1 - skip)?);
    if !(high > low) {
        return None;
    }
    // The window's loop at each height.
    let mut loops: Vec<(f64, Vec<Vec2>, f64)> = Vec::new();
    for i in 0..WALL_HEIGHTS {
        let z = low + (high - low) * (i as f64 + 0.5) / WALL_HEIGHTS as f64;
        let plane = solidcore_record::Plane { origin: axis.point + direction * z, x: opening.x, y: opening.y };
        let found = crate::section::section(scan, &plane)
            .into_iter()
            .filter(|run| run.closed && run.points.len() >= 8 && crate::profile::contains(&run.points, middle))
            .map(|run| (crate::profile::area(&run.points).abs(), run.points))
            .filter(|(area, _)| *area >= 0.5 * seen)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((area, ring)) = found {
            loops.push((z, ring, area));
        }
    }
    let least = loops.iter().map(|l| l.2).fold(f64::INFINITY, f64::min);
    loops.retain(|l| l.2 <= WALL_WIDEST * least);
    if loops.len() < WALL_LEAST_HEIGHTS {
        return None;
    }
    let terms = |th: f64| -> Vec<f64> {
        let mut f = vec![1.0];
        for k in 1..=WALL_HARMONICS {
            f.push((k as f64 * th).det_cos());
            f.push((k as f64 * th).det_sin());
        }
        f
    };
    let mean = loops.iter().map(|l| l.0).sum::<f64>() / loops.len() as f64;
    let m = 2 * (2 * WALL_HARMONICS + 1);
    let mut rows: Vec<(Vec<f64>, f64)> = Vec::new();
    for (z, ring, _) in &loops {
        for k in 0..WALL_RAYS {
            let th = std::f64::consts::TAU * k as f64 / WALL_RAYS as f64;
            let Some(r) = ray_reach(ring, middle, th) else { continue };
            let f = terms(th);
            rows.push((f.iter().copied().chain(f.iter().map(|x| x * (z - mean))).collect(), r));
        }
    }
    let fit = |rows: &[&(Vec<f64>, f64)]| -> Option<Vec<f64>> {
        let (mut ata, mut atb) = (vec![vec![0.0; m]; m], vec![0.0; m]);
        for (row, r) in rows {
            for i in 0..m {
                atb[i] += row[i] * r;
                for j in 0..m {
                    ata[i][j] += row[i] * row[j];
                }
            }
        }
        solve_spd(ata, atb)
    };
    let off = |c: &[f64], (row, r): &(Vec<f64>, f64)| (row.iter().zip(c).map(|(x, y)| x * y).sum::<f64>() - r).abs();
    let rms_of = |c: &[f64], rows: &[&(Vec<f64>, f64)]| (rows.iter().map(|s| off(c, s).det_powi(2)).sum::<f64>() / rows.len().max(1) as f64).sqrt();
    let all: Vec<&(Vec<f64>, f64)> = rows.iter().collect();
    let first = fit(&all)?;
    let rms = rms_of(&first, &all);
    let kept: Vec<&(Vec<f64>, f64)> = rows.iter().filter(|s| off(&first, s) <= 5.0 * rms).collect();
    let c = fit(&kept)?;
    let rms = rms_of(&c, &kept);
    let outline = |z: f64| -> Option<Vec<Vec2>> {
        (0..WALL_POINTS)
            .map(|k| {
                let th = std::f64::consts::TAU * k as f64 / WALL_POINTS as f64;
                let f = terms(th);
                let r: f64 = f.iter().enumerate().map(|(i, x)| x * (c[i] + c[i + f.len()] * (z - mean))).sum();
                (r > 0.0 && r.is_finite()).then(|| middle + Vec2::new(th.det_cos(), th.det_sin()) * r)
            })
            .collect()
    };
    let past = WALL_PAST * (high - low);
    let (below, above) = (low - past, high + past);
    Some(WindowWall { low: (below, outline(below)?), high: (above, outline(above)?), rms, heights: loops.len() })
}

/// The most cells along a side of [`spliced_section`]'s grid.
const SPLICE_MOST_CELLS: f64 = 6000.0;
/// The grid's cell, as a share of the tolerance.
const SPLICE_CELL_SHARE: f64 = 0.25;

/// The cells of a `w` × `h` grid (cell `cell`, its first column at `x0`, its first row at the
/// axis) inside the closed `rings`, even-odd, by each cell's middle.
fn cells_inside(rings: &[Vec<Vec2>], x0: f64, cell: f64, w: usize, h: usize) -> Vec<bool> {
    let mut inside = vec![false; w * h];
    for j in 0..h {
        let y = (j as f64 + 0.5) * cell;
        let mut xs: Vec<f64> = rings
            .iter()
            .flat_map(|ring| {
                let n = ring.len();
                (0..n).filter_map(move |k| {
                    let (a, b) = (ring[k], ring[(k + 1) % n]);
                    ((a.y <= y) != (b.y <= y)).then(|| a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x))
                })
            })
            .collect();
        xs.sort_by(f64::total_cmp);
        for &[enter, leave] in xs.as_chunks::<2>().0 {
            let first = (((enter - x0) / cell) - 0.5).ceil().max(0.0) as usize;
            let last = (((leave - x0) / cell) - 0.5).floor();
            if last < 0.0 {
                continue;
            }
            for i in first..=(last as usize).min(w - 1) {
                inside[j * w + i] = true;
            }
        }
    }
    inside
}

/// A wheel's half section to turn, spliced: the hub and the web from the scan's section in
/// `plane` (through the axis and a spoke: its origin on the axis, its X along it, its Y out
/// through the spoke), the barrel from the sections between the spokes (the same plane turned
/// about the axis by each of `turns`, radians), where a cell of the half plane is the barrel's
/// when it is inside at half of them or more. At each height the spoke's section is kept up to
/// the barrel's inner skin and the barrel's own section from there out: one spoke's section draws
/// the barrel as that one place has it, with the spoke's root and any mark or patch there swept
/// all the way round. The outline of the whole as a closed run of points, a stretch of it along
/// the axis where the section comes down to it; else why not.
pub fn spliced_section(scan: &Scan, plane: &solidcore_record::Plane, turns: &[f64], tolerance: f64) -> Result<Vec<Vec2>, &'static str> {
    splice(scan, plane, turns, tolerance)?.whole()
}

/// A wheel's half sections on one grid ([`spliced_section`]): the cut through a spoke and the
/// barrel as the cuts between the spokes have it. A cell's column is its place along the axis
/// (the plane's X), its row its distance from the axis.
pub struct Splice {
    x0: f64,
    cell: f64,
    w: usize,
    h: usize,
    spoke: Vec<bool>,
    barrel: Vec<bool>,
    top: usize,
    /// The hub as the wheel has it all round: inside at half or more of [`HUB_TURNS`] cuts evenly
    /// round the axis.
    hub: Vec<bool>,
}

/// Cuts evenly round the axis the hub's own section is read from. Twelve fall at twelve places
/// of a five-spoke wheel's 72°, and of a six-spoke wheel's 60° at two.
const HUB_TURNS: usize = 12;

/// [`spliced_section`]'s cuts, read and laid on their grid; else why not.
pub fn splice(scan: &Scan, plane: &solidcore_record::Plane, turns: &[f64], tolerance: f64) -> Result<Splice, &'static str> {
    let halves = |plane: &solidcore_record::Plane| -> Vec<Vec<Vec2>> {
        let runs = crate::section::section(scan, plane);
        crate::section::half(&runs, 1.0, 2.0 * tolerance)
            .into_iter()
            .filter(|(points, closed)| *closed && points.len() >= 3)
            .map(|(points, _)| points)
            .collect()
    };
    let spoke = halves(plane);
    let side = plane.x.cross(plane.y);
    let between: Vec<Vec<Vec<Vec2>>> = turns
        .iter()
        .map(|t| halves(&solidcore_record::Plane { origin: plane.origin, x: plane.x, y: plane.y * t.det_cos() + side * t.det_sin() }))
        .filter(|rings| !rings.is_empty())
        .collect();
    if spoke.is_empty() {
        return Err("the cut at `angle` has no closed loop on that side of the axis");
    }
    if between.is_empty() {
        return Err("no cut at the `between` angles has a closed loop");
    }
    let (mut low, mut high, mut far) = (f64::INFINITY, f64::NEG_INFINITY, 0.0_f64);
    for p in spoke.iter().chain(between.iter().flatten()).flatten() {
        (low, high, far) = (low.min(p.x), high.max(p.x), far.max(p.y));
    }
    let size = (high - low).max(far);
    if !(size > 0.0 && size.is_finite()) {
        return Err("the cuts have no size");
    }
    let cell = (SPLICE_CELL_SHARE * tolerance).max(size / SPLICE_MOST_CELLS).max(1e-6);
    let x0 = low - cell;
    let w = ((high - low) / cell).ceil() as usize + 3;
    let h = (far / cell).ceil() as usize + 2;
    let spoke = cells_inside(&spoke, x0, cell, w, h);
    let mut count = vec![0u16; w * h];
    for rings in &between {
        for (c, inside) in count.iter_mut().zip(cells_inside(rings, x0, cell, w, h)) {
            *c += u16::from(inside);
        }
    }
    let most = between.len();
    let median: Vec<bool> = count.iter().map(|&c| 2 * usize::from(c) >= most).collect();
    // The hub, where every angle has material: what half or more of the cuts all round the axis
    // hold. The cut down a spoke's middle runs along the groove in its face, and a hub turned
    // from it is the groove's floor all the way round (a car rim, 2026-12-08: the scan up to
    // 4 mm outside the hub's rim in a ring).
    let weld = crate::welded(scan.positions);
    let mut round = vec![0u16; w * h];
    let mut cuts = 0usize;
    for k in 0..HUB_TURNS {
        let turn = std::f64::consts::TAU * k as f64 / HUB_TURNS as f64;
        let turned = solidcore_record::Plane { origin: plane.origin, x: plane.x, y: plane.y * turn.det_cos() + side * turn.det_sin() };
        let rings: Vec<Vec<Vec2>> = crate::section::half(&crate::section::section_welded(scan, &weld, &turned), 1.0, 2.0 * tolerance)
            .into_iter()
            .filter(|(points, closed)| *closed && points.len() >= 3)
            .map(|(points, _)| points)
            .collect();
        if rings.is_empty() {
            continue;
        }
        cuts += 1;
        for (c, inside) in round.iter_mut().zip(cells_inside(&rings, x0, cell, w, h)) {
            *c += u16::from(inside);
        }
    }
    let hub: Vec<bool> = if cuts > 0 { round.iter().map(|&c| 2 * usize::from(c) >= cuts).collect() } else { spoke.clone() };
    // The barrel: the piece of the median section that reaches farthest from the axis, when it
    // stands apart from the hub, the piece nearest the axis (a section with no window in it is
    // one piece from hub to rim).
    let top = (0..w * h).rev().find(|&i| median[i]).ok_or("the cuts at the `between` angles share no material")?;
    let mut barrel = vec![false; w * h];
    let mut queue = vec![top];
    barrel[top] = true;
    while let Some(i) = queue.pop() {
        let (x, y) = (i % w, i / w);
        for j in [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten() {
            if median[j] && !barrel[j] {
                barrel[j] = true;
                queue.push(j);
            }
        }
    }
    let nearest = (0..w * h).find(|&i| median[i]).unwrap_or(top);
    if barrel[nearest] {
        return Err(
            "the cuts at the `between` angles show no barrel apart from the hub: they pass through the spokes, or the wheel has no windows there",
        );
    }
    Ok(Splice { x0, cell, w, h, spoke, barrel, top, hub })
}

impl Splice {
    /// The spliced half section whole ([`spliced_section`]).
    pub fn whole(&self) -> Result<Vec<Vec2>, &'static str> {
        self.outline(&self.whole_cells()?)
    }

    fn whole_cells(&self) -> Result<Vec<bool>, &'static str> {
        let Splice { w, h, spoke, barrel, top, .. } = self;
        let (w, h, top) = (*w, *h, *top);
        // Each height's lowest row of the barrel: the spoke's section is kept below it.
        let mut whole = barrel.clone();
        for i in 0..w {
            let skin = (0..h).find(|&j| barrel[j * w + i]).unwrap_or(h);
            for j in 0..skin {
                whole[j * w + i] = spoke[j * w + i];
            }
        }
        let whole = crate::wall_outline::largest(&whole, w, h);
        // The spoke must reach the barrel: the piece kept holds both the hub and the barrel.
        let hub = (0..w * h).find(|&i| spoke[i]);
        if !hub.is_some_and(|i| whole[i]) || !whole[top] {
            return Err("the cut at `angle` does not reach from the hub to the barrel: it misses the spoke");
        }
        Ok(whole)
    }

    /// The hub alone, out to `within` of the axis: what the cuts all round the axis hold no
    /// farther out than that, the piece nearest the axis, its outer end square across.
    pub fn hub(&self, within: f64) -> Result<Vec<Vec2>, &'static str> {
        let (w, h) = (self.w, self.h);
        let rows = ((within / self.cell).floor().max(0.0) as usize).min(h);
        let mut kept = vec![false; w * h];
        kept[..rows * w].copy_from_slice(&self.hub[..rows * w]);
        let nearest = (0..rows * w).find(|&i| kept[i]).ok_or("the cuts round the axis hold nothing that near it")?;
        let piece = self.piece(&kept, nearest);
        self.outline(&piece)
    }

    /// The barrel alone, as the cuts between the spokes have it.
    pub fn barrel(&self) -> Result<Vec<Vec2>, &'static str> {
        self.outline(&self.barrel)
    }

    /// How far from the axis the barrel's wall begins and ends at `x` along it (the plane's X):
    /// its inner skin and the far side of the material behind it; `None` where the barrel does
    /// not reach.
    pub fn wall(&self, x: f64) -> Option<(f64, f64)> {
        let i = ((x - self.x0) / self.cell).floor();
        if !(i >= 0.0 && (i as usize) < self.w) {
            return None;
        }
        let i = i as usize;
        let inner = (0..self.h).find(|&j| self.barrel[j * self.w + i])?;
        let outer = (inner..self.h).find(|&j| !self.barrel[j * self.w + i]).unwrap_or(self.h);
        Some((inner as f64 * self.cell, outer as f64 * self.cell))
    }

    /// The set cells of `mask` joined side to side to `from`.
    fn piece(&self, mask: &[bool], from: usize) -> Vec<bool> {
        let (w, h) = (self.w, self.h);
        let mut piece = vec![false; w * h];
        let mut queue = vec![from];
        piece[from] = true;
        while let Some(i) = queue.pop() {
            let (x, y) = (i % w, i / w);
            for j in [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten() {
                if mask[j] && !piece[j] {
                    piece[j] = true;
                    queue.push(j);
                }
            }
        }
        piece
    }

    /// The outer boundary of `mask` as a closed run of points, the cells' staircase taken off.
    fn outline(&self, mask: &[bool]) -> Result<Vec<Vec2>, &'static str> {
        let (x0, cell, w, h) = (self.x0, self.cell, self.w, self.h);
        let area = |r: &[(usize, usize)]| {
            let m = r.len();
            (0..m).map(|k| r[k].0 as f64 * r[(k + 1) % m].1 as f64 - r[(k + 1) % m].0 as f64 * r[k].1 as f64).sum::<f64>().abs()
        };
        let outer = crate::wall_outline::boundaries(mask, w, h)
            .into_iter()
            .max_by(|a, b| area(a).total_cmp(&area(b)))
            .ok_or("the spliced section has no outline")?;
        let stairs: Vec<Vec2> = outer.iter().map(|&(i, j)| Vec2::new(x0 + i as f64 * cell, j as f64 * cell)).collect();
        // The cells' staircase taken off, then points every few cells along what is left, as a
        // section's own points lie, for the fit to read each stretch from.
        let corners = crate::wall_outline::simplify_ring(&stairs, 0.75 * cell);
        let m = corners.len();
        let mut points = Vec::new();
        for k in 0..m {
            let (a, b) = (corners[k], corners[(k + 1) % m]);
            let steps = ((a.dist(b) / (4.0 * cell)).ceil() as usize).max(1);
            for t in 0..steps {
                points.push(a + (b - a) * (t as f64 / steps as f64));
            }
        }
        if points.len() < 4 {
            return Err("the spliced section is too small to outline");
        }
        Ok(points)
    }
}

/// How far a plane through `axis` is turned to pass through the spoke at `angle` (radians, in
/// [`crate::in_plane`]'s directions square to the axis, as [`crate::reconstruct::Spokes::angles`]
/// are), in degrees, as Section to Sketch turns its half plane: from the direction square to the
/// axis nearest level (the world's Z crossed with the axis; the world's X for an upright axis),
/// about the axis.
pub fn spoke_turn(axis: &Axis, angle: f64) -> f64 {
    let along = axis.direction;
    let (across, other) = crate::in_plane(along);
    let spoke = across * angle.det_cos() + other * angle.det_sin();
    let level = Vec3::Z.cross(along).normalized().unwrap_or(Vec3::X);
    spoke.dot(along.cross(level)).det_atan2(spoke.dot(level)).to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat wheel face in the XY plane: a ring of rim (R 90 to 100) and a hub (R 15 to 30), in 72
    /// steps round, joined by `spokes` spokes 12 wide from hub to rim, the first along X.
    fn flat_wheel(spokes: usize) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut positions: Vec<Vec3> = Vec::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        let mut quad = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| {
            let k = positions.len() as u32;
            positions.extend([a, b, c, d]);
            triangles.extend([[k, k + 1, k + 2], [k, k + 2, k + 3]]);
        };
        let polar = |r: f64, deg: f64| {
            let (s, c) = deg.to_radians().det_sin_cos();
            Vec3::new(r * c, r * s, 0.0)
        };
        for k in 0..72 {
            let (a, b) = (5.0 * f64::from(k), 5.0 * f64::from(k + 1));
            quad(polar(90.0, a), polar(100.0, a), polar(100.0, b), polar(90.0, b));
            quad(polar(15.0, a), polar(30.0, a), polar(30.0, b), polar(15.0, b));
        }
        for k in 0..spokes {
            let (s, c) = (360.0 * k as f64 / spokes as f64).to_radians().det_sin_cos();
            let (along, side) = (Vec3::new(c, s, 0.0), Vec3::new(-s, c, 0.0));
            quad(along * 29.0 - side * 6.0, along * 91.0 - side * 6.0, along * 91.0 + side * 6.0, along * 29.0 + side * 6.0);
        }
        (positions, triangles)
    }

    /// A flat wheel face: a ring of rim and a hub joined by four spokes, as triangles in the XY
    /// plane, looked at along Z: four openings alike, the outline of one between two spokes.
    /// A plate 400 mm square with a round hole through it 15 % over the least a look along its
    /// normal reads (one and a half cells of the scan's grid: 2.07 mm, the grid's cell 1.38 mm from
    /// the look's point), looked at from eight points an eighth of a cell apart: the hole is read
    /// every time, its radius within 3 % of the hole's, wherever the grid's cells fall.
    #[test]
    fn a_hole_near_the_least_size_is_read_wherever_the_grid_falls() {
        let from = Vec3::new(30.0, 40.0, 5.0);
        let reach = (230.0f64 * 230.0 + 240.0 * 240.0).sqrt();
        let cell = 2.0 * reach / CELLS as f64;
        let radius = 1.15 * 0.5 * LEAST_HOLE_CELLS * cell;
        let (positions, triangles) = crate::test_meshes::holed_plate(400.0, 5.0, radius, 64);
        let scan = Scan::new(&positions, &triangles);
        let (x, y) = crate::in_plane(Vec3::Z);
        for k in 0..8 {
            let shift = (x + y) * (cell * f64::from(k) / 8.0);
            let axis = Axis { point: from + shift, direction: Vec3::Z };
            let holes = rounds_seen_here(&scan, &axis);
            let near: Vec<&SeenHole> = holes.iter().filter(|h| Vec2::new(h.middle.x, h.middle.y).len() < 1.0).collect();
            assert_eq!(near.len(), 1, "shift {k}: {holes:?}");
            assert!((near[0].radius - radius).abs() < 0.03 * radius, "shift {k}: {near:?} against {radius}");
        }
    }

    #[test]
    fn the_openings_between_four_spokes_are_found() {
        let (positions, triangles) = flat_wheel(4);
        let scan = Scan::new(&positions, &triangles);
        let axis = Axis { point: Vec3::ZERO, direction: Vec3::Z };
        let found = opening(&scan, &axis, 4).expect("four openings");
        assert_eq!(found.alike, 4);
        // The outline lies between the hub and the rim, and between two spokes.
        let radii: Vec<f64> = found.outline.iter().map(|p| p.len()).collect();
        assert!(radii.iter().all(|r| *r > 28.0 && *r < 92.0), "{radii:?}");
        let middle = found.outline.iter().fold(Vec2::ZERO, |s, p| s + *p) / found.outline.len() as f64;
        assert!(middle.len() > 40.0 && middle.len() < 75.0, "{middle:?}");
        // Five spokes asked of a wheel with four openings: none.
        assert!(opening(&scan, &axis, 5).is_none());
    }

    /// The same scan gives the same opening, to the last bit, however often it is read: its
    /// outline begins at its lowest corner (the least along the plane's x, then y), not wherever
    /// a hash map's order began it, which differs between maps and runs (a car rim's window wall,
    /// and so its model, came out a little different in every run, 2026-12-13).
    #[test]
    fn an_opening_is_read_the_same_every_time() {
        let (positions, triangles) = flat_wheel(4);
        let scan = Scan::new(&positions, &triangles);
        let axis = Axis { point: Vec3::ZERO, direction: Vec3::Z };
        let bits = |o: &Opening| o.outline.iter().map(|p| (p.x.to_bits(), p.y.to_bits())).collect::<Vec<_>>();
        let first = opening(&scan, &axis, 4).expect("four openings");
        for _ in 0..8 {
            let again = opening(&scan, &axis, 4).expect("four openings");
            assert_eq!(bits(&again), bits(&first));
            assert_eq!(again.depth.map(|(a, b)| (a.to_bits(), b.to_bits())), first.depth.map(|(a, b)| (a.to_bits(), b.to_bits())));
        }
        let lowest = first.outline.iter().copied().min_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))).expect("an outline");
        assert_eq!(first.outline.first().map(|p| (p.x.to_bits(), p.y.to_bits())), Some((lowest.x.to_bits(), lowest.y.to_bits())));
    }

    /// A wheel of five spokes seen along its axis: five windows, 72° apart, halfway between the
    /// spokes (the first along X), so the spokes lie halfway between them. A disc with six round
    /// holes on a circle (a flange, a hub's stud holes) has no spokes, nor has a plain ring.
    #[test]
    fn spokes_are_seen_as_the_windows_between_them() {
        let (positions, triangles) = flat_wheel(5);
        let scan = Scan::new(&positions, &triangles);
        let axis = Axis { point: Vec3::ZERO, direction: Vec3::Z };
        let seen = spokes_seen(&scan, &axis).expect("five spokes");
        assert_eq!(seen.count, 5);
        let (x, y) = crate::in_plane(Vec3::Z);
        let spoke = Vec3::X.dot(y).det_atan2(Vec3::X.dot(x));
        for (k, w) in seen.windows.iter().enumerate() {
            let off = (w - spoke - std::f64::consts::TAU / 10.0).rem_euclid(std::f64::consts::TAU / 5.0);
            let off = off.min(std::f64::consts::TAU / 5.0 - off);
            assert!(off < 3f64.to_radians(), "window {k} at {:.1}°, the spokes at {:.1}° + 72° steps", w.to_degrees(), spoke.to_degrees());
        }
        let between = crate::profile::between_spokes(&seen.windows);
        assert_eq!(between.len(), 5);

        // A disc R 15 to 100 with six round holes of R 12 on a circle of R 60.
        let mut positions: Vec<Vec3> = Vec::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        let holes: Vec<Vec3> = (0..6)
            .map(|k| {
                let (s, c) = (60.0 * f64::from(k)).to_radians().det_sin_cos();
                Vec3::new(60.0 * c, 60.0 * s, 0.0)
            })
            .collect();
        let (steps, rings) = (360u32, 170u32);
        let at = |i: u32, j: u32| {
            let (s, c) = (f64::from(i) * 360.0 / f64::from(steps)).to_radians().det_sin_cos();
            let r = 15.0 + 85.0 * f64::from(j) / f64::from(rings);
            Vec3::new(r * c, r * s, 0.0)
        };
        for i in 0..steps {
            for j in 0..rings {
                let corners = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                let middle = corners.iter().fold(Vec3::ZERO, |s, p| s + *p) / 4.0;
                if holes.iter().any(|h| h.dist(middle) < 12.0) {
                    continue;
                }
                let k = positions.len() as u32;
                positions.extend(corners);
                triangles.extend([[k, k + 1, k + 2], [k, k + 2, k + 3]]);
            }
        }
        let flange = Scan::new(&positions, &triangles);
        assert!(spokes_seen(&flange, &axis).is_none(), "round holes are no windows between spokes");
        let (positions, triangles) = flat_wheel(0);
        assert!(spokes_seen(&Scan::new(&positions, &triangles), &axis).is_none(), "a ring and a hub with nothing between: no spokes");
    }

    /// A web 20 thick (z 0 to 20) between a hub and a rim, with four round windows on a circle of
    /// R 60 whose walls lean: R 12 at the bottom, 16 at the top. The wall read back runs straight
    /// through them, a twentieth of the web past each face.
    #[test]
    fn a_windows_leaning_wall_is_read_through_the_web() {
        let mut positions: Vec<Vec3> = Vec::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        let mut quad = |corners: [Vec3; 4]| {
            let k = positions.len() as u32;
            positions.extend(corners);
            triangles.extend([[k, k + 1, k + 2], [k, k + 2, k + 3]]);
        };
        let holes: Vec<Vec3> = (0..4)
            .map(|k| {
                let (s, c) = (90.0 * f64::from(k)).to_radians().det_sin_cos();
                Vec3::new(60.0 * c, 60.0 * s, 0.0)
            })
            .collect();
        let (steps, rings) = (360u32, 170u32);
        for (z, hole) in [(0.0, 12.0), (20.0, 16.0)] {
            let at = |i: u32, j: u32| {
                let (s, c) = (f64::from(i) * 360.0 / f64::from(steps)).to_radians().det_sin_cos();
                let r = 15.0 + 85.0 * f64::from(j) / f64::from(rings);
                Vec3::new(r * c, r * s, z)
            };
            for i in 0..steps {
                for j in 0..rings {
                    let corners = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                    let middle = corners.iter().fold(Vec3::ZERO, |s, p| s + *p) / 4.0;
                    if holes.iter().all(|h| Vec3::new(h.x, h.y, z).dist(middle) >= hole) {
                        quad(corners);
                    }
                }
            }
        }
        for h in &holes {
            for k in 0..72 {
                let at = |k: i32, r: f64, z: f64| {
                    let (s, c) = (5.0 * f64::from(k % 72)).to_radians().det_sin_cos();
                    Vec3::new(h.x + r * c, h.y + r * s, z)
                };
                // Welded round: each quad's corners are its neighbours' own.
                quad([at(k, 12.0, 0.0), at(k + 1, 12.0, 0.0), at(k + 1, 16.0, 20.0), at(k, 16.0, 20.0)]);
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let axis = Axis { point: Vec3::ZERO, direction: Vec3::Z };
        let seen = opening(&scan, &axis, 4).expect("four windows");
        let wall = window_wall(&scan, &axis, &seen).expect("the wall is read");
        assert!(wall.heights >= 30, "{}", wall.heights);
        assert!(wall.rms < 0.05, "{}", wall.rms);
        assert!((wall.low.0 + 1.0).abs() < 0.2 && (wall.high.0 - 21.0).abs() < 0.2, "{} {}", wall.low.0, wall.high.0);
        // Which window it is: the one its outline lies round.
        let middle = wall.low.1.iter().fold(Vec2::ZERO, |s, p| s + *p) / wall.low.1.len() as f64;
        let hole = holes.iter().map(|h| Vec2::new(h.dot(seen.x), h.dot(seen.y))).min_by(|a, b| a.dist(middle).total_cmp(&b.dist(middle))).unwrap();
        for ((z, ring), want) in [(&wall.low, 12.0 - 0.2 * (0.0 - wall.low.0)), (&wall.high, 12.0 + 0.2 * wall.high.0)] {
            for p in ring {
                assert!((p.dist(hole) - want).abs() < 0.1, "at {z}: {} for {want}", p.dist(hole));
            }
        }
    }

    /// A wheel as closed pieces that touch: a hub ring (R 10 to 30, z 0 to 20), a barrel (R 80 to
    /// 90, z -10 to 40), four spokes 10 wide between them (z 5 to 15), and on the barrel's outer
    /// skin at the first spoke a lump (R 90 to 94, z 25 to 35), as a casting mark is. The section
    /// through that spoke has the lump; spliced, the barrel is the one the sections between the
    /// spokes have, the hub and the spoke are kept, and the window above the spoke stays open.
    #[test]
    fn a_spliced_section_takes_the_barrel_from_between_the_spokes() {
        let mut positions: Vec<Vec3> = Vec::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        // A rectangle turned about Z, in 360 steps that straddle the spokes' planes.
        let mut ring = |r0: f64, r1: f64, z0: f64, z1: f64| {
            let base = positions.len() as u32;
            let corners = [(r0, z0), (r1, z0), (r1, z1), (r0, z1)];
            for i in 0..360u32 {
                let (s, c) = (f64::from(i) + 0.5).to_radians().det_sin_cos();
                positions.extend(corners.iter().map(|&(r, z)| Vec3::new(r * c, r * s, z)));
            }
            for i in 0..360u32 {
                let (a, b) = (base + 4 * i, base + 4 * ((i + 1) % 360));
                for k in 0..4u32 {
                    let n = (k + 1) % 4;
                    triangles.extend([[a + k, b + k, b + n], [a + k, b + n, a + n]]);
                }
            }
        };
        ring(10.0, 30.0, 0.0, 20.0);
        ring(80.0, 90.0, -10.0, 40.0);
        // A box from `r0` to `r1` out along the direction at `turn` degrees, `half` wide each way.
        let mut boxed = |turn: f64, r0: f64, r1: f64, half: f64, z0: f64, z1: f64| {
            let (s, c) = turn.to_radians().det_sin_cos();
            let (out, side) = (Vec3::new(c, s, 0.0), Vec3::new(-s, c, 0.0));
            let base = positions.len() as u32;
            for z in [z0, z1] {
                for (r, w) in [(r0, -half), (r1, -half), (r1, half), (r0, half)] {
                    positions.push(out * r + side * w + Vec3::Z * z);
                }
            }
            for [a, b, c, d] in [[0, 1, 2, 3], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]] {
                triangles.extend([[base + a, base + b, base + c], [base + a, base + c, base + d]]);
            }
        };
        for k in 0..4 {
            boxed(90.0 * f64::from(k), 30.0, 80.0, 5.0, 5.0, 15.0);
        }
        boxed(0.0, 90.0, 94.0, 3.0, 25.0, 35.0);
        let scan = Scan::new(&positions, &triangles);
        // Through the first spoke: X along the axis, Y out along the spoke.
        let plane = solidcore_record::Plane { origin: Vec3::ZERO, x: Vec3::Z, y: Vec3::X };
        let turns: Vec<f64> = [40.0_f64, 45.0, 50.0, 130.0, 135.0, 140.0].iter().map(|a| a.to_radians()).collect();
        let ring = spliced_section(&scan, &plane, &turns, 1.0).expect("spliced");
        let has = |z: f64, r: f64| crate::profile::contains(&ring, Vec2::new(z, r));
        assert!(has(10.0, 20.0), "the hub");
        assert!(has(10.0, 55.0), "the spoke");
        assert!(has(30.0, 85.0) && has(-5.0, 85.0), "the barrel");
        assert!(!has(30.0, 92.0), "the lump at the spoke is not the barrel's");
        assert!(!has(18.0, 55.0) && !has(30.0, 55.0), "the window above the spoke");
        // The section through the spoke alone has the lump.
        let alone = crate::section::half(&crate::section::section(&scan, &plane), 1.0, 2.0);
        assert!(alone.iter().any(|(points, closed)| *closed && crate::profile::contains(points, Vec2::new(30.0, 92.0))));
        // Planes that all pass through spokes show no barrel apart from the hub.
        let through: Vec<f64> = [90.0_f64, 180.0].iter().map(|a| a.to_radians()).collect();
        assert!(spliced_section(&scan, &plane, &through, 1.0).is_err());
    }
}
