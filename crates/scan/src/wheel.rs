//! A wheel's openings between its spokes, read off the scan seen along the wheel's axis: where the
//! scan, looked through along the axis, has nothing between the hub and the rim. Reconstruct turns
//! a spoked wheel as a whole (the rim and hub with the openings filled); one opening's outline cut
//! through it and patterned round the axis gives the spokes back.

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
            (!round).then_some((cells.len(), middle.len(), middle.y.atan2(middle.x).rem_euclid(std::f64::consts::TAU)))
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
    // corner to grid corner (corner (i, j) is the cell's lower left).
    let mut next: std::collections::HashMap<(usize, usize), (usize, usize)> = std::collections::HashMap::new();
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
    while let Some((&start, _)) = left.iter().next() {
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

/// How far a plane through `axis` is turned to pass through the spoke at `angle` (radians, in
/// [`crate::in_plane`]'s directions square to the axis, as [`crate::reconstruct::Spokes::angles`]
/// are), in degrees, as Section to Sketch turns its half plane: from the direction square to the
/// axis nearest level (the world's Z crossed with the axis; the world's X for an upright axis),
/// about the axis.
pub fn spoke_turn(axis: &Axis, angle: f64) -> f64 {
    let along = axis.direction;
    let (across, other) = crate::in_plane(along);
    let spoke = across * angle.cos() + other * angle.sin();
    let level = Vec3::Z.cross(along).normalized().unwrap_or(Vec3::X);
    spoke.dot(along.cross(level)).atan2(spoke.dot(level)).to_degrees()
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
            let (s, c) = deg.to_radians().sin_cos();
            Vec3::new(r * c, r * s, 0.0)
        };
        for k in 0..72 {
            let (a, b) = (5.0 * f64::from(k), 5.0 * f64::from(k + 1));
            quad(polar(90.0, a), polar(100.0, a), polar(100.0, b), polar(90.0, b));
            quad(polar(15.0, a), polar(30.0, a), polar(30.0, b), polar(15.0, b));
        }
        for k in 0..spokes {
            let (s, c) = (360.0 * k as f64 / spokes as f64).to_radians().sin_cos();
            let (along, side) = (Vec3::new(c, s, 0.0), Vec3::new(-s, c, 0.0));
            quad(along * 29.0 - side * 6.0, along * 91.0 - side * 6.0, along * 91.0 + side * 6.0, along * 29.0 + side * 6.0);
        }
        (positions, triangles)
    }

    /// A flat wheel face: a ring of rim and a hub joined by four spokes, as triangles in the XY
    /// plane, looked at along Z: four openings alike, the outline of one between two spokes.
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
        let spoke = Vec3::X.dot(y).atan2(Vec3::X.dot(x));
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
                let (s, c) = (60.0 * f64::from(k)).to_radians().sin_cos();
                Vec3::new(60.0 * c, 60.0 * s, 0.0)
            })
            .collect();
        let (steps, rings) = (360u32, 170u32);
        let at = |i: u32, j: u32| {
            let (s, c) = (f64::from(i) * 360.0 / f64::from(steps)).to_radians().sin_cos();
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
}
