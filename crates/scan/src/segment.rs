//! Find All: the scan cut into regions, each a simple shape (a plane, cylinder, sphere, cone or
//! torus) or freeform, so that every triangle is in one. After SurfaceCraft's Find All:
//!
//! - The scan's noise is measured first (a quadric fitted to small patches all over it, the
//!   lower middle of how far their points stray), and sets how close a shape must lie to it.
//! - Shapes are taken from the inside out: the triangles furthest from any crease or open edge
//!   are tried first. Each seed's patch is grown as every kind of shape, fitted again as it grows,
//!   and the kind that takes the most of the scan is kept, a simpler kind where it takes nearly as
//!   much (a small patch of a wide shaft is flat too, so the kind is told by what it grows into).
//! - Shapes that meet and are one are joined, and what no shape takes is freeform, in connected
//!   regions; a sliver of it goes to the neighbour it shares most edges with.
//! - A scan so noisy against its triangles that next to nothing is found is read again on a copy
//!   smoothed with its edges kept, each shape then fitted on the scan itself ([`find_all`]).

use cad_geom::det::DetMath as _;
use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;

use crate::Scan;
use crate::base::edge_neighbours;
use crate::fit::{self, Kind, Shape};

/// How Find All reads a scan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// A shape must lie within this many times the scan's noise of every corner it takes: 2.5,
    /// within which nearly 99 % of the points of a surface with that noise lie. (Until the noise
    /// was read true on small parts, this was 3 against a noise read a fifth low: about the same
    /// band.)
    pub noise_multiple: f64,
    /// ... and within at least this share of the scan's size, however clean the scan.
    pub form_share: f64,
    /// A seed's patch reaches this share of the scan's size, with at least `seed_triangles`
    /// triangles and at most `patch_limit`.
    pub seed_radius_share: f64,
    pub seed_triangles: usize,
    pub patch_limit: usize,
    /// A shape needs this many triangles and this share of the scan's area.
    pub minimum_triangles: usize,
    pub minimum_area_share: f64,
    /// The most seeds tried.
    pub maximum_seeds: usize,
    /// How many places the noise is measured at, and each patch's reach as a share of the size.
    pub noise_samples: usize,
    pub noise_radius_share: f64,
    /// A simpler kind is kept while it takes at least this share of what the best kind takes.
    pub simpler_share: f64,
    /// A shape may always lie this far (mm) from the corners it takes, however clean the scan
    /// reads: for a scan smooth at small scale but off at larger ones (a fused depth-camera scan).
    pub least_tolerance: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            noise_multiple: 2.5,
            form_share: 0.001,
            seed_radius_share: 0.04,
            seed_triangles: 48,
            patch_limit: 20_000,
            minimum_triangles: 24,
            minimum_area_share: 0.001,
            maximum_seeds: 600,
            noise_samples: 200,
            noise_radius_share: 0.015,
            simpler_share: 0.9,
            least_tolerance: 0.0,
        }
    }
}

/// A region of the scan: a shape's, or freeform (`shape` none). A plane's normal faces out of
/// the material, as the scan is wound.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub triangles: Vec<usize>,
    pub shape: Option<Shape>,
    /// In mm².
    pub area: f64,
    /// The root mean square of its corners' distance from the shape (0 for freeform).
    pub rms: f64,
}

/// What Find All found.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// Shapes first, largest first, then freeform regions, largest first.
    pub segments: Vec<Segment>,
    /// The scan's noise, and how close a shape had to lie, in mm.
    pub noise: f64,
    pub tolerance: f64,
    /// The share of the scan's area in shapes.
    pub in_shapes: f64,
    /// Whether it stopped because it was asked to (the segments are what it had).
    pub cancelled: bool,
}

/// The kinds tried, simplest first.
const KINDS: [Kind; 5] = [Kind::Plane, Kind::Cylinder, Kind::Sphere, Kind::Cone, Kind::Torus];
/// The kinds a seed no shape fits at the full reach is tried as at a smaller one: a narrow flat
/// face, and a shaft's journal, rounded into its webs.
const SMALLER_KINDS: [Kind; 2] = [Kind::Plane, Kind::Cylinder];
/// A cylinder read at a smaller reach is a journal only up to this many times the full reach in
/// radius.
const SMALL_ROUND: f64 = 2.0;

/// The points a seed's patch is fitted to, and a growing region each time it is fitted again.
const PATCH_POINTS: usize = 3_000;
const GROWING_POINTS: usize = 6_000;

/// No triangle across an edge.
const NONE: u32 = u32::MAX;

/// A triangle in no segment.
const OPEN: u32 = u32::MAX;

/// Neighbours whose directions differ by more than this meet at a crease.
const CREASE: f64 = 30.0 * std::f64::consts::PI / 180.0;

/// A triangle's direction may lean this far from the shape's and still be on it.
const LEAN: f64 = 20.0 * std::f64::consts::PI / 180.0;

/// A round shape this many times wider than the region it covers is flat (a plane takes it).
const FLAT: f64 = 20.0;

/// The triangles of a scan as Find All reads them, and what it has taken so far.
struct Reading<'a> {
    scan: Scan<'a>,
    /// The triangle across each edge (the edge from corner k to the next), or [`NONE`].
    across: Vec<[u32; 3]>,
    middles: Vec<Vec3>,
    /// Each triangle's unit normal, `Vec3::ZERO` for one gone to a line ([`Reading::normal`]):
    /// an `Option` each was a third larger (8 bytes a triangle, 0.7 GB at 92 million).
    normals: Vec<Vec3>,
    areas: Vec<f64>,
    /// Each triangle's segment, or [`OPEN`].
    label: Vec<u32>,
    /// Visits, by stamp ([`Visits`]).
    visits: Visits,
}

/// Visits of a scan's triangles, by stamp: a triangle is seen in this visit when its stamp is
/// `now`. Kept apart from the [`Reading`] so that shapes can be grown from one seed on several
/// threads at once, each with its own.
/// Stamps of two bytes (all cleared when the count wraps, a few times on a large scan): four, for
/// the six of them Find All keeps, were 2.2 GB at 92 million triangles.
#[derive(Default)]
struct Visits {
    stamp: Vec<u16>,
    now: u16,
}

impl Visits {
    fn new(n: usize) -> Visits {
        Visits { stamp: vec![0; n], now: 0 }
    }

    /// A new visit: no triangle is seen in it yet.
    fn visit(&mut self) -> u16 {
        self.now = self.now.wrapping_add(1);
        if self.now == 0 {
            self.stamp.fill(0);
            self.now = 1;
        }
        self.now
    }

    fn seen(&mut self, t: usize, visit: u16) -> bool {
        match self.stamp.get_mut(t) {
            Some(s) if *s == visit => true,
            Some(s) => {
                *s = visit;
                false
            }
            None => true,
        }
    }
}

impl<'a> Reading<'a> {
    fn new(scan: Scan<'a>) -> Self {
        let n = scan.triangle_count();
        let neighbours = edge_neighbours(&scan);
        let mut across = vec![[NONE; 3]; n];
        for (t, edges) in across.iter_mut().enumerate() {
            let Some(&[a, b, c]) = scan.triangles.get(t) else { continue };
            for n in neighbours.of(&scan, t) {
                let Some(other) = scan.triangles.get(n) else { continue };
                for (k, (p, q)) in [(a, b), (b, c), (c, a)].into_iter().enumerate() {
                    if edges[k] == NONE && other.contains(&p) && other.contains(&q) {
                        edges[k] = n as u32;
                        break;
                    }
                }
            }
        }
        let (middles, normals, areas) = geometry(&scan);
        Reading { scan, across, middles, normals, areas, label: vec![OPEN; n], visits: Visits::new(n) }
    }

    /// The same triangles at `positions` (one for each of the scan's), nothing taken yet.
    fn on<'b>(&self, positions: &'b [Vec3]) -> Reading<'b>
    where
        'a: 'b,
    {
        let scan = Scan::new(positions, self.scan.triangles);
        let (middles, normals, areas) = geometry(&scan);
        let n = middles.len();
        Reading { scan, across: self.across.clone(), middles, normals, areas, label: vec![OPEN; n], visits: Visits::new(n) }
    }

    fn count(&self) -> usize {
        self.middles.len()
    }

    /// Triangle `t`'s unit normal; `None` for a triangle gone to a line.
    fn normal(&self, t: usize) -> Option<Vec3> {
        self.normals.get(t).copied().filter(|n| *n != Vec3::ZERO)
    }

    /// The triangles across `t`'s edges.
    fn beside(&self, t: usize) -> impl Iterator<Item = usize> + '_ {
        self.across.get(t).into_iter().flatten().filter(|&&n| n != NONE).map(|&n| n as usize)
    }

    /// A new visit: no triangle is seen in it yet.
    fn visit(&mut self) -> u16 {
        self.visits.visit()
    }

    fn seen(&mut self, t: usize, visit: u16) -> bool {
        self.visits.seen(t, visit)
    }

    fn is_open(&self, t: usize) -> bool {
        self.label.get(t).is_some_and(|&l| l == OPEN)
    }

    /// The open triangles reached from `seed` across edges whose middles lie within `reach` of
    /// the seed's, at most `limit` of them; with `smooth`, only across edges that are no crease
    /// (the two triangles' directions within [`CREASE`]), so the patch keeps to the one face the
    /// seed is on.
    fn patch(&mut self, seed: usize, reach: f64, limit: usize, smooth: bool) -> Vec<usize> {
        let mut visits = std::mem::take(&mut self.visits);
        let found = self.patch_with(&mut visits, seed, reach, limit, smooth);
        self.visits = visits;
        found
    }

    /// [`Reading::patch`] with the visits `visits` (a thread's own).
    fn patch_with(&self, visits: &mut Visits, seed: usize, reach: f64, limit: usize, smooth: bool) -> Vec<usize> {
        let visit = visits.visit();
        let at = self.middles[seed];
        let cos = CREASE.det_cos();
        visits.seen(seed, visit);
        let mut found = vec![seed];
        let mut head = 0;
        while let Some(&t) = found.get(head) {
            head += 1;
            for n in self.beside(t).collect::<Vec<_>>() {
                if found.len() >= limit {
                    return found;
                }
                let crease = smooth
                    && match (self.normal(t), self.normal(n)) {
                        (Some(x), Some(y)) => x.dot(y) < cos,
                        _ => true,
                    };
                if self.is_open(n) && !crease && self.middles[n].dist(at) <= reach && !visits.seen(n, visit) {
                    found.push(n);
                }
            }
        }
        found
    }

    /// A seed's patch: the smooth face round it within `reach` (twice as far, up to four times,
    /// while it holds too few triangles); where the face is too small for that, the scan round
    /// the seed whatever its creases. A face smaller than the reach (a counterbore's wall, a
    /// boss's side on a large part) is then fitted on its own, not mixed with the faces round it
    /// into a patch no shape fits.
    /// With the visits `visits` (a thread's own).
    fn seed_patch(&self, visits: &mut Visits, seed: usize, reach: f64, options: &Options) -> Vec<usize> {
        for smooth in [true, false] {
            let mut patch = self.patch_with(visits, seed, reach, options.patch_limit, smooth);
            let mut wider = reach;
            while patch.len() < options.seed_triangles && wider < 4.0 * reach {
                wider *= 2.0;
                patch = self.patch_with(visits, seed, wider, options.patch_limit, smooth);
            }
            if patch.len() >= options.seed_triangles / 2 {
                return patch;
            }
        }
        vec![seed]
    }

    /// The open triangles reached from `seeds` that lie on `shape`: every corner within
    /// `tolerance`, its direction within [`LEAN`] of the shape's, and the turn from the triangle
    /// it is reached from within `bend` of the shape's turn there.
    /// With the visits `visits` (a thread's own).
    fn grow_in(&self, visits: &mut Visits, seeds: &[usize], shape: &Shape, tolerance: f64, bend: f64) -> Vec<usize> {
        let visit = visits.visit();
        let cos = LEAN.det_cos();
        let mut found = Vec::new();
        for &s in seeds {
            if self.is_open(s) && !visits.seen(s, visit) {
                found.push(s);
            }
        }
        let mut head = 0;
        while let Some(&t) = found.get(head) {
            head += 1;
            let (from, a) = (self.middles[t], self.normal(t));
            for k in 0..3 {
                let n = self.across[t][k];
                if n == NONE {
                    continue;
                }
                let n = n as usize;
                if !self.is_open(n) || visits.stamp.get(n) == Some(&visit) {
                    continue;
                }
                let Some(corners) = self.scan.corners(n) else { continue };
                if !corners.iter().all(|p| shape.distance(*p).abs() <= tolerance) {
                    continue;
                }
                let (to, b) = (self.middles[n], self.normal(n));
                if let (Some(b), Some(m)) = (b, shape.normal_at(to))
                    && b.dot(m).abs() < cos
                {
                    continue;
                }
                if let (Some(a), Some(b), Some(u), Some(v)) = (a, b, shape.normal_at(from), shape.normal_at(to)) {
                    let turn = |x: Vec3, y: Vec3| x.dot(y).abs().min(1.0).det_acos();
                    if (turn(a, b) - turn(u, v)).abs() > bend {
                        continue;
                    }
                }
                if let Some(st) = visits.stamp.get_mut(n) {
                    *st = visit;
                }
                found.push(n);
            }
        }
        found
    }

    /// The turn allowed between neighbours on `shape`, read from how far it is off in `region`:
    /// half as much again as the most it is off between nearly every pair (the 995th in a
    /// thousand), and at least 2°. Read so, a faceted mesh's turns at its facets' edges, few and
    /// all alike, are allowed, as a noisy scan's are.
    fn bend_slack(&mut self, region: &[usize], shape: &Shape) -> f64 {
        let visit = self.visit();
        for &t in region {
            if let Some(s) = self.visits.stamp.get_mut(t) {
                *s = visit;
            }
        }
        let turn = |x: Vec3, y: Vec3| x.dot(y).abs().min(1.0).det_acos();
        let mut offs = Vec::new();
        for &t in region {
            for n in self.beside(t).filter(|&n| n > t && self.visits.stamp.get(n) == Some(&visit)) {
                let (Some(a), Some(b)) = (self.normal(t), self.normal(n)) else { continue };
                let (Some(u), Some(v)) = (shape.normal_at(self.middles[t]), shape.normal_at(self.middles[n])) else { continue };
                offs.push((turn(a, b) - turn(u, v)).abs());
            }
        }
        (1.5 * crate::fit::high_share(&mut offs, 0.995)).max(2f64.to_radians())
    }

    fn area_of(&self, region: &[usize]) -> f64 {
        region.iter().map(|&t| self.areas[t]).sum()
    }

    /// The root mean square of the region's corners' distance from `shape`.
    fn rms(&self, region: &[usize], shape: &Shape) -> f64 {
        let (mut squares, mut count) = (0.0, 0usize);
        for &t in region {
            for p in self.scan.corners(t).into_iter().flatten() {
                let d = shape.distance(p);
                squares += d * d;
                count += 1;
            }
        }
        if count > 0 { (squares / count as f64).sqrt() } else { 0.0 }
    }

    /// How far across the region is, the diagonal of its box.
    fn across_of(&self, region: &[usize]) -> f64 {
        let mut corners = region.iter().filter_map(|&t| self.scan.corners(t)).flatten();
        let Some(first) = corners.next() else { return 0.0 };
        let (lo, hi) = corners.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
        (hi - lo).len()
    }
}

/// Each triangle's middle, unit normal (`Vec3::ZERO` for a triangle gone to a line) and area.
type Geometry = (Vec<Vec3>, Vec<Vec3>, Vec<f64>);

fn geometry(scan: &Scan) -> Geometry {
    let n = scan.triangle_count();
    let (mut middles, mut normals, mut areas) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
    for t in 0..n {
        match scan.corners(t) {
            Some([a, b, c]) => {
                let cross = (b - a).cross(c - a);
                middles.push((a + b + c) / 3.0);
                normals.push(cross.normalized().unwrap_or(Vec3::ZERO));
                areas.push(cross.len() / 2.0);
            }
            None => {
                middles.push(Vec3::ZERO);
                normals.push(Vec3::ZERO);
                areas.push(0.0);
            }
        }
    }
    (middles, normals, areas)
}

/// Whether `shape`, fitted to a region `across` wide about `at` on a scan `size` across, is no more than a
/// flatter or simpler kind bent by noise or a scan's warp: a round far wider than the region, or
/// wider than the part, a cone as steep as a plane or as narrow as a cylinder.
fn degenerate(shape: &Shape, at: Vec3, across: f64, size: f64) -> bool {
    let wide = |r: f64| r > FLAT * across || r > size;
    match *shape {
        Shape::Plane { .. } => false,
        Shape::Cylinder { radius, .. } | Shape::Sphere { radius, .. } => wide(radius),
        // Its bend across at the region: the radius there over the cosine.
        Shape::Cone { apex, axis, half_angle } => {
            let v = at - apex;
            !(1.0f64.to_radians()..=89.0f64.to_radians()).contains(&half_angle) || wide((v - axis * v.dot(axis)).len() / half_angle.det_cos())
        }
        Shape::Torus { major, minor, .. } => wide(minor) || major > size,
    }
}

/// The scan's noise: a quadric fitted to the patch round each of `samples` triangles spread over
/// the scan, and the lower middle (the 30th in a hundred) of how far their points stray from it,
/// so that patches across a crease, which stray far, do not count.
fn noise(reading: &mut Reading, options: &Options, size: f64) -> f64 {
    spread_read(reading, options, size, true)
}

/// How smooth a copy smoothed for Find All reads ([`smoothed`]): the quadric's spread as it was
/// read before the noise was read true (each patch the reach alone, every corner of its triangles,
/// nothing for the quadric's own share). The copy is smoothed until this is small enough, which
/// was set against it: read true, a smoothed copy's waves longer than its triangles keep it from
/// ever reading as small, and the copy is smoothed until its chamfers are rounds.
fn smoothness(reading: &mut Reading, options: &Options, size: f64) -> f64 {
    spread_read(reading, options, size, false)
}

/// The lower middle (the 30th in a hundred) of the quadric's spread over patches all over the
/// scan; with `true_noise`, each patch holding enough points (each once) for the quadric's six
/// numbers to take little of their spread, and their share given back.
fn spread_read(reading: &mut Reading, options: &Options, size: f64, true_noise: bool) -> f64 {
    let n = reading.count();
    if n == 0 {
        return 0.0;
    }
    let reach = options.noise_radius_share * size;
    let step = (n / options.noise_samples.max(1)).max(1);
    let mut spreads = Vec::new();
    for t in (0..n).step_by(step) {
        if reading.areas[t] > 0.0 {
            let mut patch = reading.patch(t, reach, 400, false);
            let spread = if true_noise {
                // Enough points for the quadric's six numbers to take little of their spread: on a
                // small part the reach holds only a dozen, and the noise read a fifth low.
                let mut wider = reach;
                while patch.len() < NOISE_TRIANGLES && wider < 4.0 * reach {
                    wider *= 2.0;
                    patch = reading.patch(t, wider, 400, false);
                }
                (patch.len() >= 8).then(|| quadric_spread(&reading.scan, &patch)).flatten()
            } else {
                let corners: Vec<Vec3> = patch.iter().filter_map(|&t| reading.scan.corners(t)).flatten().collect();
                (patch.len() >= 8).then(|| quadric_spread_of(&corners)).flatten()
            };
            spreads.extend(spread);
        }
    }
    if spreads.is_empty() {
        return 0.0;
    }
    spreads.sort_by(f64::total_cmp);
    spreads[(spreads.len() * 3) / 10]
}

/// The noise as Find All reads it ([`noise`]) on `scan`, its patches reaching `reach` (widened
/// to hold enough points): for a piece of a scan, where a share of the piece's own size means
/// nothing. `None` with nothing to read.
pub(crate) fn noise_within(scan: &Scan, reach: f64) -> Option<f64> {
    let mut reading = Reading::new(*scan);
    let size = scan.extent();
    if !(size > 0.0 && reach > 0.0) {
        return None;
    }
    let options = Options { noise_radius_share: reach / size, ..Options::default() };
    let noise = noise(&mut reading, &options, size);
    (noise > 0.0).then_some(noise)
}

/// A noise patch is widened (up to four times the reach) until it holds this many triangles.
const NOISE_TRIANGLES: usize = 80;

/// How far the patch's points stray from the quadric `z = a x² + b xy + c y² + d x + e y + f`
/// fitted to them in the frame of their plane: the root mean square, each point once (a corner
/// of six triangles is one point), the quadric's six numbers taking their share of the spread.
fn quadric_spread(scan: &Scan, patch: &[usize]) -> Option<f64> {
    let mut corners: Vec<u32> = patch.iter().filter_map(|&t| scan.triangles.get(t)).flatten().copied().collect();
    corners.sort_unstable();
    corners.dedup();
    let points: Vec<Vec3> = corners.iter().filter_map(|&v| scan.positions.get(v as usize).copied()).collect();
    let m = points.len() as f64;
    if points.len() < 12 {
        return None;
    }
    quadric_spread_of(&points).map(|spread| spread * (m / (m - 6.0)).sqrt())
}

/// How far `points` stray from the quadric fitted to them in the frame of their plane: the root
/// mean square.
pub(crate) fn quadric_spread_of(points: &[Vec3]) -> Option<f64> {
    let middle = points.iter().fold(Vec3::ZERO, |s, p| s + *p) / points.len().max(1) as f64;
    let mut spread = [[0.0f64; 3]; 3];
    for p in points {
        let d = *p - middle;
        let d = [d.x, d.y, d.z];
        for (row, di) in spread.iter_mut().zip(d) {
            for (cell, dj) in row.iter_mut().zip(d) {
                *cell += di * dj;
            }
        }
    }
    let (_, axes) = solidcraft_geom::inertia::principal(&spread, 0.0)?;
    let normal = axes[0].normalized()?;
    let (u, v) = crate::in_plane(normal);
    let (mut a, mut b) = ([[0.0f64; 6]; 6], [0.0f64; 6]);
    for p in points {
        let d = *p - middle;
        let (x, y, z) = (d.dot(u), d.dot(v), d.dot(normal));
        let row = [x * x, x * y, y * y, x, y, 1.0];
        for i in 0..6 {
            b[i] += row[i] * z;
            for j in 0..6 {
                a[i][j] += row[i] * row[j];
            }
        }
    }
    let q = solve6(a, b)?;
    let squares: f64 = points
        .iter()
        .map(|p| {
            let d = *p - middle;
            let (x, y, z) = (d.dot(u), d.dot(v), d.dot(normal));
            let off = z - (q[0] * x * x + q[1] * x * y + q[2] * y * y + q[3] * x + q[4] * y + q[5]);
            off * off
        })
        .sum();
    Some((squares / points.len() as f64).sqrt())
}

/// The 6 × 6 system `a x = b` by Gaussian elimination with partial pivoting; `None` if singular.
fn solve6(mut a: [[f64; 6]; 6], mut b: [f64; 6]) -> Option<[f64; 6]> {
    for col in 0..6 {
        let pivot = (col..6).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if !(a[pivot][col].abs() > 1e-300) {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let (pivot_row, pivot_b) = (a[col], b[col]);
        for (row, rhs) in a.iter_mut().zip(b.iter_mut()).skip(col + 1) {
            let f = row[col] / pivot_row[col];
            for (cell, p) in row.iter_mut().zip(pivot_row).skip(col) {
                *cell -= f * p;
            }
            *rhs -= f * pivot_b;
        }
    }
    let mut x = [0.0; 6];
    for row in (0..6).rev() {
        let sum: f64 = (row + 1..6).map(|k| a[row][k] * x[k]).sum();
        x[row] = (b[row] - sum) / a[row][row];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// How deep each triangle lies inside the smooth part of the scan: its count of edges from the
/// nearest crease or open edge.
fn depths(reading: &Reading) -> Vec<u32> {
    let n = reading.count();
    let mut depth = vec![u32::MAX; n];
    let mut queue = Vec::new();
    let cos = CREASE.det_cos();
    for (t, slot) in depth.iter_mut().enumerate() {
        let edge = reading.across[t].iter().any(|&a| {
            a == NONE
                || match (reading.normal(t), reading.normal(a as usize)) {
                    (Some(x), Some(y)) => x.dot(y) < cos,
                    _ => true,
                }
        });
        if edge {
            *slot = 0;
            queue.push(t);
        }
    }
    let mut head = 0;
    while let Some(&t) = queue.get(head) {
        head += 1;
        let next = depth[t].saturating_add(1);
        for n in reading.beside(t) {
            if depth[n] == u32::MAX {
                depth[n] = next;
                queue.push(n);
            }
        }
    }
    depth
}

/// A shape grown from a seed: the shape fitted again as its region grows, while it grows by a
/// tenth, then once more against the final shape. `None` when no shape of the kind fits the patch.
/// Grown by distance and direction alone: a shape that runs on over a neighbour in tangency gives
/// it back when the neighbour's own shape retakes it ([`retaken`]).
fn grow_kind(
    reading: &Reading,
    visits: &mut Visits,
    seed: usize,
    patch: &[usize],
    kind: Kind,
    tolerance: f64,
    size: f64,
) -> Option<(Shape, Vec<usize>)> {
    let mut shape = fit::shape_of_sampled(&reading.scan, patch, kind, PATCH_POINTS)?;
    // The patch must be the shape before it is grown: a kind that cannot follow it strays.
    if reading.rms(patch, &shape) > tolerance || degenerate(&shape, reading.middles[seed], reading.across_of(patch), size) && kind != Kind::Plane {
        return None;
    }
    let mut region = patch.to_vec();
    for _ in 0..16 {
        let grown = reading.grow_in(visits, &[seed], &shape, tolerance, f64::INFINITY);
        let more = grown.len() * 10 >= region.len() * 11;
        let refit = fit::refined(&reading.scan, &grown, &shape, GROWING_POINTS);
        region = grown;
        if let Some(next) = refit {
            shape = next;
        }
        if !more {
            break;
        }
    }
    let region = reading.grow_in(visits, &[seed], &shape, tolerance, f64::INFINITY);
    let shape = fit::refined(&reading.scan, &region, &shape, GROWING_POINTS).unwrap_or(shape);
    if degenerate(&shape, reading.middles[seed], reading.across_of(&region), size) {
        return None;
    }
    Some((shape, region))
}

/// A scan whose typical triangle edge is longer than this share of its size is coarse: a fused
/// depth-camera scan, smooth at the scale of its triangles (its noise reads small) but off its
/// surfaces by a good part of an edge, so shapes fitted within its noise break each face into
/// pieces.
const COARSE_EDGE_SHARE: f64 = 0.01;
/// How close a shape must lie to a coarse scan, as a share of its typical edge.
const COARSE_TOLERANCE_SHARE: f64 = 0.4;

/// The least tolerance a scan `size` across with triangles `edge` long needs for being coarse
/// (see [`COARSE_EDGE_SHARE`]): 0 for a fine scan.
pub fn coarse_tolerance(edge: f64, size: f64) -> f64 {
    if edge > COARSE_EDGE_SHARE * size { COARSE_TOLERANCE_SHARE * edge } else { 0.0 }
}

/// How close a shape must lie to a scan `size` across with `noise`.
fn tolerance_of(options: &Options, noise: f64, size: f64) -> f64 {
    (options.noise_multiple * noise).max(options.form_share * size).max(options.least_tolerance).max(1e-9)
}

/// Find All on `scan`. `cancelled` is asked between seeds; once it says so, the segments are what
/// it had, every triangle still in one.
///
/// A scan whose noise is large against its triangles (a fine scanner mesh, not thinned) can turn
/// each triangle further off its surface than any test of direction allows, and then next to
/// nothing is found. Such a scan, when it finds less than [`FOUND_ENOUGH`] of its area in shapes,
/// is read again on a copy smoothed by Denoise's filter, which keeps the edges: each shape found
/// there is fitted again on the scan, its region freeform where it is no shape there, and every
/// segment is measured on the scan. The answer with more of the scan in shapes is kept. Asked
/// only when the first reading fails, a scan it reads well keeps its answer, wherever the scan
/// lies and however its triangles are ordered.
///
/// A scan much of whose area is in triangles long against its size ([`Coarse`]: a CAD model's
/// slivers, a thinned scan) starves the rules that count triangles. A very coarse one is read cut
/// finer, its edges no longer than [`COARSE`] of its size, and each of its triangles then takes
/// the shape that covers most of it, fitted again to its own triangles. A scan only somewhat
/// coarse (a fusion scanner's mesh) is read as it is first, and cut finer only when that finds
/// less than [`READ_WELL`] of it in shapes; the answer with more in shapes is kept.
pub fn find_all(scan: &Scan, options: &Options, cancelled: &dyn Fn() -> bool) -> Outcome {
    let _span = solidcraft_profile::span("scan", "find all").arg("triangles", scan.triangle_count());
    let cut = || {
        let finer = {
            let _span = solidcraft_profile::span("scan", "find all: cut finer");
            crate::subdivide::finer(scan, COARSE * scan.extent(), MOST_CUT)?
        };
        let found = read(&finer.scan(), options, cancelled);
        let _span = solidcraft_profile::span("scan", "find all: carried back");
        Some(carried_back(scan, &finer, found, options))
    };
    let how = {
        let _span = solidcraft_profile::span("scan", "find all: how coarse");
        coarse(scan)
    };
    match how {
        Coarse::Very => cut().unwrap_or_else(|| read(scan, options, cancelled)),
        Coarse::Somewhat => {
            let plain = read(scan, options, cancelled);
            if plain.cancelled || plain.in_shapes >= READ_WELL {
                return plain;
            }
            match cut() {
                Some(finer) if finer.cancelled || finer.in_shapes > plain.in_shapes => finer,
                _ => plain,
            }
        }
        Coarse::Not => {
            let plain = read(scan, options, cancelled);
            if plain.cancelled || plain.in_shapes >= READ_WELL {
                return plain;
            }
            match coarser(scan, options, &plain, cancelled) {
                Some(found) if found.cancelled || found.in_shapes > plain.in_shapes => found,
                _ => plain,
            }
        }
    }
}

/// A scan whose noise is this share of its typical edge or more has triangles too fine to read it
/// by: their normals are mostly noise.
const COARSEN_ABOVE: f64 = 0.6;
/// The coarser copy's triangles are about this many times the noise long.
const COARSE_EDGE_NOISES: f64 = 3.0;

/// Find All on a copy of `scan` reduced to triangles a few times its noise long
/// ([`COARSE_EDGE_NOISES`]), when the noise is as large against its own triangles as
/// [`COARSEN_ABOVE`] (a bracket at 0.1 mm of noise in 0.1 mm triangles: nothing found, against all
/// of it at 0.2 mm, and its smoothed copy no better): the reduction averages many points into each
/// of the copy's, and its normals follow the surface. Each triangle of the scan takes the shape of
/// the copy's triangle nearest it, every shape is fitted again on the scan's own triangles, and they
/// are judged at the scan's noise (`plain`'s reading). `None` when the scan is not that noisy, or
/// the copy would not be much coarser.
fn coarser(scan: &Scan, options: &Options, plain: &Outcome, cancelled: &dyn Fn() -> bool) -> Option<Outcome> {
    let edge = crate::remesh::typical_edge(scan);
    if !(edge > 0.0 && plain.noise >= COARSEN_ABOVE * edge) {
        return None;
    }
    let area: f64 = (0..scan.triangle_count()).filter_map(|t| scan.corners(t)).map(|[a, b, c]| (b - a).cross(c - a).len() / 2.0).sum();
    let long = COARSE_EDGE_NOISES * plain.noise;
    // An equilateral triangle `long` on a side covers √3 / 4 of its square.
    let target = (area / (0.433 * long * long)).ceil() as usize;
    if !(target >= 4 && 2 * target <= scan.triangle_count()) {
        return None;
    }
    let reduced = {
        let _span = solidcraft_profile::span("scan", "find all: coarser copy");
        crate::reduce::reduce(scan, crate::reduce::Settings { target, max_error: 0.0, keep_rim: true })?
    };
    let copy = Scan::new(&reduced.positions, &reduced.triangles);
    let found = read(&copy, options, cancelled);
    // Each of the copy's triangles' segment, and each of the scan's the one nearest its middle.
    let mut label = vec![u32::MAX; copy.triangle_count()];
    for (index, segment) in found.segments.iter().enumerate().filter(|(_, s)| s.shape.is_some()) {
        for &t in &segment.triangles {
            if let Some(slot) = label.get_mut(t) {
                *slot = index as u32;
            }
        }
    }
    let tree = solidcraft_geom::compare::TriangleTree::of(copy.positions, copy.triangles);
    let mut regions: Vec<Vec<usize>> = vec![Vec::new(); found.segments.len()];
    for t in 0..scan.triangle_count() {
        let Some([a, b, c]) = scan.corners(t) else { continue };
        let Some((_, near)) = tree.nearest((a + b + c) / 3.0) else { continue };
        if let Some(region) = label.get(near as usize).and_then(|&k| regions.get_mut(k as usize)) {
            region.push(t);
        }
    }
    Some(refitted_on(scan, &found.segments, regions, plain.noise, plain.tolerance, found.cancelled, options))
}

/// A triangle whose longest edge is more than this share of the scan's size is coarse: fewer of
/// it than a patch of the noise or a seed needs lie in one. A scan is cut finer to this share, so
/// that none is coarse, at most [`MOST_CUT`] triangles. Cut to half of it, the T-LESS CAD models
/// read hardly better (75% of their area in shapes against 74%) and take half as long again.
const COARSE: f64 = 0.01;
/// A scan with more than this share of its area in coarse triangles is coarse.
const COARSE_AREA: f64 = 0.25;
/// A scan coarse at twice [`COARSE`] is very coarse. Every T-LESS CAD model and every scan
/// reduced to 30% or less has half its area or more in triangles that long; a fusion scanner's
/// mesh as it comes, a fifth or less.
const VERY_COARSE: f64 = 2.0 * COARSE;
/// A somewhat coarse scan read as it is with this share of its area in shapes keeps its answer.
const READ_WELL: f64 = 0.9;
const MOST_CUT: usize = 4_000_000;

/// How coarse a scan's triangles are against its size, by the share of its area in long ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coarse {
    Not,
    Somewhat,
    Very,
}

fn coarse(scan: &Scan) -> Coarse {
    let size = scan.extent();
    let (mut long, mut very, mut total) = (0.0, 0.0, 0.0);
    for [a, b, c] in (0..scan.triangle_count()).filter_map(|t| scan.corners(t)) {
        let area = (b - a).cross(c - a).len() / 2.0;
        let edge = a.dist(b).max(b.dist(c)).max(c.dist(a));
        total += area;
        if edge > COARSE * size {
            long += area;
        }
        if edge > VERY_COARSE * size {
            very += area;
        }
    }
    if very > COARSE_AREA * total {
        Coarse::Very
    } else if long > COARSE_AREA * total {
        Coarse::Somewhat
    } else {
        Coarse::Not
    }
}

/// What was found on the scan cut finer, carried back to its own triangles: each takes the shape
/// whose pieces cover most of its area, or none; what no shape takes is freeform, measured on the
/// scan.
fn carried_back(scan: &Scan, finer: &crate::subdivide::Finer, found: Outcome, options: &Options) -> Outcome {
    let n = scan.triangle_count();
    let fine = finer.scan();
    // Each triangle's area under each shape (by its index in `found`).
    let mut under: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    for (index, segment) in found.segments.iter().enumerate().filter(|(_, s)| s.shape.is_some()) {
        for &t in &segment.triangles {
            let (Some(&parent), Some([a, b, c])) = (finer.parent.get(t), fine.corners(t)) else { continue };
            let Some(slot) = under.get_mut(parent as usize) else { continue };
            let area = (b - a).cross(c - a).len() / 2.0;
            match slot.iter_mut().find(|(i, _)| *i == index) {
                Some(entry) => entry.1 += area,
                None => slot.push((index, area)),
            }
        }
    }
    let mut regions: Vec<Vec<usize>> = vec![Vec::new(); found.segments.len()];
    for (t, shares) in under.iter().enumerate() {
        if let Some(&(index, _)) = shares.iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))) {
            regions[index].push(t);
        }
    }
    // Each shape fitted again to its own triangles of the scan: a CAD model's corners lie on the
    // surface and the flat of its triangles inside it, so the points the cut added would draw a
    // shape in (a cylinder of 48 sides by two thirds of its sag).
    refitted_on(scan, &found.segments, regions, found.noise, found.tolerance, found.cancelled, options)
}

/// The shapes of `segments` (found on a copy of `scan`), each on its `regions` of the scan's own
/// triangles and fitted again to them (kept as found where that fits them no closer); what no
/// shape takes is freeform, measured on the scan, at `noise` and `tolerance`.
fn refitted_on(
    scan: &Scan,
    segments: &[Segment],
    regions: Vec<Vec<usize>>,
    noise: f64,
    tolerance: f64,
    cancelled: bool,
    options: &Options,
) -> Outcome {
    let mut reading = Reading::new(*scan);
    let shapes: Vec<(Shape, Vec<usize>)> = segments
        .iter()
        .zip(regions)
        .filter_map(|(segment, region)| Some((segment.shape?, region)).filter(|(_, r)| !r.is_empty()))
        .map(|(shape, region)| {
            let refit = fit::refined(scan, &region, &shape, GROWING_POINTS).filter(|r| r.kind() == shape.kind());
            let closer = refit.filter(|r| reading.rms(&region, r) <= reading.rms(&region, &shape));
            (closer.unwrap_or(shape), region)
        })
        .collect();
    for (id, (_, region)) in shapes.iter().enumerate() {
        for &t in region {
            reading.label[t] = id as u32;
        }
    }
    let total: f64 = reading.areas.iter().sum();
    // Slivers are told by area alone: the scan's own triangles are few.
    finished(&mut reading, shapes, noise, tolerance, 0, options.minimum_area_share * total, cancelled)
}

/// Find All on `scan` as it is.
fn read(scan: &Scan, options: &Options, cancelled: &dyn Fn() -> bool) -> Outcome {
    let _span = solidcraft_profile::span("scan", "read").arg("triangles", scan.triangle_count());
    let mut reading = {
        let _span = solidcraft_profile::span("scan", "read: set up");
        Reading::new(*scan)
    };
    let size = scan.extent();
    let total: f64 = reading.areas.iter().sum();
    let noise = {
        let _span = solidcraft_profile::span("scan", "read: noise");
        noise(&mut reading, options, size)
    };
    let edge = crate::remesh::typical_edge(scan);
    let tolerance = tolerance_of(options, noise, size).max(coarse_tolerance(edge, size));
    let least_area = options.minimum_area_share * total;
    let noisy = edge > 0.0 && noise > SMOOTH_ABOVE * edge;
    // A noisy scan whose first seeds find next to nothing is read on the copy without trying the rest.
    let give_up = noisy.then_some(GIVE_UP_AFTER);
    let (shapes, stopped) = shapes_on(&mut reading, options, tolerance, least_area, give_up, cancelled);
    let first = finished(&mut reading, shapes, noise, tolerance, options.minimum_triangles, least_area, stopped);
    if !noisy || first.cancelled || first.in_shapes >= FOUND_ENOUGH {
        return first;
    }
    let copy = {
        let _span = solidcraft_profile::span("scan", "read: smoothed copy");
        smoothed(&reading, options, edge, size)
    };
    let Some(copy) = copy else { return first };
    // Only the directions are the copy's to give: how close a shape must lie is the scan's.
    let mut on_copy = reading.on(&copy);
    let (found, stopped) = shapes_on(&mut on_copy, options, tolerance, least_area, None, cancelled);
    let shapes = {
        let _span = solidcraft_profile::span("scan", "read: refitted on the scan");
        refitted(&mut reading, &on_copy, found, noise, tolerance, size)
    };
    drop(on_copy);
    let second = finished(&mut reading, shapes, noise, tolerance, options.minimum_triangles, least_area, stopped);
    if second.in_shapes > first.in_shapes { second } else { first }
}

/// A scan that finds less than this share of its area in shapes, and is noisy against its
/// triangles (noise above [`SMOOTH_ABOVE`] of the typical edge), is read again on a smoothed copy.
/// Nearly all of it: noise that tilts the triangles breaks a plate's faces into dozens of small
/// planes, cones and tori that together still hold over half of it (a plate at 0.1 mm noise on
/// 0.5 mm triangles read 59 planes, 11 cones and 16 tori over 55 %; on the copy, 6 planes and its
/// holes over 99 %).
const FOUND_ENOUGH: f64 = 0.9;

/// How many times a seed no shape fits is tried again at half the reach before it is given up:
/// down to an eighth of [`Options::seed_radius_share`] of the scan's size.
const SMALLER_REACHES: usize = 3;
/// A shape read off a smaller patch is kept where it grows to at least this share of the full
/// patch's area.
const GROWN_SHARE: f64 = 1.0;
/// (Set at 0.05 while the noise was read a fifth low on the small parts it was tried on, 0.81 of
/// it: the same share of the true noise.)
const SMOOTH_ABOVE: f64 = 0.06;
/// A noisy scan's first reading stops after this many seeds when they have found less than
/// [`FOUND_NOTHING`] of its area in shapes: it is read on the copy.
const GIVE_UP_AFTER: usize = 100;
const FOUND_NOTHING: f64 = 0.01;
/// The copy is smoothed until it reads this smooth ([`smoothness`]), against the typical edge, or
/// for at most [`MOST_PASSES`] passes.
const SMOOTH_TO: f64 = 0.02;
const MOST_PASSES: usize = 64;
/// ... or until a pass takes off less than this share of what is left. A scan as noisy as half its
/// triangles (0.3 mm on 0.5 mm) wants dozens of passes, each taking off 3 to 8 %: after 8 its faces
/// still broke into dozens of planes (a plate read 41 % in shapes; after 64, 96 %).
const STALLED: f64 = 0.01;
/// A copy that keeps more than this share of its roughness ([`smoothness`]) had none to take away: what was measured
/// was the scan's own shape on triangles too coarse for the patches it is measured on.
const MOST_NOISE_KEPT: f64 = 0.5;

/// The scan smoothed (its typical edge `edge`) for finding its regions on; `None` when smoothing
/// does not halve its noise.
fn smoothed(reading: &Reading, options: &Options, edge: f64, size: f64) -> Option<Vec<Vec3>> {
    let before = smoothness(&mut reading.on(reading.scan.positions), options, size);
    let mut kept = before;
    let (copy, _) = crate::denoise::smoothed_until(&reading.scan, MOST_PASSES, |positions| {
        let last = kept;
        kept = smoothness(&mut reading.on(positions), options, size);
        kept <= SMOOTH_TO * edge || kept > (1.0 - STALLED) * last
    })?;
    (kept <= MOST_NOISE_KEPT * before).then_some(copy)
}

/// A more complex kind replaces the kind found on the smoothed copy where it lies at most this
/// share as far from the copy (root mean square), and the simpler kind is off the copy by at
/// least [`OFF_BY`] of the scan's noise more than it: with the scan's noise allowed, a band of a
/// cone lies near enough a sphere, the simpler kind, for the sphere to take it whole, while on
/// the copy, its noise gone, the cone lies clearly closer. A plane stays a plane however a torus,
/// freer, follows the little the smoothing left.
/// (`OFF_BY` was 0.25 of the noise read a fifth low: the same share of the true noise.)
const CLOSER: f64 = 0.9;
const OFF_BY: f64 = 0.2;
/// A plane takes a region found curved on the copy when it lies on the scan's own points there
/// within this share of the tolerance.
const FLAT_WITHIN: f64 = 0.5;

/// The shapes found on the smoothed `copy`, each of the kind that lies closest there (a more
/// complex one only when it is clearly closer) and fitted again on the scan itself: kept, its
/// triangles labelled, where it lies on the scan as closely as a shape must (its corners' root mean
/// square within the tolerance, and no flatter kind bent); otherwise its triangles are left open.
fn refitted(
    reading: &mut Reading,
    copy: &Reading,
    found: Vec<(Shape, Vec<usize>)>,
    noise: f64,
    tolerance: f64,
    size: f64,
) -> Vec<(Shape, Vec<usize>)> {
    reading.label.fill(OPEN);
    let mut kept = Vec::new();
    for (shape, region) in found {
        let at = region.first().map_or(Vec3::ZERO, |&t| reading.middles[t]);
        let across = reading.across_of(&region);
        let (mut kind_of, mut closest) = (shape, copy.rms(&region, &shape));
        for &kind in KINDS.iter().skip_while(|&&k| k != shape.kind()).skip(1) {
            let Some(other) = fit::shape_of_sampled(&copy.scan, &region, kind, GROWING_POINTS) else { continue };
            let rms = copy.rms(&region, &other);
            // How far the closer kind's shape is from the other's, against the scan's noise.
            let apart = (closest * closest - rms * rms).max(0.0).sqrt();
            if rms < CLOSER * closest && apart > OFF_BY * noise && !degenerate(&other, at, across, size) {
                (kind_of, closest) = (other, rms);
            }
        }
        // Smoothing rounds a narrow flat face over at its edges (a chamfer a few triangles wide),
        // and on the copy it reads as a strip of cylinder or cone. The scan itself says which it
        // is: a plane that lies on the region's own points within half the tolerance (the
        // tolerance is three times the noise: the noise and half as much again) is the shape,
        // also where the curved kind, fitted to the scan, is no shape at all. Only a plane: a
        // band of a cone lies that near a sphere too, and is the cone.
        let flat = (kind_of.kind() != Kind::Plane)
            .then(|| fit::shape_of_sampled(&reading.scan, &region, Kind::Plane, GROWING_POINTS))
            .flatten()
            .filter(|flat| reading.rms(&region, flat) <= FLAT_WITHIN * tolerance);
        let refit = match flat {
            Some(flat) => flat,
            None => {
                let Some(refit) = fit::refined(&reading.scan, &region, &kind_of, GROWING_POINTS) else { continue };
                if reading.rms(&region, &refit) > tolerance || degenerate(&refit, at, across, size) {
                    continue;
                }
                refit
            }
        };
        let id = kept.len() as u32;
        for &t in &region {
            reading.label[t] = id;
        }
        kept.push((refit, region));
    }
    kept
}

/// A thread's visits for trying seeds: one for the seed's patch, one for each kind grown.
struct Slot {
    patch: Visits,
    kinds: Vec<std::sync::Mutex<Visits>>,
}

impl Slot {
    fn new(n: usize) -> Slot {
        Slot { patch: Visits::new(n), kinds: KINDS.iter().map(|_| std::sync::Mutex::new(Visits::new(n))).collect() }
    }

    /// Each visits' count now, patch first, kinds after.
    fn counts(&self) -> Vec<u16> {
        std::iter::once(self.patch.now).chain(self.kinds.iter().map(|k| k.lock().map_or(0, |k| k.now))).collect()
    }

    /// Whether the try whose visits ran over `windows` (each visits' count before and after it)
    /// saw triangle `t`, taken or passed over; also when a count wrapped round in it, which
    /// clears the stamps (seen, to be safe).
    fn reached(&self, t: usize, windows: &[(u16, u16)]) -> bool {
        let stamped = |v: &Visits, (before, after): (u16, u16)| after < before || v.stamp.get(t).is_some_and(|&s| s > before && s <= after);
        let mut all = std::iter::once(windows.first().is_some_and(|w| stamped(&self.patch, *w)));
        all.any(|x| x) || self.kinds.iter().zip(windows.iter().skip(1)).any(|(k, w)| k.lock().map_or(true, |k| stamped(&k, *w)))
    }
}

/// What trying one seed found: the shape and region it keeps (with its area), the triangles set
/// aside as tried, and the windows of its slot's visits it ran over ([`Slot::reached`]).
struct Tried {
    found: Option<(Shape, Vec<usize>, f64)>,
    set_aside: Vec<usize>,
    windows: Vec<(u16, u16)>,
}

/// One seed tried, with the visits of `slot`, against `reading` as it stands. Its patch at the
/// full reach; where no shape fits it (a journal of a long shaft, its patch taking in the rounds
/// and webs it runs into in tangency), at half the reach, down to an eighth
/// ([`SMALLER_REACHES`]). Where one fits only the patch it fits is set aside; where none does,
/// the full patch, as without the retry.
fn try_seed(reading: &Reading, slot: &mut Slot, seed: usize, reach: f64, options: &Options, tolerance: f64, size: f64) -> Tried {
    let before = slot.counts();
    let mut found: Option<(Shape, Vec<usize>, f64)> = None;
    let mut full_area = None;
    let mut first_patch: Option<Vec<usize>> = None;
    let mut last_patch = Vec::new();
    let mut at = reach;
    for _ in 0..=SMALLER_REACHES {
        let patch = reading.seed_patch(&mut slot.patch, seed, at, options);
        if patch.len() < options.seed_triangles / 2 {
            break;
        }
        let patch_area = reading.area_of(&patch);
        let full = *full_area.get_or_insert(patch_area);
        // Each kind grown; the one that takes most, or a simpler one taking nearly as much. At a
        // smaller reach only a plane (a narrow flat face) and a cylinder (a shaft's journal between
        // its webs), each kept only where it grows to the full patch's scale (below): an organic
        // region tried again would only break into pieces. The kinds are grown side by side, each
        // with its own visits; kept in the kinds' order.
        let kinds: &[Kind] = if at == reach { &KINDS } else { &SMALLER_KINDS };
        let kind_visits = &slot.kinds;
        let grown: Vec<(Shape, Vec<usize>, f64)> = crate::par::map(kinds.len(), |i| {
            let kind = kinds.get(i)?;
            // A kind's own visits: SMALLER_KINDS' cylinder those of KINDS' cylinder.
            let k = KINDS.iter().position(|x| x == kind)?;
            let mut visits = kind_visits.get(k)?.lock().ok()?;
            let (shape, region) = grow_kind(reading, &mut visits, seed, &patch, *kind, tolerance, size)?;
            let area = reading.area_of(&region);
            Some((shape, region, area))
        })
        .into_iter()
        .flatten()
        .collect();
        // A seed at the end of a narrow flat face (where a chamfer meets the next at a corner) can
        // have a patch no plane fits while a gently bent cone does, and the cone then grows over
        // the whole face (a 2.8 mm chamfer read as a cone 26 mm in radius, and not read as a
        // chamfer). Where no plane grew, one is grown from the region the curved kind took, when
        // it lies on it within the tolerance, and kept as any simpler kind is: taking nearly as much.
        let mut grown = grown;
        if at == reach
            && !grown.iter().any(|g| g.0.kind() == Kind::Plane)
            && let Some(most) = grown.iter().max_by(|a, b| a.2.total_cmp(&b.2)).map(|g| g.1.clone())
            && let Some(k) = KINDS.iter().position(|x| *x == Kind::Plane)
            && let Some(mut visits) = kind_visits.get(k).and_then(|v| v.lock().ok())
            && let Some((shape, region)) = grow_kind(reading, &mut visits, seed, &most, Kind::Plane, tolerance, size)
        {
            let area = reading.area_of(&region);
            grown.insert(0, (shape, region, area));
        }
        if first_patch.is_none() {
            first_patch = Some(patch.clone());
        }
        last_patch = patch;
        let chosen =
            grown.iter().map(|g| g.2).max_by(f64::total_cmp).and_then(|most| grown.into_iter().find(|g| g.2 >= options.simpler_share * most));
        // A shape read off a smaller patch must be a round of about the patch's size (a journal),
        // not a wide curve any small patch of a freeform surface fits, and grow into a face of the
        // full patch's scale.
        // A plane read off a smaller patch is a narrow flat face (a water pump's gasket flange,
        // round its bolt holes and between its edges, narrower than a full patch: 2026-12-12),
        // kept as a journal is, where it grows into a face of the full patch's scale.
        let small_round = |shape: &Shape| matches!(*shape, Shape::Cylinder { radius, .. } if radius <= SMALL_ROUND * reach);
        let small_kept = |shape: &Shape| small_round(shape) || shape.kind() == Kind::Plane;
        if let Some(g) = chosen.filter(|g| at == reach || (g.2 >= GROWN_SHARE * full && small_kept(&g.0))) {
            found = Some(g);
            break;
        }
        at *= 0.5;
    }
    let set_aside = if found.is_some() { last_patch } else { first_patch.unwrap_or(last_patch) };
    let windows = before.into_iter().zip(slot.counts()).collect();
    Tried { found, set_aside, windows }
}

/// How many seeds are tried at once on a scan of `n` triangles: as many as there are threads,
/// while their visits ([`Slot`], two bytes a triangle for the patch and each kind) take no more
/// than [`SEED_SLOTS_MEMORY`]; one, as before, on a scan too large for two.
fn seed_batch(n: usize) -> usize {
    let slot = 2 * n.max(1) * (KINDS.len() + 1);
    (SEED_SLOTS_MEMORY / slot).clamp(1, crate::par::threads())
}

/// The most memory the visits of seeds tried at once take: 1 GiB.
const SEED_SLOTS_MEMORY: usize = 1 << 30;

/// The shapes on `reading`, each its triangles labelled; and whether it stopped because it was
/// asked to. With `give_up`, it stops after that many seeds if they found next to nothing.
fn shapes_on(
    reading: &mut Reading,
    options: &Options,
    tolerance: f64,
    least_area: f64,
    give_up: Option<usize>,
    cancelled: &dyn Fn() -> bool,
) -> (Vec<(Shape, Vec<usize>)>, bool) {
    let _span = solidcraft_profile::span("scan", "read: shapes from seeds");
    let n = reading.count();
    let total: f64 = reading.areas.iter().sum();
    let mut found_area = 0.0;
    let size = reading.scan.extent();
    let reach = options.seed_radius_share * size;

    // Seeds, deepest first.
    let seeding = solidcraft_profile::span("scan", "read: seed order");
    let depth = depths(reading);
    // As u32 (a scan's triangles are numbered so): half the memory of usize, 0.4 GB at 92 million.
    let mut order: Vec<u32> = (0..n).filter(|&t| reading.areas[t] > 0.0).map(|t| t as u32).collect();
    order.sort_by_key(|&t| (std::cmp::Reverse(depth[t as usize]), t));
    // Spread over the scan first: the deepest triangle of each cell of a grid one seed reach
    // across, deepest first; then the rest by depth. Deepest first alone clusters the seeds on the
    // widest faces and, on an organic part, on its freeform, which no shape takes: of a water
    // pump's 600 seeds none reached its gasket face, a narrow flat face its holes and edges keep
    // near creases, 6,852 mm² flat to 0.05 (25 % of the pump in shapes; spread, 45 % with the
    // gasket among them, and Find All 8 s to 5.5 s; 2026-12-12).
    if reach > 0.0 {
        let mut cells: std::collections::HashSet<(i64, i64, i64)> = std::collections::HashSet::new();
        let (mut first, mut rest): (Vec<u32>, Vec<u32>) = (Vec::new(), Vec::new());
        for &t in &order {
            let key = reading.scan.corners(t as usize).map(|[a, b, c]| {
                let m = (a + b + c) / 3.0;
                ((m.x / reach).floor() as i64, (m.y / reach).floor() as i64, (m.z / reach).floor() as i64)
            });
            if key.is_some_and(|k| cells.insert(k)) {
                first.push(t);
            } else {
                rest.push(t);
            }
        }
        first.extend(rest);
        order = first;
    }
    drop(seeding);
    let mut tried = vec![false; n];
    // Seeds are tried a batch at a time, each on a thread with visits of its own, then taken in
    // order as one after another would take them: a seed an earlier one in the batch took is
    // passed over, and one whose patch or growing reached a triangle an earlier one took is tried
    // again, so the shapes are the same whatever the threads (one after another, the seeds were
    // 31 of a 2.5 M triangle wheel's 41 s, 2026-11-30).
    let slots: Vec<std::sync::Mutex<Slot>> = (0..seed_batch(n)).map(|_| std::sync::Mutex::new(Slot::new(n))).collect();
    let mut shapes: Vec<(Shape, Vec<usize>)> = Vec::new();
    let mut seeds = 0usize;
    let mut stopped = false;
    let mut next = 0usize;
    'seeds: loop {
        // The next seeds one after another would try, as things stand.
        let mut batch: Vec<usize> = Vec::new();
        while batch.len() < slots.len() && batch.len() < options.maximum_seeds.saturating_sub(seeds) {
            let Some(&seed) = order.get(next) else { break };
            next += 1;
            let seed = seed as usize;
            if !tried[seed] && reading.is_open(seed) {
                batch.push(seed);
            }
        }
        if batch.is_empty() {
            break;
        }
        let shared: &Reading = reading;
        let tries: Vec<Option<Tried>> = crate::par::map(batch.len(), |i| {
            let mut slot = slots.get(i)?.lock().ok()?;
            Some(try_seed(shared, &mut slot, batch[i], reach, options, tolerance, size))
        });
        // The triangles the seeds before it in this batch took.
        let mut taken_now: Vec<usize> = Vec::new();
        for (i, (seed, early)) in batch.iter().copied().zip(tries).enumerate() {
            if seeds >= options.maximum_seeds || give_up.is_some_and(|k| seeds >= k && found_area < FOUND_NOTHING * total) {
                break 'seeds;
            }
            if tried[seed] || !reading.is_open(seed) {
                continue;
            }
            if cancelled() {
                stopped = true;
                break 'seeds;
            }
            // How much of the scan the shapes found so far take, in tenths of a percent: not how
            // far the search is (an organic part never reaches 100), so the step says so.
            crate::progress::stage("finding shapes, the scan in shapes so far", (1000.0 * found_area / total.max(f64::MIN_POSITIVE)) as usize, 1000);
            seeds += 1;
            let still = |r: &Tried| {
                slots.get(i).and_then(|slot| slot.lock().ok()).is_some_and(|slot| !taken_now.iter().any(|&t| slot.reached(t, &r.windows)))
            };
            let result = match early {
                Some(r) if still(&r) => r,
                // Its patch or growing reached a triangle taken since: tried again as things stand
                // (on the first slot, whose own seed, the batch's first, is done with).
                _ => {
                    let Some(mut slot) = slots.first().and_then(|slot| slot.lock().ok()) else { break 'seeds };
                    try_seed(reading, &mut slot, seed, reach, options, tolerance, size)
                }
            };
            for &t in &result.set_aside {
                tried[t] = true;
            }
            tried[seed] = true;
            let Some((shape, region, area)) = result.found else { continue };
            if region.len() < options.minimum_triangles || area < least_area {
                continue;
            }
            let id = shapes.len() as u32;
            for &t in &region {
                reading.label[t] = id;
            }
            taken_now.extend_from_slice(&region);
            found_area += area;
            shapes.push((shape, region));
        }
    }

    let shapes = retaken(reading, shapes, tolerance, options.minimum_triangles, least_area);
    let _span = solidcraft_profile::span("scan", "read: shapes joined");
    (joined(reading, shapes, tolerance), stopped)
}

/// The segments of `reading`: its shapes (their triangles labelled), and what they leave as
/// freeform regions; measured, each plane facing out of the material, and in order.
fn finished(
    reading: &mut Reading,
    shapes: Vec<(Shape, Vec<usize>)>,
    noise: f64,
    tolerance: f64,
    least_triangles: usize,
    least_area: f64,
    stopped: bool,
) -> Outcome {
    let _span = solidcraft_profile::span("scan", "read: finished");
    let total: f64 = reading.areas.iter().sum();
    let mut segments: Vec<Segment> = shapes
        .into_iter()
        .map(|(shape, triangles)| {
            let (area, rms) = (reading.area_of(&triangles), reading.rms(&triangles, &shape));
            Segment { triangles, shape: Some(shape), area, rms }
        })
        .collect();
    leftovers(reading, &mut segments, least_triangles, least_area);
    // Each plane faces out of the material, as the scan is wound.
    let scan = reading.scan;
    let outward = crate::reconstruct::outward(&scan);
    for segment in &mut segments {
        if let Some(Shape::Plane { point, normal }) = segment.shape {
            let facing: f64 = segment.triangles.iter().filter_map(|&t| reading.normal(t).map(|n| n.dot(normal) * reading.areas[t])).sum();
            if facing * outward < 0.0 {
                segment.shape = Some(Shape::Plane { point, normal: -normal });
            }
        }
    }
    let in_shapes = segments.iter().filter(|s| s.shape.is_some()).map(|s| s.area).sum::<f64>() / total.max(1e-300);
    segments.sort_by(|a, b| b.shape.is_some().cmp(&a.shape.is_some()).then(b.area.total_cmp(&a.area)));
    Outcome { segments, noise, tolerance, in_shapes, cancelled: stopped }
}

/// Each shape, largest first, takes back the triangles beside it that it fits more closely than
/// the shape that took them (every corner nearer it, and on it by the rules a region grows by): a
/// shape grown from a seed on the edge between two faces, which straddles them, gives each back
/// to its own. Shapes changed are fitted again; one left too small gives its triangles up.
fn retaken(
    reading: &mut Reading,
    mut shapes: Vec<(Shape, Vec<usize>)>,
    tolerance: f64,
    least_triangles: usize,
    least_area: f64,
) -> Vec<(Shape, Vec<usize>)> {
    let cos = LEAN.det_cos();
    let worst = |reading: &Reading, t: usize, shape: &Shape| {
        reading.scan.corners(t).map_or(f64::INFINITY, |c| c.iter().map(|p| shape.distance(*p).abs()).fold(0.0, f64::max))
    };
    for _ in 0..3 {
        let mut order: Vec<usize> = (0..shapes.len()).collect();
        let areas: Vec<f64> = shapes.iter().map(|(_, r)| reading.area_of(r)).collect();
        order.sort_by(|&a, &b| areas[b].total_cmp(&areas[a]).then(a.cmp(&b)));
        let mut changed = vec![false; shapes.len()];
        for &id in &order {
            let shape = shapes[id].0;
            let bend = reading.bend_slack(&shapes[id].1, &shape);
            let mut front: Vec<usize> = shapes[id].1.clone();
            let mut taken = Vec::new();
            while let Some(t) = front.pop() {
                let (from, a) = (reading.middles[t], reading.normal(t));
                for k in 0..3 {
                    let n = reading.across[t][k];
                    if n == NONE {
                        continue;
                    }
                    let n = n as usize;
                    let owner = reading.label[n];
                    if owner == OPEN || owner as usize == id {
                        continue;
                    }
                    let here = worst(reading, n, &shape);
                    if !(here <= tolerance && here < worst(reading, n, &shapes[owner as usize].0)) {
                        continue;
                    }
                    let (to, b) = (reading.middles[n], reading.normal(n));
                    if let (Some(b), Some(m)) = (b, shape.normal_at(to))
                        && b.dot(m).abs() < cos
                    {
                        continue;
                    }
                    if let (Some(a), Some(b), Some(u), Some(v)) = (a, b, shape.normal_at(from), shape.normal_at(to)) {
                        let turn = |x: Vec3, y: Vec3| x.dot(y).abs().min(1.0).det_acos();
                        if (turn(a, b) - turn(u, v)).abs() > bend {
                            continue;
                        }
                    }
                    changed[owner as usize] = true;
                    changed[id] = true;
                    reading.label[n] = id as u32;
                    taken.push(n);
                    front.push(n);
                }
            }
            shapes[id].1.extend(taken);
        }
        if !changed.iter().any(|c| *c) {
            break;
        }
        // Each shape's own triangles again, and those changed fitted again.
        for (_, region) in shapes.iter_mut() {
            region.clear();
        }
        for (t, &owner) in reading.label.iter().enumerate().take(reading.count()) {
            if owner != OPEN {
                shapes[owner as usize].1.push(t);
            }
        }
        for (id, (shape, region)) in shapes.iter_mut().enumerate() {
            if changed[id]
                && !region.is_empty()
                && let Some(next) = fit::refined(&reading.scan, region, shape, GROWING_POINTS)
            {
                *shape = next;
            }
        }
    }
    // Those left too small give their triangles up.
    for (shape, region) in shapes.iter_mut() {
        if region.len() < least_triangles
            || reading.area_of(region) < least_area
            || degenerate(shape, reading.middles[region.first().copied().unwrap_or(0)], reading.across_of(region), f64::INFINITY)
        {
            for &t in region.iter() {
                reading.label[t] = OPEN;
            }
            region.clear();
        }
    }
    let kept: Vec<(Shape, Vec<usize>)> = shapes.into_iter().filter(|(_, r)| !r.is_empty()).collect();
    for (id, (_, region)) in kept.iter().enumerate() {
        for &t in region {
            reading.label[t] = id as u32;
        }
    }
    kept
}

/// Whether two shapes of one kind are one: the same plane, round or ball, within `tolerance`.
fn same_shape(a: &Shape, b: &Shape, tolerance: f64) -> bool {
    let parallel = |x: Vec3, y: Vec3| x.dot(y).abs() >= 2f64.to_radians().det_cos();
    let off_line = |p: Vec3, (q, d): (Vec3, Vec3)| {
        let v = p - q;
        (v - d * v.dot(d)).len()
    };
    match (*a, *b) {
        (Shape::Plane { point: p, normal: n }, Shape::Plane { point: q, normal: m }) => parallel(n, m) && (q - p).dot(n).abs() <= tolerance,
        (Shape::Cylinder { point: p, axis: d, radius: r }, Shape::Cylinder { point: q, axis: e, radius: s }) => {
            parallel(d, e) && off_line(q, (p, d)) <= 2.0 * tolerance && (r - s).abs() <= 2.0 * tolerance
        }
        (Shape::Sphere { center: c, radius: r }, Shape::Sphere { center: e, radius: s }) => {
            c.dist(e) <= 2.0 * tolerance && (r - s).abs() <= 2.0 * tolerance
        }
        (Shape::Cone { apex: p, axis: d, half_angle: x }, Shape::Cone { apex: q, axis: e, half_angle: y }) => {
            d.dot(e) >= 2f64.to_radians().det_cos() && p.dist(q) <= 4.0 * tolerance && (x - y).abs() <= 1f64.to_radians()
        }
        (Shape::Torus { center: c, axis: d, major: r, minor: s }, Shape::Torus { center: e, axis: f, major: t, minor: u }) => {
            parallel(d, f) && c.dist(e) <= 2.0 * tolerance && (r - t).abs() <= 2.0 * tolerance && (s - u).abs() <= 2.0 * tolerance
        }
        _ => false,
    }
}

/// Shapes that meet across edges and are one, joined (fitted again over both, kept where every
/// corner still lies within `tolerance`).
fn joined(reading: &mut Reading, mut shapes: Vec<(Shape, Vec<usize>)>, tolerance: f64) -> Vec<(Shape, Vec<usize>)> {
    loop {
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        for (id, (_, region)) in shapes.iter().enumerate() {
            for &t in region {
                for n in reading.beside(t) {
                    let other = reading.label[n];
                    if other != OPEN && (other as usize) > id && !pairs.contains(&(id, other as usize)) {
                        pairs.push((id, other as usize));
                    }
                }
            }
        }
        let mut merged = false;
        for (a, b) in pairs {
            if shapes[a].1.is_empty() || shapes[b].1.is_empty() || !same_shape(&shapes[a].0, &shapes[b].0, tolerance) {
                continue;
            }
            let both: Vec<usize> = shapes[a].1.iter().chain(&shapes[b].1).copied().collect();
            let Some(shape) = fit::shape_of(&reading.scan, &both, shapes[a].0.kind()) else { continue };
            let holds = both.iter().all(|&t| reading.scan.corners(t).is_some_and(|c| c.iter().all(|p| shape.distance(*p).abs() <= tolerance)));
            if !holds {
                continue;
            }
            for &t in &shapes[b].1 {
                reading.label[t] = a as u32;
            }
            shapes[a] = (shape, both);
            shapes[b].1.clear();
            merged = true;
        }
        if !merged {
            break;
        }
    }
    // Numbered again without the emptied ones.
    let kept: Vec<(Shape, Vec<usize>)> = shapes.into_iter().filter(|(_, r)| !r.is_empty()).collect();
    for (id, (_, region)) in kept.iter().enumerate() {
        for &t in region {
            reading.label[t] = id as u32;
        }
    }
    kept
}

/// What no shape took: connected freeform regions, and each sliver of them (fewer than
/// `least_triangles` or less than `least_area`) given to the segment it shares most edges with.
fn leftovers(reading: &mut Reading, segments: &mut Vec<Segment>, least_triangles: usize, least_area: f64) {
    let n = reading.count();
    let mut pieces: Vec<Vec<usize>> = Vec::new();
    let visit = reading.visit();
    for start in 0..n {
        if !reading.is_open(start) || reading.seen(start, visit) {
            continue;
        }
        let mut piece = vec![start];
        let mut head = 0;
        while let Some(&t) = piece.get(head) {
            head += 1;
            for k in 0..3 {
                let a = reading.across[t][k];
                if a != NONE && reading.is_open(a as usize) && !reading.seen(a as usize, visit) {
                    piece.push(a as usize);
                }
            }
        }
        pieces.push(piece);
    }
    let mut slivers = Vec::new();
    for piece in pieces {
        let area = reading.area_of(&piece);
        if piece.len() < least_triangles || area < least_area {
            slivers.push(piece);
            continue;
        }
        let id = segments.len() as u32;
        for &t in &piece {
            reading.label[t] = id;
        }
        segments.push(Segment { triangles: piece, shape: None, area, rms: 0.0 });
    }
    for sliver in slivers {
        let mut counts: std::collections::BTreeMap<u32, usize> = std::collections::BTreeMap::new();
        for &t in &sliver {
            for b in reading.beside(t) {
                let l = reading.label[b];
                if l != OPEN {
                    *counts.entry(l).or_default() += 1;
                }
            }
        }
        let area = reading.area_of(&sliver);
        match counts.into_iter().max_by_key(|&(l, c)| (c, std::cmp::Reverse(l))) {
            Some((l, _)) if (l as usize) < segments.len() => {
                for &t in &sliver {
                    reading.label[t] = l;
                }
                let segment = &mut segments[l as usize];
                segment.triangles.extend(&sliver);
                segment.area += area;
            }
            _ => {
                let id = segments.len() as u32;
                for &t in &sliver {
                    reading.label[t] = id;
                }
                segments.push(Segment { triangles: sliver, shape: None, area, rms: 0.0 });
            }
        }
    }
    for segment in segments.iter_mut() {
        if let Some(shape) = segment.shape {
            segment.rms = reading.rms(&segment.triangles, &shape);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_coarse_fused_scan_is_read_within_part_of_its_edge() {
        // A depth-camera scan of a part 80 across with 1.3 mm triangles; a fine one with 0.3 mm.
        assert!((coarse_tolerance(1.3, 80.0) - 0.52).abs() < 1e-12);
        assert_eq!(coarse_tolerance(0.3, 80.0), 0.0);
    }
    use crate::test_meshes::{fine_cuboid, revolved, steps, turned};

    /// A flat sheet with noise of a known size along its normal, read by Find All and by Survey:
    /// both within a tenth of it, on a small part and a large one, with noise small and large
    /// against the triangles. Before, Find All read a small part's noise a fifth low (a dozen
    /// points to a quadric of six numbers), and Survey read noise past a fifth of an edge as half
    /// what it was (0.15 for 0.3 on 0.5 mm triangles), so every tolerance set from it was tight.
    #[test]
    fn the_noise_reads_true_on_small_and_large_parts_and_at_any_noise() {
        let mut seed = 7u64;
        let mut uniform = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for (size, edge) in [(60.0, 0.5), (300.0, 0.5), (60.0, 0.25)] {
            for sigma in [0.02, 0.1, 0.3] {
                let n = (size / edge) as u32;
                let mut positions = Vec::new();
                for j in 0..=n {
                    for i in 0..=n {
                        let (u, v) = (uniform().max(1e-12), uniform());
                        let gaussian = (-2.0 * u.det_ln()).sqrt() * (std::f64::consts::TAU * v).det_cos();
                        positions.push(Vec3::new(f64::from(i) * edge, f64::from(j) * edge, sigma * gaussian));
                    }
                }
                let mut triangles = Vec::new();
                for j in 0..n {
                    for i in 0..n {
                        let k = j * (n + 1) + i;
                        triangles.push([k, k + 1, k + n + 2]);
                        triangles.push([k, k + n + 2, k + n + 1]);
                    }
                }
                let scan = Scan::new(&positions, &triangles);
                let found = noise(&mut Reading::new(scan), &Options::default(), scan.extent());
                let survey = crate::survey::noise(&scan).unwrap_or(f64::NAN);
                for (who, read) in [("Find All", found), ("Survey", survey)] {
                    assert!((0.9..=1.1).contains(&(read / sigma)), "{who} on {size} mm, {edge} mm triangles, noise {sigma}: read {read}");
                }
            }
        }
    }

    fn kinds(outcome: &Outcome) -> Vec<(Kind, f64)> {
        outcome.segments.iter().filter_map(|s| s.shape.map(|sh| (sh.kind(), s.area))).collect()
    }

    /// A box 60 × 40 × 20, finely cut, turned and moved anywhere: six planes and nothing else.
    #[test]
    fn a_box_is_six_planes() {
        let (positions, triangles) = fine_cuboid(Vec3::ZERO, Vec3::new(60.0, 40.0, 20.0), 24);
        let axis = Vec3::new(0.2, -0.7, 0.4).normalized().unwrap();
        let moved = turned(&positions, axis, 0.8, Vec3::new(5.0, 9.0, -30.0));
        let scan = Scan::new(&moved, &triangles);
        let outcome = find_all(&scan, &Options::default(), &|| false);
        let found = kinds(&outcome);
        assert_eq!(found.len(), 6, "{found:?}");
        assert!(found.iter().all(|f| f.0 == Kind::Plane), "{found:?}");
        assert!((found[0].1 - 2400.0).abs() < 1.0, "{found:?}");
        assert!(outcome.in_shapes > 0.999, "{}", outcome.in_shapes);
        assert_eq!(outcome.segments.iter().map(|s| s.triangles.len()).sum::<usize>(), triangles.len());
    }

    /// The turned part: a shaft, a chamfer, two ends and a round between them. Each face is its own
    /// kind, the round included, though it runs into the shaft and an end in tangency.
    #[test]
    fn a_turned_part_is_its_faces() {
        let mut profile = vec![[-4.0, 0.0]];
        profile.extend(steps([-4.0, 0.5], [-4.0, 15.5], 30));
        profile.extend((0..=24).map(|i| f64::from(i) / 24.0 * std::f64::consts::FRAC_PI_2).map(|a| [-4.0 * a.det_cos(), 16.0 + 4.0 * a.det_sin()]));
        profile.extend(steps([0.0, 20.0], [20.0, 20.0], 40).into_iter().skip(1));
        profile.extend(steps([20.0, 20.0], [25.0, 15.0], 14).into_iter().skip(1));
        profile.extend(steps([25.0, 15.0], [25.0, 0.5], 29).into_iter().skip(1));
        profile.push([25.0, 0.0]);
        let (positions, triangles) = revolved(&profile, 180, false);
        let scan = Scan::new(&positions, &triangles);
        let outcome = find_all(&scan, &Options::default(), &|| false);
        let found = kinds(&outcome);
        let count = |k: Kind| found.iter().filter(|f| f.0 == k).count();
        assert_eq!((count(Kind::Plane), count(Kind::Cylinder), count(Kind::Cone), count(Kind::Torus)), (2, 1, 1, 1), "{found:?}");
        for segment in outcome.segments.iter().filter(|s| s.shape.is_some()) {
            match segment.shape {
                Some(Shape::Cylinder { radius, .. }) => assert!((radius - 20.0).abs() < 0.01, "{radius}"),
                Some(Shape::Cone { half_angle, .. }) => assert!((half_angle.to_degrees() - 45.0).abs() < 0.1, "{half_angle}"),
                Some(Shape::Torus { major, minor, .. }) => assert!((major - 16.0).abs() < 0.05 && (minor - 4.0).abs() < 0.05, "{major} {minor}"),
                _ => {}
            }
        }
    }

    /// A cylinder as a CAD program writes it, long slivers down the side and fans of slivers on
    /// the ends: too few triangles in any patch to seed or grow on, so the side came back as
    /// freeform. Read cut finer, it is a cylinder and two planes, each to its own triangles.
    #[test]
    fn a_cad_models_slivers_are_its_faces() {
        let (positions, triangles) = crate::test_meshes::cad_cylinder(10.0, 30.0, 48);
        let scan = Scan::new(&positions, &triangles);
        let outcome = find_all(&scan, &Options::default(), &|| false);
        let found = kinds(&outcome);
        let count = |k: Kind| found.iter().filter(|f| f.0 == k).count();
        assert_eq!((count(Kind::Plane), count(Kind::Cylinder)), (2, 1), "{found:?}");
        assert!(outcome.in_shapes > 0.99, "{}", outcome.in_shapes);
        for segment in outcome.segments.iter().filter(|s| s.shape.is_some()) {
            if let Some(Shape::Cylinder { radius, .. }) = segment.shape {
                assert!((radius - 10.0).abs() < 0.01, "{radius}");
            }
            let all = |side: bool| segment.triangles.iter().all(|&t| (t % 4 < 2) == side);
            assert!(all(true) || all(false), "a face takes only its own triangles");
        }
        assert_eq!(outcome.segments.iter().map(|s| s.triangles.len()).sum::<usize>(), triangles.len(), "every triangle once");
    }

    /// A draw about as spread as a normal one of deviation 1: three uniform draws summed.
    fn draw(i: usize) -> f64 {
        let uniform = |k: usize| {
            let s = ((k as f64) * 12.9898 + 78.233).det_sin() * 43_758.545;
            s - s.floor() - 0.5
        };
        2.0 * (uniform(3 * i) + uniform(3 * i + 1) + uniform(3 * i + 2))
    }

    /// A tube R 20 with a flat flange round its top and a chamfer round the flange, scanned finely
    /// (edges about 0.7 to 1.4) with noise of a fifth of an edge, as a hand scanner's mesh comes
    /// before it is thinned: each triangle faces up to 20° or more off its surface, which shattered
    /// every face. Its faces are found, as on the clean part, and their sizes read from the scan.
    #[test]
    fn a_finely_scanned_noisy_part_is_its_faces() {
        let mut profile: Vec<[f64; 2]> = (0..=30).map(|j| [0.7 * f64::from(j), 20.0]).collect();
        profile.extend((1..=20).map(|j| [21.0, 20.0 + 0.7 * f64::from(j)]));
        profile.extend((1..=10).map(|j| [21.0 - 0.7 * f64::from(j), 34.0 + 0.7 * f64::from(j)]));
        let (clean, triangles) = revolved(&profile, 180, false);
        let edge = crate::remesh::typical_edge(&Scan::new(&clean, &triangles));
        let sigma = 0.2 * edge;
        let positions: Vec<Vec3> =
            clean.iter().enumerate().map(|(i, p)| *p + Vec3::new(draw(3 * i), draw(3 * i + 1), draw(3 * i + 2)) * sigma).collect();
        for (positions, noise) in [(&clean, 0.0), (&positions, sigma)] {
            let scan = Scan::new(positions, &triangles);
            let outcome = find_all(&scan, &Options::default(), &|| false);
            let found = kinds(&outcome);
            let count = |k: Kind| found.iter().filter(|f| f.0 == k).count();
            assert_eq!((count(Kind::Plane), count(Kind::Cylinder), count(Kind::Cone)), (1, 1, 1), "noise {noise}: {found:?}");
            assert!(outcome.in_shapes > 0.9, "noise {noise}: {}", outcome.in_shapes);
            for segment in &outcome.segments {
                match segment.shape {
                    Some(Shape::Cylinder { radius, .. }) => assert!((radius - 20.0).abs() < 0.05, "noise {noise}: {radius}"),
                    Some(Shape::Cone { half_angle, .. }) => assert!((half_angle.to_degrees() - 45.0).abs() < 0.5, "noise {noise}: {half_angle}"),
                    _ => {}
                }
            }
        }
    }
}
