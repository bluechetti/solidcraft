//! Fewer triangles for a scan (SurfaceCraft's reducer): edges collapsed cheapest first, where a
//! collapse costs the squared distance of the new point from the planes of the faces that met at
//! the two it replaces (Garland and Heckbert's quadric errors), weighted by those faces' area.
//!
//! A collapse is refused where it would fold the surface (the link condition), turn a face over or
//! make it a sliver, pinch the rim, or touch an edge of three or more faces. With the rim kept, a
//! point on it never moves and a collapse across it is made dear. The candidates sit in a heap of
//! four children a node; a collapse leaves its point's old entries behind, which are dropped as
//! they come up and purged in bulk once there are many.

use cad_geom::det::DetMath as _;
use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;

use solidcraft_geom::compare::TriangleTree;

use crate::{Scan, welded};

/// How far to reduce.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Stop at this many triangles or fewer (0: no such limit).
    pub target: usize,
    /// Stop before a collapse whose error (root mean square distance, mm) would pass this (0: none).
    pub max_error: f64,
    /// Keep the scan's open edges where they are.
    pub keep_rim: bool,
}

/// Which limit ended a reduction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    Target,
    Error,
    /// Nothing more could be collapsed.
    Done,
    /// The watch over the work asked it to stop ([`reduce_watched`]): the collapses made so far.
    Cancelled,
}

impl Stopped {
    pub fn name(self) -> &'static str {
        match self {
            Stopped::Target => "target",
            Stopped::Error => "error",
            Stopped::Done => "no_more_collapses",
            Stopped::Cancelled => "cancelled",
        }
    }
}

/// A reduced scan and how it came about.
#[derive(Clone, Debug, PartialEq)]
pub struct Reduced {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    pub collapses: usize,
    pub stopped: Stopped,
    /// The largest error (root mean square, mm) of any collapse made.
    pub largest_error: f64,
}

/// Reduces the scan. `None` when it has no triangles or neither limit is set.
pub fn reduce(scan: &Scan, settings: Settings) -> Option<Reduced> {
    reduce_within(scan, settings, None)
}

/// [`reduce`] that stops at Cancel: every [`WATCH_EVERY`] steps it says how far it is
/// ([`crate::progress::stage`]) and asks the watch over this thread
/// ([`solidcraft_kernel::watch::cancelled`]) whether to stop, and once told to it stops there,
/// [`Stopped::Cancelled`], with what it collapsed so far. Not stopped, it is [`reduce`], collapse
/// for collapse.
pub fn reduce_watched(scan: &Scan, settings: Settings) -> Option<Reduced> {
    if scan.triangle_count() == 0 || (settings.target == 0 && !(settings.max_error > 0.0)) {
        return None;
    }
    let mut r = Reducer::new(scan, settings, None, None);
    if r.tris.is_empty() {
        return None;
    }
    r.watched = true;
    Some(r.run())
}

/// [`reduce`] within an area: the triangles `area` marks (one flag a triangle of the scan; all of
/// them with `None`). A vertex of a triangle outside it stays where it is, so the rest of the scan
/// and the area's edge with it are as they were. `target` counts the whole scan's triangles.
pub fn reduce_within(scan: &Scan, settings: Settings, area: Option<&[bool]>) -> Option<Reduced> {
    if scan.triangle_count() == 0 || (settings.target == 0 && !(settings.max_error > 0.0)) {
        return None;
    }
    let mut r = Reducer::new(scan, settings, area, None);
    if r.tris.is_empty() {
        return None;
    }
    Some(r.run())
}

/// [`reduce`] held to the scan itself (after d0pawlus/SurfaceCraft's measured guard, adapted): a
/// collapse is made only when its new point, and the middle and edge midpoints at that point of every
/// face it leaves, lie within the smaller `budget` of its two points of `original` (the scan's own
/// surface, as a tree), no face shrinks below a thousandth of its area, and the two points merged
/// stay within the budget of the faces left (the last two after d0's `collapse_within`); the merged
/// point keeps that smaller budget. `budget` is per point of the scan
/// (`scan.positions`); points merged as one take the least of theirs, a missing or non-positive one
/// holds its point. `None` as for [`reduce`].
pub fn reduce_held(scan: &Scan, settings: Settings, budget: &[f64], original: &TriangleTree) -> Option<Reduced> {
    if scan.triangle_count() == 0 || (settings.target == 0 && !(settings.max_error > 0.0)) {
        return None;
    }
    reduce_held_kept(scan, settings, budget, original).map(|(reduced, _)| reduced)
}

/// A scan reduced to a tolerance, and how far it was measured to lie from the scan as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct Toleranced {
    pub reduced: Reduced,
    /// The farthest any point of the scan as it was lies from the reduced surface, in mm.
    pub farthest: f64,
    /// The share of those points within the tolerance, 0 to 1 (1 unless `farthest` is over it).
    pub share_within: f64,
}

/// The guard's first budget as a share of the tolerance, and how many reductions may be tried.
const TOLERANCE_START: f64 = 0.8;
const TOLERANCE_TRIES: usize = 4;

/// Reduce Mesh's tolerance: the scan reduced with the surface staying within `within` (mm) of the
/// scan as it was, both ways, and a vertex of a triangle outside `area` left where it is (as
/// [`reduce_within`] takes an area). The guard of [`reduce_held`] holds the reduced surface to the
/// scan at the points it tries; the scan's own points can still stand a little farther off a face
/// between them (0.058 for 0.05 on a sphere), so the guard starts at [`TOLERANCE_START`] of the
/// tolerance, every point of the scan is then measured against the result, and a result over the
/// tolerance is made again under a budget that much tighter. `farthest` is what was measured, so
/// it is said as it is even if the last try is still over. `settings.target` 0: as far as the
/// tolerance lets it go.
pub fn reduce_within_tolerance(scan: &Scan, settings: Settings, within: f64, area: Option<&[bool]>) -> Option<Toleranced> {
    if scan.triangle_count() == 0 || !(within.is_finite() && within > 0.0) {
        return None;
    }
    let tree = TriangleTree::of(scan.positions, scan.triangles);
    let settings = Settings { target: settings.target.max(1), ..settings };
    let points: Vec<Vec3> = scan.points().collect();
    let mut hold = TOLERANCE_START * within;
    let mut last = None;
    for _ in 0..TOLERANCE_TRIES {
        let budget = vec![hold; scan.positions.len()];
        let mut r = Reducer::new(scan, settings, area, Some((&budget, &tree)));
        if r.tris.is_empty() {
            return None;
        }
        let reduced = r.run();
        let mesh = solidcraft_geom::Mesh { positions: reduced.positions.clone(), triangles: reduced.triangles.clone(), ..Default::default() };
        let measured = crate::deviation::measure(&points, &mesh, within, f64::INFINITY);
        let farthest = measured.max_above.abs().max(measured.max_below.abs());
        let done = farthest <= within || reduced.collapses == 0;
        last = Some(Toleranced { reduced, farthest, share_within: measured.within });
        if done {
            break;
        }
        hold *= (0.9 * within / farthest).clamp(0.25, 0.9);
    }
    last
}

/// [`reduce_held`], and the reduction kept so that it can be taken further under looser budgets
/// ([`Kept::loosened`]) without reducing the scan again. Both stop at Cancel, as
/// [`reduce_watched`] does (Auto Surface's reductions, minutes on a large scan).
pub fn reduce_held_kept<'a>(scan: &Scan, settings: Settings, budget: &[f64], original: &'a TriangleTree) -> Option<(Reduced, Kept<'a>)> {
    if scan.triangle_count() == 0 || (settings.target == 0 && !(settings.max_error > 0.0)) {
        return None;
    }
    let mut r = Reducer::new(scan, settings, None, Some((budget, original)));
    if r.tris.is_empty() {
        return None;
    }
    r.watched = true;
    let reduced = r.run();
    let kept = Kept { collapses: reduced.collapses, largest_error: reduced.largest_error, reducer: r.compact() };
    Some((reduced, kept))
}

/// A held reduction as it stopped: its mesh, and for each point left the planes of the scan's faces
/// merged into it and the budget it is held to. Small beside the scan (it has the reduced mesh's
/// points, not the scan's), so it is cheap to keep and to copy.
#[derive(Clone)]
pub struct Kept<'a> {
    reducer: Reducer<'a>,
    collapses: usize,
    largest_error: f64,
}

impl<'a> Kept<'a> {
    /// The collapses refused so far, by rule (those of the reductions this one went on from too).
    pub fn refused(&self) -> Refused {
        self.reducer.refused
    }

    /// The reduction taken further with every budget `factor` times as large (1 or more; less is
    /// taken as 1), and that reduction kept in turn. Every collapse already made was within the
    /// smaller budgets, so it is within the larger ones too, and every further one is held to the
    /// scan itself as [`reduce_held`] holds it: the mesh lies within the larger budgets of the scan,
    /// as one reduced from the scan under them does. It is not that same mesh (the collapses come
    /// in another order), but it costs the further collapses only, not the scan's reduction again.
    pub fn loosened(&self, factor: f64) -> (Reduced, Kept<'a>) {
        let mut r = self.reducer.clone();
        let factor = if factor.is_finite() { factor.max(1.0) } else { 1.0 };
        if let Some(h) = r.held.as_mut() {
            for b in &mut h.budget {
                *b *= factor;
            }
        }
        r.seed();
        let mut reduced = r.drain();
        reduced.collapses += self.collapses;
        reduced.largest_error = reduced.largest_error.max(self.largest_error);
        let kept = Kept { collapses: reduced.collapses, largest_error: reduced.largest_error, reducer: r.compact() };
        (reduced, kept)
    }
}

/// Whether `tree`'s surface comes within `radius` of `p`: what its `nearest(p)` says with the
/// distance held to `radius`, stopping at the first triangle near enough.
fn reaches(tree: &TriangleTree, p: Vec3, radius: f64) -> bool {
    tree.any_near(p, radius, |[a, b, c]| (solidcraft_geom::compare::closest_on_triangle(p, a, b, c) - p).len2().sqrt() <= radius)
}

/// A held reduction refuses a collapse that shrinks a face below this share of its area.
const HELD_SLIVER: f64 = 1e-3;
/// …and one that leaves a needle (shape below this, about a 12° smallest angle, longer than
/// [`HELD_LONG`] budgets) among faces that bend more than about 10° ([`HELD_CURVED`]) from it.
const HELD_NEEDLE: f64 = 0.35;
/// The smallest corner (5°, in radians) a held collapse may make anywhere, flat or curved.
const HELD_FLOOR: f64 = 0.0873;
const HELD_LONG: f64 = 16.0;
const HELD_CURVED: f64 = 0.985;

/// How many collapses tried were refused, by the rule that refused each (a collapse is counted
/// once, at the first rule to refuse it): what holds a reduction that stops short of its target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Refused {
    /// The edge has no face, or more than two.
    pub faces: usize,
    /// Two rim points joined across the surface: collapsing would pinch it.
    pub pinch: usize,
    /// A point on an edge of three or more faces.
    pub locked: usize,
    /// The two points share a neighbour besides those opposite the edge.
    pub link: usize,
    /// A face would turn over or vanish.
    pub turned: usize,
    /// The new point, a face's middle or a side's midpoint is farther from the scan than the budget.
    pub far: usize,
    /// A face would shrink to a thousandth of its area.
    pub sliver: usize,
    /// A fair face would get a corner under 5°.
    pub corner: usize,
    /// A long needle where the surface curves.
    pub needle: usize,
    /// A point merged would be left uncovered by the faces kept.
    pub uncovered: usize,
}

/// A reduction held to the scan: the scan's surface and each point's budget (see [`reduce_held`]).
#[derive(Clone)]
struct Held<'a> {
    tree: &'a TriangleTree,
    budget: Vec<f64>,
}

/// The sum of squared distances from some planes, as a quadratic form in (x, y, z, 1): a symmetric
/// 4 × 4 matrix, ten numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Quadric([f64; 10]);

impl Quadric {
    /// The plane through points p with n·p + o = 0 (n unit), scaled by `w`.
    fn plane(n: Vec3, o: f64, w: f64) -> Self {
        Quadric([
            w * n.x * n.x,
            w * n.x * n.y,
            w * n.x * n.z,
            w * n.x * o,
            w * n.y * n.y,
            w * n.y * n.z,
            w * n.y * o,
            w * n.z * n.z,
            w * n.z * o,
            w * o * o,
        ])
    }

    fn plus(self, other: Quadric) -> Quadric {
        Quadric(std::array::from_fn(|k| self.0[k] + other.0[k]))
    }

    fn value(&self, v: Vec3) -> f64 {
        let [a, b, c, d, e, f, g, h, i, j] = self.0;
        let (x, y, z) = (v.x, v.y, v.z);
        (a * x * x + 2.0 * b * x * y + 2.0 * c * x * z + 2.0 * d * x + e * y * y + 2.0 * f * y * z + 2.0 * g * y + h * z * z + 2.0 * i * z + j)
            .max(0.0)
    }

    /// Where the sum is least, when all three directions are well enough determined.
    fn least(&self) -> Option<Vec3> {
        let [a, b, c, d, e, f, g, h, i, _] = self.0;
        let m = [[a, b, c], [b, e, f], [c, f, h]];
        let trace = a + e + h;
        let det = a * (e * h - f * f) - b * (b * h - f * c) + c * (b * f - e * c);
        if !(trace > 0.0 && det.abs() > 1e-9 * (trace / 3.0).det_powi(3)) {
            return None;
        }
        let [x, y, z] = crate::symmetry::solve3(&m, [-d, -g, -i])?;
        let p = Vec3::new(x, y, z);
        p.is_finite().then_some(p)
    }
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    /// What the collapse is ranked by: the surface's part and, at an open rim, the rim's penalty.
    cost: f64,
    /// The surface's part alone, a distance squared: what is reported and held to `max_error`.
    error: f64,
    a: u32,
    b: u32,
    version_a: u32,
    version_b: u32,
}

/// Children of a node of the heap.
const ARITY: usize = 4;
/// The heap is purged of stale entries once this share of its size has come up stale.
const PURGE_SHARE: usize = 16;
/// A watched reduction ([`reduce_watched`]) says how far it is and asks whether to stop once in
/// this many steps of its drain (a step is one collapse, or a held reduction's batch of
/// [`PLAN_BATCH`]): microseconds apart, a few milliseconds at most between asks.
const WATCH_EVERY: u32 = 256;
/// Edges a held reduction plans side by side ([`Reducer::drain`]). On the water pump 64 used 92 %
/// of the plans made (4.24 of 4.61 million) and took its held collapses 41 s to 25 s; 256 and
/// 1,024 planned far more than they used and were no faster (2026-12-13).
const PLAN_BATCH: usize = 64;

#[derive(Clone)]
struct Reducer<'a> {
    settings: Settings,
    held: Option<Held<'a>>,
    pos: Vec<Vec3>,
    quadric: Vec<Quadric>,
    /// Each point's quadric of its faces alone, without the penalty that keeps an open rim: how
    /// far a collapse moves the surface, whatever it does to the rim's outline.
    surface: Vec<Quadric>,
    weight: Vec<f64>,
    tris: Vec<[u32; 3]>,
    alive: Vec<bool>,
    incident: Vec<Vec<u32>>,
    version: Vec<u32>,
    rim: Vec<bool>,
    locked: Vec<bool>,
    mark: Vec<u32>,
    stamp: u32,
    heap: Vec<Entry>,
    /// The cheapest entry pushed since [`Self::drain`] last cleared it.
    low_push: Option<(f64, u32, u32)>,
    alive_count: usize,
    refused: Refused,
    /// Whether it says how far it is and stops at Cancel ([`reduce_watched`]).
    watched: bool,
}

/// What collapsing an edge would do ([`Reducer::plan`]).
#[derive(Clone, Copy, Debug)]
enum Plan {
    Refused(Rule),
    Collapse { p: Vec3, keep: u32, bound: Option<f64> },
}

/// The rule that refuses a collapse, as [`Refused`] counts them.
#[derive(Clone, Copy, Debug)]
enum Rule {
    Faces,
    Pinch,
    Locked,
    Link,
    Turned,
    Far,
    Sliver,
    Corner,
    Needle,
    Uncovered,
}

fn key(x: u32, y: u32) -> u64 {
    (u64::from(x.min(y)) << 32) | u64::from(x.max(y))
}

fn has(t: [u32; 3], v: u32) -> bool {
    t.contains(&v)
}

impl<'a> Reducer<'a> {
    fn new(scan: &Scan, settings: Settings, area: Option<&[bool]>, guard: Option<(&[f64], &'a TriangleTree)>) -> Self {
        let _span = solidcraft_profile::span("scan", "reduce: new");
        // Points at one place are one point, so a seam the file wrote is not an open edge.
        let weld = welded(scan.positions);
        let mut id = vec![u32::MAX; scan.positions.len()];
        let mut pos = Vec::new();
        for (v, &rep) in weld.iter().enumerate() {
            if rep as usize == v {
                id[v] = pos.len() as u32;
                pos.push(scan.positions[v]);
            }
        }
        let mut incident = vec![Vec::new(); pos.len()];
        let mut tris = Vec::with_capacity(scan.triangle_count());
        // A vertex of a triangle outside the area is held where it is.
        let mut held = vec![false; pos.len()];
        for (t, tri) in scan.triangles.iter().enumerate() {
            if scan.corners(t).is_none() {
                continue;
            }
            let [a, b, c] = tri.map(|i| id[weld[i as usize] as usize]);
            if area.is_some_and(|area| !area.get(t).copied().unwrap_or(false)) {
                for v in [a, b, c] {
                    if let Some(h) = held.get_mut(v as usize) {
                        *h = true;
                    }
                }
            }
            // A triangle that is a line or a point once points are merged is none.
            if a == b || b == c || c == a {
                continue;
            }
            let k = tris.len() as u32;
            tris.push([a, b, c]);
            for v in [a, b, c] {
                incident[v as usize].push(k);
            }
        }
        let (n, count) = (pos.len(), tris.len());
        // Each kept point's budget: the least of the scan points merged into it.
        let guard = guard.map(|(budget, tree)| {
            let mut b = vec![f64::INFINITY; n];
            for (v, &rep) in weld.iter().enumerate() {
                let k = id[rep as usize] as usize;
                let own = budget.get(v).copied().filter(|x| x.is_finite() && *x > 0.0).unwrap_or(0.0);
                if let Some(slot) = b.get_mut(k) {
                    *slot = slot.min(own);
                }
            }
            Held { tree, budget: b.into_iter().map(|x| if x.is_finite() { x } else { 0.0 }).collect() }
        });
        Reducer {
            settings,
            held: guard,
            pos,
            quadric: vec![Quadric::default(); n],
            surface: Vec::new(),
            weight: vec![0.0; n],
            alive: vec![true; count],
            tris,
            incident,
            version: vec![0; n],
            rim: vec![false; n],
            locked: held,
            mark: vec![0; n],
            stamp: 0,
            heap: Vec::new(),
            low_push: None,
            alive_count: count,
            refused: Refused::default(),
            watched: false,
        }
    }

    /// Each face's plane, weighted by its area, into its corners; and which edges have one face (the
    /// rim) or more than two (locked), by sorting every face's edges.
    fn prepare(&mut self) {
        let mut edges: Vec<(u64, u32)> = Vec::with_capacity(self.tris.len() * 3);
        for (t, &v) in self.tris.iter().enumerate() {
            let [p0, p1, p2] = v.map(|i| self.pos[i as usize]);
            let cross = (p1 - p0).cross(p2 - p0);
            let twice = cross.len();
            if twice > 0.0 && twice.is_finite() {
                let n = cross / twice;
                let plane = Quadric::plane(n, -n.dot(p0), twice / 2.0);
                for c in v {
                    self.quadric[c as usize] = self.quadric[c as usize].plus(plane);
                    self.weight[c as usize] += twice / 6.0;
                }
            }
            for (corner, (x, y)) in [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])].into_iter().enumerate() {
                edges.push((key(x, y), (3 * t + corner) as u32));
            }
        }
        edges.sort_unstable();
        let mut open = vec![false; self.tris.len() * 3];
        let mut start = 0;
        while start < edges.len() {
            let end = start + edges[start..].iter().take_while(|e| e.0 == edges[start].0).count();
            let (a, b) = ((edges[start].0 >> 32) as usize, (edges[start].0 & 0xFFFF_FFFF) as usize);
            match end - start {
                1 => {
                    open[edges[start].1 as usize] = true;
                    self.rim[a] = true;
                    self.rim[b] = true;
                }
                2 => {}
                // Three or more faces: not a surface there, and not to be touched.
                _ => {
                    self.locked[a] = true;
                    self.locked[b] = true;
                }
            }
            start = end;
        }
        self.surface.clone_from(&self.quadric);
        if !self.settings.keep_rim {
            return;
        }
        // A rim cut across is dear: a plane through each open edge, square to its face, weighted by
        // the edge's length.
        for (t, &v) in self.tris.iter().enumerate() {
            let [p0, p1, p2] = v.map(|i| self.pos[i as usize]);
            let Some(n) = (p1 - p0).cross(p2 - p0).normalized() else { continue };
            for (corner, (x, y)) in [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])].into_iter().enumerate() {
                if !open[3 * t + corner] {
                    continue;
                }
                let (a, b) = (self.pos[x as usize], self.pos[y as usize]);
                let length = a.dist(b);
                let Some(unit) = ((b - a) / length.max(1e-300)).cross(n).normalized().filter(|_| length > 0.0) else { continue };
                let penalty = Quadric::plane(unit, -unit.dot(a), 100.0 * length * length);
                for c in [x, y] {
                    self.quadric[c as usize] = self.quadric[c as usize].plus(penalty);
                }
            }
        }
    }

    fn less(l: &Entry, r: &Entry) -> bool {
        (l.cost, l.a, l.b) < (r.cost, r.a, r.b)
    }

    fn push(&mut self, entry: Entry) {
        let key = (entry.cost, entry.a, entry.b);
        if self.low_push.is_none_or(|low| key < low) {
            self.low_push = Some(key);
        }
        self.heap.push(entry);
        let mut child = self.heap.len() - 1;
        while child > 0 {
            let parent = (child - 1) / ARITY;
            if !Self::less(&self.heap[child], &self.heap[parent]) {
                break;
            }
            self.heap.swap(child, parent);
            child = parent;
        }
    }

    fn sift_down(&mut self, mut parent: usize) {
        let count = self.heap.len();
        loop {
            let first = ARITY * parent + 1;
            if first >= count {
                break;
            }
            let mut smallest = first;
            for child in first + 1..(first + ARITY).min(count) {
                if Self::less(&self.heap[child], &self.heap[smallest]) {
                    smallest = child;
                }
            }
            if !Self::less(&self.heap[smallest], &self.heap[parent]) {
                break;
            }
            self.heap.swap(parent, smallest);
            parent = smallest;
        }
    }

    fn pop(&mut self) -> Option<Entry> {
        let top = *self.heap.first()?;
        let last = self.heap.pop()?;
        if !self.heap.is_empty() {
            self.heap[0] = last;
            self.sift_down(0);
        }
        Some(top)
    }

    /// Whether an entry is still its edge's cost: once either end has changed it never will be.
    fn live(&self, e: &Entry) -> bool {
        self.version[e.a as usize] == e.version_a && self.version[e.b as usize] == e.version_b
    }

    /// The stale entries dropped at once and the heap made again (Floyd's).
    fn purge(&mut self) {
        let version = &self.version;
        self.heap.retain(|e| version[e.a as usize] == e.version_a && version[e.b as usize] == e.version_b);
        if self.heap.len() > 1 {
            for start in (0..=(self.heap.len() - 2) / ARITY).rev() {
                self.sift_down(start);
            }
        }
    }

    /// What collapsing edge (a, b) costs (to rank it by, and the surface's part of that alone),
    /// where the point goes and which end it keeps; `None` when it may not be collapsed.
    fn candidate(&self, a: u32, b: u32) -> Option<(f64, f64, Vec3, u32)> {
        let (ia, ib) = (a as usize, b as usize);
        if self.locked[ia] || self.locked[ib] {
            return None;
        }
        let q = self.quadric[ia].plus(self.quadric[ib]);
        let w = (self.weight[ia] + self.weight[ib]).max(1e-300);
        let (pa, pb) = (self.pos[ia], self.pos[ib]);
        let (position, keeps) = match (self.rim[ia], self.rim[ib]) {
            // Both on the rim: along it only (checked by the caller), at the better end.
            (true, true) if self.settings.keep_rim => {
                if q.value(pa) <= q.value(pb) {
                    (pa, a)
                } else {
                    (pb, b)
                }
            }
            (true, true) => ((pa + pb) / 2.0, a),
            (true, false) => (pa, a),
            (false, true) => (pb, b),
            (false, false) => match q.least() {
                // Never far from the edge: an ill-conditioned answer can be anywhere.
                Some(best) if best.dist((pa + pb) / 2.0) <= 2.0 * pa.dist(pb) + 1e-12 => (best, a),
                Some(_) => ((pa + pb) / 2.0, a),
                None => {
                    let best = [pa, (pa + pb) / 2.0, pb].into_iter().min_by(|x, y| q.value(*x).total_cmp(&q.value(*y))).unwrap_or(pa);
                    (best, a)
                }
            },
        };
        let surface = self.surface[ia].plus(self.surface[ib]);
        Some((q.value(position) / w, surface.value(position).max(0.0) / w, position, keeps))
    }

    fn run(&mut self) -> Reduced {
        {
            let _s = solidcraft_profile::span("scan", "reduce: prepare");
            self.prepare();
        }
        {
            let _s = solidcraft_profile::span("scan", "reduce: seed");
            self.seed();
        }
        let _s = solidcraft_profile::span("scan", "reduce: drain");
        self.drain()
    }

    /// Every edge into the heap once, at its cost.
    fn seed(&mut self) {
        self.heap.reserve(self.tris.len() * 3 / 2);
        for v in 0..self.pos.len() {
            self.stamp = self.stamp.wrapping_add(1);
            for slot in 0..self.incident[v].len() {
                let tri = self.tris[self.incident[v][slot] as usize];
                for other in tri {
                    if other as usize > v && self.mark[other as usize] != self.stamp {
                        self.mark[other as usize] = self.stamp;
                        if let Some((cost, error, _, _)) = self.candidate(v as u32, other) {
                            self.push(Entry {
                                cost,
                                error,
                                a: v as u32,
                                b: other,
                                version_a: self.version[v],
                                version_b: self.version[other as usize],
                            });
                        }
                    }
                }
            }
        }
    }

    /// Collapses made cheapest first until a limit stops them or none is left. A held reduction
    /// plans the next edges side by side (most of a collapse's time is asking the scan whether the
    /// faces it leaves stay near it: a water pump's 4 million collapses asked 80 million times,
    /// 2026-12-13), then makes them in turn, cheapest first, as one after another would: a plan is
    /// used only while no collapse made before it in the batch has touched the edge's ends or
    /// their neighbours (all a plan reads), and no edge that collapse costed again comes before
    /// it; the first that fails either goes back with the rest, to be popped again in its place.
    /// The same collapses, in the same order, whatever the threads.
    fn drain(&mut self) -> Reduced {
        let target = self.settings.target;
        let limit = if self.settings.max_error > 0.0 { self.settings.max_error * self.settings.max_error } else { f64::INFINITY };
        let (mut collapses, mut largest, mut stopped, mut stale) = (0, 0.0f64, Stopped::Done, 0usize);
        let most = if self.held.is_some() && crate::par::threads() > 1 { PLAN_BATCH } else { 1 };
        let mut dirty = vec![0u32; self.pos.len()];
        let mut round = 0u32;
        let mut batch: Vec<Entry> = Vec::with_capacity(most);
        let (start, mut steps) = (self.alive_count, 0u32);
        'drain: loop {
            if self.watched {
                if steps % WATCH_EVERY == 0 {
                    // Triangles gone of those it started with: a reduction held to the scan stops
                    // where the scan holds it, short of all of them.
                    crate::progress::stage("reducing the scan, triangles collapsed", start - self.alive_count, start);
                    if solidcraft_kernel::watch::cancelled() {
                        stopped = Stopped::Cancelled;
                        break 'drain;
                    }
                }
                steps = steps.wrapping_add(1);
            }
            batch.clear();
            while batch.len() < most {
                let Some(entry) = self.pop() else { break };
                if stale > self.heap.len() / PURGE_SHARE {
                    self.purge();
                    stale = 0;
                }
                if !self.live(&entry) {
                    stale += 1;
                    continue;
                }
                batch.push(entry);
            }
            if batch.is_empty() {
                break;
            }
            let plans: Vec<Plan> = if batch.len() == 1 { vec![self.plan(&batch[0])] } else { crate::par::map(batch.len(), |k| self.plan(&batch[k])) };
            round = round.wrapping_add(1);
            self.low_push = None;
            for k in 0..batch.len() {
                let entry = batch[k];
                if target > 0 && self.alive_count <= target {
                    stopped = Stopped::Target;
                    break 'drain;
                }
                let touched = dirty[entry.a as usize] == round || dirty[entry.b as usize] == round;
                let passed = self.low_push.is_some_and(|low| low < (entry.cost, entry.a, entry.b));
                if touched || passed {
                    for back in &batch[k..] {
                        self.push(*back);
                    }
                    break;
                }
                if !self.live(&entry) {
                    stale += 1;
                    continue;
                }
                if entry.error > limit {
                    stopped = Stopped::Error;
                    break 'drain;
                }
                if let Plan::Collapse { keep, .. } = plans[k] {
                    let gone = if keep == entry.a { entry.b } else { entry.a };
                    for v in [keep, gone] {
                        dirty[v as usize] = round;
                        for &t in &self.incident[v as usize] {
                            if self.alive[t as usize] {
                                for w in self.tris[t as usize] {
                                    dirty[w as usize] = round;
                                }
                            }
                        }
                    }
                }
                if self.apply(entry, plans[k]) {
                    collapses += 1;
                    largest = largest.max(entry.error.sqrt());
                }
            }
        }
        if stopped == Stopped::Done && target > 0 && self.alive_count <= target {
            stopped = Stopped::Target;
        }
        self.finish(collapses, stopped, largest)
    }

    /// What collapsing the entry's edge would do, decided against the mesh as it stands and
    /// changing nothing: refused by a rule, or collapsed to `p` keeping `keep`, held to `bound`.
    /// Apart from the mesh, so the next edges' plans can be made side by side (see [`Self::drain`]).
    fn plan(&self, entry: &Entry) -> Plan {
        let (a, b) = (entry.a, entry.b);
        let (ia, ib) = (a as usize, b as usize);
        let shared = self.incident[ia].iter().filter(|&&t| self.alive[t as usize] && has(self.tris[t as usize], b)).count();
        if !(1..=2).contains(&shared) {
            return Plan::Refused(Rule::Faces);
        }
        // Two rim points joined by an edge that is not the rim: collapsing it would pinch.
        if self.rim[ia] && self.rim[ib] && shared != 1 {
            return Plan::Refused(Rule::Pinch);
        }
        let Some((_, _, p, keep)) = self.candidate(a, b) else {
            return Plan::Refused(Rule::Locked);
        };
        let gone = if keep == a { b } else { a };
        let (ik, ig) = (keep as usize, gone as usize);
        // The link condition: the two may share no neighbours but those opposite the edge.
        let mut around_keep: Vec<u32> = Vec::new();
        for &t in &self.incident[ik] {
            if self.alive[t as usize] {
                for other in self.tris[t as usize] {
                    if other != keep && !around_keep.contains(&other) {
                        around_keep.push(other);
                    }
                }
            }
        }
        let mut shared_around: Vec<u32> = Vec::new();
        for &t in &self.incident[ig] {
            if !self.alive[t as usize] {
                continue;
            }
            for other in self.tris[t as usize] {
                if other != gone && other != keep && around_keep.contains(&other) && !shared_around.contains(&other) {
                    shared_around.push(other);
                }
            }
        }
        let common = shared_around.len();
        if common != shared {
            return Plan::Refused(Rule::Link);
        }
        // No face may turn over, or become a sliver, at the new place.
        for vertex in [ik, ig] {
            for &t in &self.incident[vertex] {
                if !self.alive[t as usize] {
                    continue;
                }
                let tri = self.tris[t as usize];
                if has(tri, keep) && has(tri, gone) {
                    continue;
                }
                let before = tri.map(|i| self.pos[i as usize]);
                let after = tri.map(|i| if i == keep || i == gone { p } else { self.pos[i as usize] });
                let nb = (before[1] - before[0]).cross(before[2] - before[0]);
                let na = (after[1] - after[0]).cross(after[2] - after[0]);
                let (lb, la) = (nb.len(), na.len());
                if la == 0.0 || la <= 1e-14 * lb {
                    return Plan::Refused(Rule::Turned);
                }
                if lb > 0.0 && (nb / lb).dot(na / la) < 0.2 {
                    return Plan::Refused(Rule::Turned);
                }
            }
        }
        // Held to the scan: the new point and every face it leaves stay within the smaller budget.
        let bound = match &self.held {
            Some(h) => {
                let bound = h.budget[ia].min(h.budget[ib]);
                // Asked of the tree as a yes or no (it stops at the first triangle within the
                // bound): nearly all of a held reduction's time is these questions.
                let far = |q: Vec3| !reaches(h.tree, q, bound);
                if far(p) {
                    return Plan::Refused(Rule::Far);
                }
                let mut fan = Vec::new();
                // The sides from the new point measured so far: each is a side of two faces.
                let mut sides: Vec<u32> = Vec::new();
                for vertex in [ik, ig] {
                    for &t in &self.incident[vertex] {
                        let tri = self.tris[t as usize];
                        if !self.alive[t as usize] || (has(tri, keep) && has(tri, gone)) {
                            continue;
                        }
                        let before = tri.map(|i| self.pos[i as usize]);
                        let after = tri.map(|i| if i == keep || i == gone { p } else { self.pos[i as usize] });
                        // No face may shrink to a sliver (d0's rule: a thousandth of its area):
                        // a coarse mesh of slivers lays patches no tessellation can follow.
                        let (nb, na) = ((before[1] - before[0]).cross(before[2] - before[0]), (after[1] - after[0]).cross(after[2] - after[0]));
                        if na.len() < HELD_SLIVER * nb.len() {
                            return Plan::Refused(Rule::Sliver);
                        }
                        // Nor may a fair face become one with a corner under HELD_FLOOR (a scan's own
                        // slivers may still be collapsed away): on a flat, collapses cost nothing and
                        // left fans of long needles that no flip or collapse mends afterwards.
                        if smallest_corner(&after) < HELD_FLOOR && smallest_corner(&before) >= HELD_FLOOR {
                            return Plan::Refused(Rule::Corner);
                        }
                        let middle = (after[0] + after[1] + after[2]) / 3.0;
                        if far(middle) {
                            return Plan::Refused(Rule::Far);
                        }
                        for (&v, q) in tri.iter().zip(&after) {
                            if *q == p || sides.contains(&v) {
                                continue;
                            }
                            sides.push(v);
                            if far((*q + p) / 2.0) {
                                return Plan::Refused(Rule::Far);
                            }
                        }
                        fan.push(after);
                    }
                }
                // No long needle where the surface curves (a long thin face across a rounded rim
                // makes patches no tessellation can follow).
                let normal = |t: &[Vec3; 3]| {
                    let n = (t[1] - t[0]).cross(t[2] - t[0]);
                    let l = n.len();
                    (l > 0.0).then(|| n / l)
                };
                for t in &fan {
                    let sides = [t[0].dist(t[1]), t[1].dist(t[2]), t[2].dist(t[0])];
                    let long = sides.iter().copied().fold(0.0, f64::max);
                    let squares: f64 = sides.iter().map(|x| x * x).sum();
                    let area2 = (t[1] - t[0]).cross(t[2] - t[0]).len();
                    let shape = if squares > 0.0 { 2.0 * 3f64.sqrt() * area2 / squares } else { 0.0 };
                    if shape >= HELD_NEEDLE || long <= HELD_LONG * bound {
                        continue;
                    }
                    let Some(n) = normal(t) else {
                        return Plan::Refused(Rule::Needle);
                    };
                    if fan.iter().filter_map(normal).any(|m| m.dot(n) < HELD_CURVED) {
                        return Plan::Refused(Rule::Needle);
                    }
                }
                // What the collapse takes away must stay covered: the two points it merges within
                // the bound of the faces it leaves (d0's rule), so a thin rim is not cut off.
                let covered = |q: Vec3| fan.iter().any(|t| solidcraft_geom::compare::closest_on_triangle(q, t[0], t[1], t[2]).dist(q) <= bound);
                if !covered(self.pos[ia]) || !covered(self.pos[ib]) {
                    return Plan::Refused(Rule::Uncovered);
                }
                Some(bound)
            }
            None => None,
        };
        Plan::Collapse { p, keep, bound }
    }

    /// Collapses the entry's edge as `plan` says, or counts the rule that refused it: whether
    /// it collapsed.
    fn apply(&mut self, entry: Entry, plan: Plan) -> bool {
        let (p, keep, bound) = match plan {
            Plan::Collapse { p, keep, bound } => (p, keep, bound),
            Plan::Refused(rule) => {
                let r = &mut self.refused;
                *match rule {
                    Rule::Faces => &mut r.faces,
                    Rule::Pinch => &mut r.pinch,
                    Rule::Locked => &mut r.locked,
                    Rule::Link => &mut r.link,
                    Rule::Turned => &mut r.turned,
                    Rule::Far => &mut r.far,
                    Rule::Sliver => &mut r.sliver,
                    Rule::Corner => &mut r.corner,
                    Rule::Needle => &mut r.needle,
                    Rule::Uncovered => &mut r.uncovered,
                } += 1;
                return false;
            }
        };
        let (a, b) = (entry.a, entry.b);
        let (ia, ib) = (a as usize, b as usize);
        let gone = if keep == a { b } else { a };
        let (ik, ig) = (keep as usize, gone as usize);
        // `gone` becomes `keep`, at `p`.
        for slot in 0..self.incident[ig].len() {
            let t = self.incident[ig][slot];
            if !self.alive[t as usize] {
                continue;
            }
            let tri = self.tris[t as usize];
            if has(tri, keep) {
                self.alive[t as usize] = false;
                self.alive_count -= 1;
                continue;
            }
            self.tris[t as usize] = tri.map(|c| if c == gone { keep } else { c });
            self.incident[ik].push(t);
        }
        self.incident[ig] = Vec::new();
        let alive = &self.alive;
        self.incident[ik].retain(|&t| alive[t as usize]);
        for slot in 0..self.incident[ik].len() {
            let tri = self.tris[self.incident[ik][slot] as usize];
            for other in tri {
                if other != keep {
                    let alive = &self.alive;
                    self.incident[other as usize].retain(|&t| alive[t as usize]);
                }
            }
        }
        self.pos[ik] = p;
        if let (Some(h), Some(bound)) = (self.held.as_mut(), bound) {
            h.budget[ik] = bound;
        }
        self.quadric[ik] = self.quadric[ia].plus(self.quadric[ib]);
        self.surface[ik] = self.surface[ia].plus(self.surface[ib]);
        self.weight[ik] = self.weight[ia] + self.weight[ib];
        self.rim[ik] = self.rim[ia] || self.rim[ib];
        self.locked[ik] = self.locked[ia] || self.locked[ib];
        self.version[ik] = self.version[ik].wrapping_add(1);
        self.version[ig] = u32::MAX;
        // The merged point's edges have new costs.
        self.stamp = self.stamp.wrapping_add(1);
        for slot in 0..self.incident[ik].len() {
            let tri = self.tris[self.incident[ik][slot] as usize];
            for other in tri {
                if other != keep && self.mark[other as usize] != self.stamp {
                    self.mark[other as usize] = self.stamp;
                    let (lo, hi) = (keep.min(other), keep.max(other));
                    if let Some((cost, error, _, _)) = self.candidate(lo, hi) {
                        self.push(Entry { cost, error, a: lo, b: hi, version_a: self.version[lo as usize], version_b: self.version[hi as usize] });
                    }
                }
            }
        }
        true
    }

    /// The reduction as it stands with only the points and faces left, numbered as [`Self::finish`]
    /// numbers them: each point keeps its planes, weight, rim, lock and budget, so collapsing can
    /// go on from here as it would have from the full one.
    fn compact(&self) -> Reducer<'a> {
        let mut remap = vec![u32::MAX; self.pos.len()];
        let mut from: Vec<usize> = Vec::new();
        let mut tris = Vec::with_capacity(self.alive_count);
        for (t, tri) in self.tris.iter().enumerate() {
            if !self.alive[t] {
                continue;
            }
            tris.push(tri.map(|c| {
                if remap[c as usize] == u32::MAX {
                    remap[c as usize] = from.len() as u32;
                    from.push(c as usize);
                }
                remap[c as usize]
            }));
        }
        let n = from.len();
        let mut incident = vec![Vec::new(); n];
        for (t, tri) in tris.iter().enumerate() {
            for &v in tri {
                incident[v as usize].push(t as u32);
            }
        }
        let held = self.held.as_ref().map(|h| Held { tree: h.tree, budget: from.iter().map(|&v| h.budget[v]).collect() });
        Reducer {
            settings: self.settings,
            held,
            pos: from.iter().map(|&v| self.pos[v]).collect(),
            quadric: from.iter().map(|&v| self.quadric[v]).collect(),
            surface: from.iter().map(|&v| self.surface[v]).collect(),
            weight: from.iter().map(|&v| self.weight[v]).collect(),
            alive: vec![true; tris.len()],
            low_push: None,
            alive_count: tris.len(),
            refused: self.refused,
            watched: self.watched,
            tris,
            incident,
            version: vec![0; n],
            rim: from.iter().map(|&v| self.rim[v]).collect(),
            locked: from.iter().map(|&v| self.locked[v]).collect(),
            mark: vec![0; n],
            stamp: 0,
            heap: Vec::new(),
        }
    }

    fn finish(&self, collapses: usize, stopped: Stopped, largest_error: f64) -> Reduced {
        let mut remap = vec![u32::MAX; self.pos.len()];
        let mut positions = Vec::new();
        let mut triangles = Vec::with_capacity(self.alive_count);
        for (t, tri) in self.tris.iter().enumerate() {
            if !self.alive[t] {
                continue;
            }
            triangles.push(tri.map(|c| {
                if remap[c as usize] == u32::MAX {
                    remap[c as usize] = positions.len() as u32;
                    positions.push(self.pos[c as usize]);
                }
                remap[c as usize]
            }));
        }
        Reduced { positions, triangles, collapses, stopped, largest_error }
    }
}

/// The smallest corner of a triangle (radians; 0 for a degenerate one).
fn smallest_corner(t: &[Vec3; 3]) -> f64 {
    (0..3)
        .map(|k| {
            let (u, v) = (t[(k + 1) % 3] - t[k], t[(k + 2) % 3] - t[k]);
            let l = u.len() * v.len();
            if l > 0.0 { (u.dot(v) / l).clamp(-1.0, 1.0).det_acos() } else { 0.0 }
        })
        .fold(std::f64::consts::PI, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_meshes::fine_cuboid;

    /// A finely cut box reduces to its twelve triangles' worth without moving a corner: flat faces
    /// cost nothing to collapse, and the box stays the box.
    #[test]
    fn a_fine_box_reduces_to_a_coarse_one() {
        let (positions, triangles) = fine_cuboid(Vec3::ZERO, Vec3::new(30.0, 20.0, 10.0), 10);
        let scan = Scan::new(&positions, &triangles);
        let done = reduce(&scan, Settings { target: 100, max_error: 0.0, keep_rim: true }).unwrap();
        assert!(done.triangles.len() <= 100 && done.stopped == Stopped::Target, "{} {:?}", done.triangles.len(), done.stopped);
        assert!(done.largest_error < 1e-6, "flat collapses: {}", done.largest_error);
        let (lo, hi) = done.positions.iter().fold((done.positions[0], done.positions[0]), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        assert!(lo.dist(Vec3::ZERO) < 1e-9 && hi.dist(Vec3::new(30.0, 20.0, 10.0)) < 1e-9, "the box's corners kept: {lo:?} {hi:?}");
        // Every point still on the box's surface.
        let on = |p: &Vec3| [p.x, p.y, p.z].iter().zip([30.0, 20.0, 10.0]).any(|(c, s)| c.abs() < 1e-9 || (c - s).abs() < 1e-9);
        assert!(done.positions.iter().all(on));
    }

    /// A flat disc reduced to a few triangles: its rim is cut across, as it must be, but every
    /// point stays in the disc's plane, so the surface has not moved and the error says so. The
    /// rim's penalty still ranks the collapses (the rim goes last) but is no part of the error.
    #[test]
    fn a_flat_sheets_error_is_how_far_its_surface_moved_not_its_rim() {
        let (rings, spokes, radius) = (8u32, 48u32, 50.0);
        let mut positions = vec![Vec3::ZERO];
        for i in 1..=rings {
            for j in 0..spokes {
                let (r, a) = (radius * f64::from(i) / f64::from(rings), std::f64::consts::TAU * f64::from(j) / f64::from(spokes));
                positions.push(Vec3::new(r * a.det_cos(), r * a.det_sin(), 0.0));
            }
        }
        let at = |i: u32, j: u32| 1 + (i - 1) * spokes + j % spokes;
        let mut triangles = Vec::new();
        for j in 0..spokes {
            triangles.push([0, at(1, j), at(1, j + 1)]);
            for i in 1..rings {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let done = reduce(&scan, Settings { target: 8, max_error: 0.0, keep_rim: true }).unwrap();
        assert!(done.triangles.len() <= 8 && done.stopped == Stopped::Target, "{} {:?}", done.triangles.len(), done.stopped);
        assert!(done.positions.iter().all(|p| p.z.abs() < 1e-9), "still in its plane");
        assert!(done.largest_error < 1e-6, "nothing left the plane: {}", done.largest_error);
        // Held to an error, the same: a flat sheet is within any error, down to the target.
        let held = reduce(&scan, Settings { target: 8, max_error: 0.01, keep_rim: true }).unwrap();
        assert!(held.triangles.len() <= 8 && held.stopped == Stopped::Target, "{} {:?}", held.triangles.len(), held.stopped);
    }

    /// Within an area (the box's top), only the area is reduced: every triangle outside it comes
    /// out as it went in, corner for corner, and the area's own are fewer.
    #[test]
    fn only_the_area_is_reduced() {
        let size = Vec3::new(30.0, 20.0, 10.0);
        let (positions, triangles) = fine_cuboid(Vec3::ZERO, size, 10);
        let scan = Scan::new(&positions, &triangles);
        let top = |t: &[u32; 3]| t.iter().all(|&v| (positions[v as usize].z - size.z).abs() < 1e-9);
        let area: Vec<bool> = triangles.iter().map(top).collect();
        let (inside, outside) = (area.iter().filter(|a| **a).count(), area.iter().filter(|a| !**a).count());
        let done = reduce_within(&scan, Settings { target: outside + 10, max_error: 0.0, keep_rim: true }, Some(&area)).unwrap();
        let key = |t: [Vec3; 3]| {
            let mut k: Vec<[u64; 3]> = t.iter().map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]).collect();
            k.sort_unstable();
            k
        };
        let made: std::collections::HashSet<_> = done.triangles.iter().map(|t| key(t.map(|v| done.positions[v as usize]))).collect();
        let kept = triangles.iter().zip(&area).filter(|(_, a)| !**a).filter(|(t, _)| made.contains(&key(t.map(|v| positions[v as usize])))).count();
        assert_eq!(kept, outside, "every triangle outside the area as it was");
        let on_top = done.triangles.iter().filter(|t| t.iter().all(|&v| (done.positions[v as usize].z - size.z).abs() < 1e-9)).count();
        assert!(on_top < inside / 2, "the top reduced: {on_top} of {inside}");
        // With no area, the whole scan.
        assert_eq!(
            reduce_within(&scan, Settings { target: 100, max_error: 0.0, keep_rim: true }, None),
            reduce(&scan, Settings { target: 100, max_error: 0.0, keep_rim: true })
        );
    }

    /// An open cap of a sphere R 80, 100 mm across, in 60,000 triangles, reduced to a tenth of
    /// them. Measured both ways against the cap as it was (every point of the one against the
    /// other's triangles, the rim's included), nothing is farther than 0.02 mm (0.010 each way);
    /// and the error reported is of that size, not a rim's penalty and not nothing.
    #[test]
    fn a_cap_reduced_to_a_tenth_stays_within_two_hundredths_rim_included() {
        let (rings, spokes, radius) = (100u32, 300u32, 80.0f64);
        let open = (50.0 / radius).det_asin();
        let mut positions = vec![Vec3::new(0.0, 0.0, radius)];
        for i in 1..=rings {
            let down = open * f64::from(i) / f64::from(rings);
            for j in 0..spokes {
                let round = std::f64::consts::TAU * f64::from(j) / f64::from(spokes);
                positions.push(Vec3::new(
                    radius * down.det_sin() * round.det_cos(),
                    radius * down.det_sin() * round.det_sin(),
                    radius * down.det_cos(),
                ));
            }
        }
        let at = |i: u32, j: u32| 1 + (i - 1) * spokes + j % spokes;
        let mut triangles = Vec::new();
        for j in 0..spokes {
            triangles.push([0, at(1, j), at(1, j + 1)]);
            for i in 1..rings {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let done = reduce(&scan, Settings { target: triangles.len() / 10, max_error: 0.0, keep_rim: true }).unwrap();
        assert!(done.triangles.len() <= triangles.len() / 10 && done.stopped == Stopped::Target, "{} {:?}", done.triangles.len(), done.stopped);
        // Every corner and every triangle's middle of the one, against the other.
        let sampled = |positions: &[Vec3], triangles: &[[u32; 3]]| -> Vec<Vec3> {
            let middles = triangles.iter().map(|t| (positions[t[0] as usize] + positions[t[1] as usize] + positions[t[2] as usize]) / 3.0);
            positions.iter().copied().chain(middles).collect()
        };
        let farthest = |points: &[Vec3], positions: &[Vec3], triangles: &[[u32; 3]]| {
            let mesh = solidcraft_geom::Mesh { positions: positions.to_vec(), triangles: triangles.to_vec(), ..Default::default() };
            let d = crate::deviation::measure(points, &mesh, 0.02, 10.0);
            assert_eq!(d.unmatched, 0);
            d.max_above.abs().max(d.max_below.abs())
        };
        let was_to_now = farthest(&sampled(&positions, &triangles), &done.positions, &done.triangles);
        let now_to_was = farthest(&sampled(&done.positions, &done.triangles), &positions, &triangles);
        assert!(was_to_now <= 0.02 && now_to_was <= 0.02, "{was_to_now} {now_to_was}");
        // The rim is where it was: every point of the old rim within 0.02 of the reduced cap is
        // part of the above; and the new rim's points are on the old rim's circle.
        let rim = |p: &Vec3| ((p.x.det_hypot(p.y) - 50.0).abs() < 1e-6) && (p.z - radius * open.det_cos()).abs() < 1e-6;
        assert!(done.positions.iter().filter(|p| rim(p)).count() >= 30, "the rim keeps its points");
        // The error reported is the worst collapse's root mean square, so a little under the
        // farthest point measured (0.0083 against 0.0101 here), and never a different size.
        let worst = was_to_now.max(now_to_was);
        assert!(done.largest_error <= worst && done.largest_error >= 0.75 * worst, "{} against {worst}", done.largest_error);
    }

    /// A curved surface stops where the error allows; a limit that allows nothing collapses nothing
    /// that bends.
    #[test]
    fn the_error_limit_stops_a_curved_surface() {
        let n = 40u32;
        let mut positions = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                let (x, y) = (f64::from(i), f64::from(j));
                positions.push(Vec3::new(x, y, 0.02 * ((x - 20.0).det_powi(2) + (y - 20.0).det_powi(2))));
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
        let loose = reduce(&scan, Settings { target: 0, max_error: 0.1, keep_rim: true }).unwrap();
        let tight = reduce(&scan, Settings { target: 0, max_error: 0.02, keep_rim: true }).unwrap();
        assert_eq!((loose.stopped, tight.stopped), (Stopped::Error, Stopped::Error));
        assert!(
            loose.triangles.len() < tight.triangles.len() && tight.triangles.len() < triangles.len(),
            "{} {}",
            loose.triangles.len(),
            tight.triangles.len()
        );
        assert!(loose.largest_error <= 0.1 && tight.largest_error <= 0.02);
        assert!(reduce(&scan, Settings { target: 0, max_error: 0.0, keep_rim: true }).is_none(), "no limit");
    }

    /// A sphere R 40 in 20,000 triangles, reduced as far as 0.05 mm allows: it loses most of its
    /// triangles, and measured both ways against the sphere as it was (corners and middles)
    /// nothing is farther than 0.05. Within an area (its upper half), every point below stays.
    #[test]
    fn a_reduction_to_a_tolerance_stays_within_it_and_within_its_area() {
        let (rings, spokes, radius) = (100u32, 100u32, 40.0f64);
        let mut positions = vec![Vec3::new(0.0, 0.0, radius)];
        for i in 1..rings {
            let down = std::f64::consts::PI * f64::from(i) / f64::from(rings);
            for j in 0..spokes {
                let round = std::f64::consts::TAU * f64::from(j) / f64::from(spokes);
                positions.push(Vec3::new(
                    radius * down.det_sin() * round.det_cos(),
                    radius * down.det_sin() * round.det_sin(),
                    radius * down.det_cos(),
                ));
            }
        }
        positions.push(Vec3::new(0.0, 0.0, -radius));
        let last = positions.len() as u32 - 1;
        let at = |i: u32, j: u32| 1 + (i - 1) * spokes + j % spokes;
        let mut triangles = Vec::new();
        for j in 0..spokes {
            triangles.push([0, at(1, j), at(1, j + 1)]);
            for i in 1..rings - 1 {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
            triangles.push([last, at(rings - 1, j + 1), at(rings - 1, j)]);
        }
        let scan = Scan::new(&positions, &triangles);
        let free = Settings { target: 0, max_error: 0.0, keep_rim: true };
        let whole = reduce_within_tolerance(&scan, free, 0.05, None).unwrap();
        assert!(whole.farthest <= 0.05 && whole.farthest > 0.02 && whole.share_within == 1.0, "{} {}", whole.farthest, whole.share_within);
        let done = whole.reduced;
        assert!(done.triangles.len() < triangles.len() / 4, "{} of {}", done.triangles.len(), triangles.len());
        let sampled = |positions: &[Vec3], triangles: &[[u32; 3]]| -> Vec<Vec3> {
            let middles = triangles.iter().map(|t| (positions[t[0] as usize] + positions[t[1] as usize] + positions[t[2] as usize]) / 3.0);
            positions.iter().copied().chain(middles).collect()
        };
        let farthest = |points: &[Vec3], positions: &[Vec3], triangles: &[[u32; 3]]| {
            let mesh = solidcraft_geom::Mesh { positions: positions.to_vec(), triangles: triangles.to_vec(), ..Default::default() };
            let d = crate::deviation::measure(points, &mesh, 0.05, 10.0);
            assert_eq!(d.unmatched, 0);
            d.max_above.abs().max(d.max_below.abs())
        };
        let was_to_now = farthest(&sampled(&positions, &triangles), &done.positions, &done.triangles);
        let now_to_was = farthest(&sampled(&done.positions, &done.triangles), &positions, &triangles);
        assert!(was_to_now <= 0.05 && now_to_was <= 0.05, "{was_to_now} {now_to_was}");
        assert!(whole.farthest <= was_to_now + 1e-6, "the corners alone, so no more than with the middles: {}", whole.farthest);
        // A tighter tolerance keeps more.
        let tight = reduce_within_tolerance(&scan, free, 0.005, None).unwrap().reduced;
        assert!(tight.triangles.len() > done.triangles.len(), "{} against {}", tight.triangles.len(), done.triangles.len());
        // The upper half only: every point at or below the middle is still there.
        let upper: Vec<bool> = triangles.iter().map(|t| t.iter().all(|&v| positions[v as usize].z > 0.0)).collect();
        let half = reduce_within_tolerance(&scan, free, 0.05, Some(&upper)).unwrap().reduced;
        assert!(half.triangles.len() < triangles.len() && half.triangles.len() > done.triangles.len());
        let kept = |p: &Vec3| half.positions.iter().any(|q| q.dist(*p) < 1e-12);
        assert!(positions.iter().filter(|p| p.z <= 0.0).all(kept), "the lower half is as it was");
        assert!(reduce_within_tolerance(&scan, free, 0.0, None).is_none() && reduce_within_tolerance(&scan, free, f64::NAN, None).is_none());
    }

    /// A held reduction taken further under budgets four times as loose, without reducing the scan
    /// again: the mesh still lies within those budgets of the scan (its points, and the middles of
    /// its faces and sides), comes to about as few triangles as one reduced from the scan under
    /// them, and is the same mesh each time it is asked for. Kept or not, the first reduction is
    /// the one [`reduce_held`] gives.
    /// A held reduction made on one thread (each edge planned and collapsed in turn) and on eight
    /// (edges planned side by side in batches, collapsed in turn): the same mesh, bit for bit, the
    /// same collapses counted, the same refusals by rule, and so on under looser budgets after.
    #[test]
    fn a_held_reduction_on_one_thread_or_many_is_the_same() {
        let n = 120u32;
        let mut positions = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                let (x, y) = (f64::from(i) / 3.0, f64::from(j) / 3.0);
                positions.push(Vec3::new(x, y, 0.4 * (x / 2.5).det_sin() * (y / 3.5).det_cos() + 0.01 * (x * y).det_sin()));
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
        let tree = TriangleTree::of(&positions, &triangles);
        let held = Settings { target: 4, max_error: 0.0, keep_rim: true };
        let budget = vec![0.03; positions.len()];
        let on = |threads: usize| {
            rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("a pool").install(|| {
                let (made, kept) = reduce_held_kept(&scan, held, &budget, &tree).expect("reduced");
                let (looser, _) = kept.loosened(3.0);
                (made, kept.refused(), looser)
            })
        };
        let (one, many) = (on(1), on(8));
        assert!(one.0.collapses > 10_000, "{} collapses", one.0.collapses);
        let bits = |r: &Reduced| r.positions.iter().map(|q| [q.x.to_bits(), q.y.to_bits(), q.z.to_bits()]).collect::<Vec<_>>();
        assert_eq!(bits(&one.0), bits(&many.0));
        assert_eq!((&one.0.triangles, one.0.collapses, one.0.stopped), (&many.0.triangles, many.0.collapses, many.0.stopped));
        assert_eq!(one.1, many.1, "the same refusals");
        assert_eq!(bits(&one.2), bits(&many.2));
        assert_eq!(one.2.triangles, many.2.triangles);
    }

    #[test]
    fn a_held_reduction_goes_on_under_looser_budgets_within_them() {
        let n = 80u32;
        let mut positions = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                let (x, y) = (f64::from(i) / 2.0, f64::from(j) / 2.0);
                positions.push(Vec3::new(
                    x,
                    y,
                    0.02 * ((x - 20.0).det_powi(2) + (y - 20.0).det_powi(2)) + 0.3 * (x / 3.0).det_sin() * (y / 4.0).det_cos(),
                ));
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
        let tree = TriangleTree::of(&positions, &triangles);
        let held = Settings { target: 4, max_error: 0.0, keep_rim: true };
        let budget = |b: f64| vec![b; positions.len()];
        let (tight, kept) = reduce_held_kept(&scan, held, &budget(0.02), &tree).unwrap();
        assert_eq!(Some(&tight), reduce_held(&scan, held, &budget(0.02), &tree).as_ref(), "keeping it changes nothing");
        let (loose, _) = kept.loosened(4.0);
        assert_eq!(loose, kept.loosened(4.0).0, "the same each time");
        let scratch = reduce_held(&scan, held, &budget(0.08), &tree).unwrap();
        let off = |q: Vec3| tree.nearest(q).map_or(f64::INFINITY, |(d, _)| d);
        let mut worst = 0.0f64;
        for t in &loose.triangles {
            let [a, b, c] = t.map(|v| loose.positions[v as usize]);
            for q in [a, b, c, (a + b + c) / 3.0, (a + b) / 2.0, (b + c) / 2.0, (c + a) / 2.0] {
                worst = worst.max(off(q));
            }
        }
        assert!(worst <= 0.08 + 1e-9, "{worst} mm off the scan, past the looser budget");
        let (few, fewer, from_scan) = (tight.triangles.len(), loose.triangles.len(), scratch.triangles.len());
        assert!(fewer < few && few < triangles.len(), "{} → {few} → {fewer}", triangles.len());
        assert!(4 * fewer <= 5 * from_scan && 4 * from_scan <= 5 * fewer, "{fewer} going on, {from_scan} from the scan");
        assert!(loose.collapses > tight.collapses && loose.largest_error >= tight.largest_error, "the collapses of both counted");
        // Budgets no looser: nothing is undone, and a factor under 1 is taken as 1.
        assert_eq!(kept.loosened(0.5).0, kept.loosened(1.0).0);
        assert!(kept.loosened(1.0).0.triangles.len() <= few);
    }

    /// A watch that says stop at its `stop_at`-th ask, and counts its asks.
    struct Asks {
        asked: std::sync::atomic::AtomicUsize,
        stop_at: usize,
    }

    impl Asks {
        fn new(stop_at: usize) -> std::sync::Arc<Self> {
            std::sync::Arc::new(Asks { asked: Default::default(), stop_at })
        }
        fn asked(&self) -> usize {
            self.asked.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    impl solidcraft_kernel::watch::Watch for Asks {
        fn cancelled(&self) -> bool {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1 >= self.stop_at
        }
        fn progress(&self, _: &'static str, _: usize, _: usize) {}
    }

    fn bumpy(n: u32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut positions = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                let (x, y) = (f64::from(i) / 3.0, f64::from(j) / 3.0);
                positions.push(Vec3::new(x, y, 0.4 * (x / 2.5).det_sin() * (y / 3.5).det_cos() + 0.01 * (x * y).det_sin()));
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
        (positions, triangles)
    }

    /// Cancel ends a watched reduction at the very ask that says so, a few hundred steps in, with
    /// what it collapsed so far, and says how far it was; a watch that never says so changes
    /// nothing, collapse for collapse (scan audit #46: a cancelled Auto Surface ran on unseen).
    #[test]
    fn a_cancel_ends_a_reduction_promptly_and_no_cancel_changes_nothing() {
        use solidcraft_kernel::watch::watching;
        let (positions, triangles) = bumpy(120);
        let scan = Scan::new(&positions, &triangles);
        let settings = Settings { target: 4, max_error: 0.0, keep_rim: true };
        let plain = reduce(&scan, settings).expect("reduced");
        assert!(plain.collapses > 10_000, "{} collapses", plain.collapses);

        let never = Asks::new(usize::MAX);
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let hook: crate::progress::Hook = {
            let heard = heard.clone();
            std::sync::Arc::new(move |stage, done, total| heard.lock().unwrap().push((stage, done, total)))
        };
        let watched = crate::progress::reporting(hook, || watching(never.clone(), || reduce_watched(&scan, settings))).expect("reduced");
        assert_eq!(watched, plain, "watched and never cancelled, the same reduction");
        assert!(never.asked() >= plain.collapses / WATCH_EVERY as usize, "asked {} times", never.asked());
        let heard = heard.lock().unwrap();
        assert_eq!(heard.len(), never.asked(), "a stage each ask");
        assert!(heard.iter().all(|&(stage, _, total)| stage == "reducing the scan, triangles collapsed" && total == triangles.len()));
        assert!(heard.windows(2).all(|w| w[0].1 <= w[1].1) && heard.last().is_some_and(|h| h.1 > 0), "it goes forward");

        // Told at its third ask (steps 0, 256 and 512): it stops there.
        let third = Asks::new(3);
        let stopped = watching(third.clone(), || reduce_watched(&scan, settings)).expect("reduced");
        assert_eq!((stopped.stopped, third.asked()), (Stopped::Cancelled, 3));
        assert!(stopped.collapses <= 2 * WATCH_EVERY as usize, "{} collapses after the cancel", stopped.collapses);
        // What it collapsed so far (two triangles gone a collapse, one at the rim).
        let gone = triangles.len() - stopped.triangles.len();
        assert!((stopped.collapses..=2 * stopped.collapses).contains(&gone) && gone > 0, "{gone} gone in {} collapses", stopped.collapses);

        // Held to the scan (Auto Surface's), and taken further, alike.
        let tree = TriangleTree::of(&positions, &triangles);
        let budget = vec![0.03; positions.len()];
        let (held, kept) = reduce_held_kept(&scan, settings, &budget, &tree).expect("reduced");
        let second = Asks::new(2);
        let (cut, _) = watching(second.clone(), || reduce_held_kept(&scan, settings, &budget, &tree)).expect("reduced");
        assert_eq!((cut.stopped, second.asked()), (Stopped::Cancelled, 2));
        assert!(cut.collapses <= WATCH_EVERY as usize * PLAN_BATCH && cut.collapses < held.collapses, "{} of {}", cut.collapses, held.collapses);
        let first = Asks::new(1);
        let (looser, _) = watching(first.clone(), || kept.loosened(3.0));
        assert_eq!((looser.stopped, looser.collapses - held.collapses, first.asked()), (Stopped::Cancelled, 0, 1));
        // Unwatched (Reduce Mesh, Find All's coarse look), a reduction never asks.
        let unasked = Asks::new(1);
        assert_eq!(watching(unasked.clone(), || reduce(&scan, settings)).expect("reduced"), plain);
        assert_eq!(unasked.asked(), 0);
    }
}
