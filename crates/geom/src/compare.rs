//! Comparing two closed triangle meshes without a boolean of the two: how far each surface strays
//! from the other, and the places where only one of them has material.
//!
//! Each surface is sampled: the corners of its triangles, and inside the larger ones the corners
//! and centres of pieces at most `spacing` across. Every sample measures its distance to the other
//! surface (a [`TriangleTree`] over the other's triangles). Samples further away than the
//! tolerance are the deviating surface. One that lies outside the other mesh bounds material
//! only its own mesh has; one inside it bounds material only the other mesh has. The deviating
//! samples are clustered by distance into regions, and each region's volume is integrated along
//! a grid of parallel lines through its box: on each line, the stretches inside one mesh and
//! outside the other, found from where the line crosses the two surfaces. Nothing here
//! intersects the two surfaces, so bodies that share almost every face (two versions of one
//! part) compare as well as any others.

use crate::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use crate::{Aabb3, Mesh};
use cad_geom::ray_frame::RayFrame;
use cad_values::Vec3;

/// Runs a job for every index below `n`: the jobs are independent, so any order and any number
/// of threads will do. [`serial`] runs them one after another; a caller with threads passes one
/// that spreads them. A job that did not run (it panicked on another thread) runs again on the
/// calling thread.
pub type Each<'a> = &'a (dyn Fn(usize, &(dyn Fn(usize) + Sync)) + Sync);

/// Poll checked periodically during [`compare_until`] to cancel long work.
pub type Stop<'a> = &'a (dyn Fn() -> bool + Sync);

fn stopped(stop: Option<Stop>) -> bool {
    stop.is_some_and(|s| s())
}

/// [`Each`] on the calling thread.
pub fn serial(n: usize, job: &(dyn Fn(usize) + Sync)) {
    (0..n).for_each(job);
}

/// How [`compare`] samples and measures.
#[derive(Clone, Copy, Debug)]
pub struct CompareOptions {
    /// Distances up to this are agreement (mm).
    pub tolerance: f64,
    /// The largest size of the pieces a triangle is sampled in (mm); raised when a mesh would
    /// need more than `max_points` samples.
    pub spacing: f64,
    /// Sample points per mesh, about (a mesh of more triangles than two thirds of this is
    /// sampled once per triangle, at its centre and corners, anyway).
    pub max_points: usize,
    /// Lines through a region for its volume, at most.
    pub max_lines: usize,
    /// Regions measured and listed, largest first; the rest are counted in
    /// [`Comparison::unlisted`].
    pub max_regions: usize,
}

impl Default for CompareOptions {
    fn default() -> Self {
        CompareOptions { tolerance: 0.01, spacing: 0.5, max_points: 8_000_000, max_lines: 40_000, max_regions: 50 }
    }
}

/// Which mesh has the material of a region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Material of `a` where `b` has none.
    OnlyInA,
    /// Material of `b` where `a` has none.
    OnlyInB,
}

/// How far one mesh's surface lies from the other's, over its samples.
#[derive(Clone, Copy, Debug, Default)]
pub struct Deviation {
    /// The largest distance (mm) and the sample where it was found.
    pub max: f64,
    pub at: Vec3,
    /// The mean distance, weighted by the surface each sample stands for (mm).
    pub mean: f64,
    /// The surface further than the tolerance from the other mesh, and all of it (mm²).
    pub beyond_area: f64,
    pub area: f64,
    /// Sample points measured.
    pub points: usize,
}

/// The lines a region's volume was integrated along.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lines {
    /// The lines run along this axis (0 = X, 1 = Y, 2 = Z): the region box's shortest.
    pub axis: usize,
    /// Distance between neighbouring lines across the axis, along the next two axes in turn
    /// (for Z: X, then Y) (mm).
    pub spacing: [f64; 2],
    pub count: usize,
    /// Lines left out because they crossed a mesh an odd number of times (a gap in it).
    pub skipped: usize,
}

/// A place where only one mesh has material.
#[derive(Clone, Debug)]
pub struct Region {
    pub side: Side,
    /// The volume of the material only one mesh has here, integrated along [`Region::lines`]
    /// (mm³; NaN when it would take too long to measure).
    pub volume: f64,
    /// That volume's centre and box; the deviating surface's when the lines found none.
    pub center: Vec3,
    pub bbox: Aabb3,
    /// The deviating surface of each mesh here (mm²).
    pub area_a: f64,
    pub area_b: f64,
    /// The largest distance between the surfaces here (mm), and where.
    pub max_deviation: f64,
    pub at: Vec3,
    /// The faces (the meshes' `tri_face` ids) the deviating surface lies on, each with its
    /// deviating area here (mm²); [`Comparison::face_area`] has each face's whole area.
    pub faces_a: Vec<(u32, f64)>,
    pub faces_b: Vec<(u32, f64)>,
    pub lines: Lines,
}

/// What [`compare`] found.
#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub a_to_b: Deviation,
    pub b_to_a: Deviation,
    /// Largest volume first.
    pub regions: Vec<Region>,
    /// Regions found beyond [`CompareOptions::max_regions`] (not measured).
    pub unlisted: usize,
    /// The sample spacing used (mm).
    pub spacing: f64,
    /// The sampled area of each face of `a` and of `b`, by `tri_face` id (mm²).
    pub face_area: [HashMap<u32, f64>; 2],
}

/// The point of triangle `abc` nearest `p` (Ericson, Real-Time Collision Detection, 5.1.5).
pub fn closest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let den = d1 - d3;
        return if den > 0.0 { a + ab * (d1 / den) } else { a };
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let den = d2 - d6;
        return if den > 0.0 { a + ac * (d2 / den) } else { a };
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let den = (d4 - d3) + (d5 - d6);
        return if den > 0.0 { b + (c - b) * ((d4 - d3) / den) } else { b };
    }
    let den = va + vb + vc;
    if den.abs() < 1e-300 {
        return a;
    }
    a + ab * (vb / den) + ac * (vc / den)
}

fn comp(v: Vec3, k: usize) -> f64 {
    match k {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

/// The point with coordinate `ck` on axis `k`, and `cu`, `cv` on the next two axes in turn.
fn from_axes(k: usize, cu: f64, cv: f64, ck: f64) -> Vec3 {
    match k {
        0 => Vec3::new(ck, cu, cv),
        1 => Vec3::new(cv, ck, cu),
        _ => Vec3::new(cu, cv, ck),
    }
}

fn box_of(t: &[Vec3; 3]) -> Aabb3 {
    let mut b = Aabb3::EMPTY;
    t.iter().for_each(|p| b.add(*p));
    b
}

/// Do the boxes overlap on every axis but `skip` (none when `skip > 2`)?
fn boxes_meet(a: &Aabb3, b: &Aabb3, skip: usize) -> bool {
    (0..3).filter(|&k| k != skip).all(|k| comp(a.min, k) <= comp(b.max, k) && comp(b.min, k) <= comp(a.max, k))
}

/// Triangles in a leaf of [`TriangleTree`], at most (unless they all share a centre).
const LEAF: usize = 4;

/// Triangles in a leaf of a tree for rays alone ([`TriangleTree::for_rays`]), at most (unless they
/// all share a centre): a ray looks through a leaf or a few, so larger ones cost it little, and a
/// tree has 16 times fewer nodes than with [`LEAF`].
const RAY_LEAF: usize = 64;

/// Fewest triangles a [`TriangleTree`] splits on another thread.
const SPLIT_BESIDE: usize = 100_000;

/// Where a tree being built reads its triangles' corners: a list of them, or a mesh's own
/// ([`Picked`]), so a tree over a mesh it shares is built without a copy of every corner.
trait Triangles: Sync {
    fn corners(&self, i: usize) -> Option<[Vec3; 3]>;
}

impl Triangles for [[Vec3; 3]] {
    fn corners(&self, i: usize) -> Option<[Vec3; 3]> {
        self.get(i).copied()
    }
}

/// The triangles `ids` of `mesh`, in that order.
struct Picked<'a> {
    mesh: &'a Mesh,
    ids: &'a [u32],
}

impl Triangles for Picked<'_> {
    fn corners(&self, i: usize) -> Option<[Vec3; 3]> {
        self.mesh.tri(self.mesh.triangle_indices().get(*self.ids.get(i)? as usize)?)
    }
}

/// Every triangle of the mesh, by its index in it.
impl Triangles for Mesh {
    fn corners(&self, i: usize) -> Option<[Vec3; 3]> {
        self.tri(self.triangle_indices().get(i)?)
    }
}

/// A triangle's centre as a tree being built keeps it, to split its ranges by.
trait Centre: Copy + Sync {
    fn point(self) -> Vec3;
}

impl Centre for Vec3 {
    fn point(self) -> Vec3 {
        self
    }
}

/// In single precision, half the memory: where a range is split hangs on it, never what a box holds.
impl Centre for [f32; 3] {
    fn point(self) -> Vec3 {
        Vec3::new(f64::from(self[0]), f64::from(self[1]), f64::from(self[2]))
    }
}

/// What a tree is built from: its triangles' corners, their centres, and what kind each is of
/// (none when the tree's triangles are not sorted into kinds), each by its place before sorting;
/// and the triangles in a leaf, at most.
struct Source<'a, T: ?Sized, C> {
    tris: &'a T,
    centres: &'a [C],
    kinds: &'a [u8],
    leaf: usize,
}

/// The most kinds a tree's triangles are sorted into ([`TriangleTree::over_kinds`]).
pub const KINDS: u8 = 31;
const LEAF_BIT: u32 = 1 << 31;
/// Every kind: what a node holds when its tree's triangles are not sorted into kinds.
const ALL_KINDS: u32 = LEAF_BIT - 1;
/// Asked of a search: any triangle, of a kind or of none.
const ANY: u32 = u32::MAX;

fn kind_bit(kinds: &[u8], i: usize) -> u32 {
    match kinds.get(i) {
        Some(&k) if k < KINDS => 1 << k,
        Some(_) => 0,
        None => ALL_KINDS,
    }
}

/// The box round `order`'s triangles, the box round their centres, the axis that is longest
/// across the centres, and the kinds the triangles are of.
fn boxes_of<T: Triangles + ?Sized, C: Centre>(src: &Source<T, C>, order: &[u32]) -> (Aabb3, Aabb3, usize, u32) {
    let (mut bbox, mut cb, mut kinds) = (Aabb3::EMPTY, Aabb3::EMPTY, 0);
    for &i in order {
        if let (Some(t), Some(c)) = (src.tris.corners(i as usize), src.centres.get(i as usize)) {
            bbox = bbox.union(&box_of(&t));
            cb.add(c.point());
            kinds |= kind_bit(src.kinds, i as usize);
        }
    }
    let size = cb.size();
    let axis = if size.x >= size.y && size.x >= size.z {
        0
    } else if size.y >= size.z {
        1
    } else {
        2
    };
    (bbox, cb, axis, kinds)
}

/// `order` (the triangles from `lo` in the tree's order) at its median along `axis`: the first
/// half before it, the rest after.
fn split_at_median<C: Centre>(centres: &[C], order: &mut [u32], axis: usize) -> usize {
    let mid = order.len() / 2;
    order.select_nth_unstable_by(mid, |x, y| {
        let c = |i: &u32| centres.get(*i as usize).map_or(0.0, |c| comp(c.point(), axis));
        c(x).total_cmp(&c(y))
    });
    mid
}

/// The most nodes a tree over `n` triangles has: each range halved at its median down to
/// `leaf` (fewer when triangles sharing a centre end a range sooner). A tree's nodes are made
/// once at this length and each half writes its own part of them: joined half by half as each
/// was made, every level copied all of them again (2.4 GB each time for a model meshed in 55
/// million).
fn most_nodes(n: usize, leaf: usize, seen: &mut HashMap<usize, usize>) -> usize {
    if n <= leaf {
        return 1;
    }
    if let Some(&count) = seen.get(&n) {
        return count;
    }
    let count = 1 + most_nodes(n / 2, leaf, seen) + most_nodes(n - n / 2, leaf, seen);
    seen.insert(n, count);
    count
}

/// The tree over `order` (the triangles from `lo` in the tree's order) written into `nodes`, its
/// root first; `at` is where `nodes` starts in the whole tree's. Its two halves are split on
/// threads of their own for `levels` more levels. Each range is split as one thread splits it, so
/// the triangles end in the same order.
fn subtree<T: Triangles + ?Sized, C: Centre>(src: &Source<T, C>, order: &mut [u32], lo: usize, nodes: &mut [Node], at: usize, levels: u32) {
    if levels == 0 || order.len() < SPLIT_BESIDE {
        return subtree_here(src, order, lo, nodes, at);
    }
    let (bbox, cb, axis, kinds) = boxes_of(src, order);
    let n = order.len();
    let mut seen = HashMap::new();
    let (left_most, right_most) = (most_nodes(n / 2, src.leaf, &mut seen), most_nodes(n - n / 2, src.leaf, &mut seen));
    let Some((root, rest)) = nodes.split_first_mut() else { return };
    if n <= src.leaf || comp(cb.size(), axis) <= 0.0 || rest.len() < left_most + right_most {
        *root = Node::new(&bbox, lo, lo + n, kinds, true);
        return;
    }
    let mid = split_at_median(src.centres, order, axis);
    let (left, right) = order.split_at_mut(mid);
    let (ln, rn) = rest.split_at_mut(left_most);
    *root = Node::new(&bbox, at + 1, at + 1 + left_most, kinds, false);
    let split = std::thread::scope(|scope| {
        let beside = std::thread::Builder::new()
            .name("triangle-tree".into())
            .spawn_scoped(scope, || subtree(src, &mut *left, lo, &mut *ln, at + 1, levels - 1));
        subtree(src, right, lo + mid, rn, at + 1 + left_most, levels - 1);
        beside.is_ok_and(|h| h.join().is_ok())
    });
    // No thread to split it on (the browser), or one that stopped: split here.
    if !split {
        subtree_here(src, left, lo, ln, at + 1);
    }
}

/// [`subtree`] on this thread alone.
fn subtree_here<T: Triangles + ?Sized, C: Centre>(src: &Source<T, C>, order: &mut [u32], lo: usize, nodes: &mut [Node], at: usize) {
    let mut next = 1;
    let mut work = vec![(0usize, 0usize, order.len())];
    while let Some((ni, from, to)) = work.pop() {
        let Some(range) = order.get_mut(from..to) else { continue };
        let (bbox, cb, axis, kinds) = boxes_of(src, range);
        let node = if to - from <= src.leaf || comp(cb.size(), axis) <= 0.0 || next + 2 > nodes.len() {
            Node::new(&bbox, lo + from, lo + to, kinds, true)
        } else {
            let mid = split_at_median(src.centres, range, axis);
            let (left, right) = (next, next + 1);
            next += 2;
            work.push((left, from, from + mid));
            work.push((right, from + mid, to));
            Node::new(&bbox, at + left, at + right, kinds, false)
        };
        if let Some(slot) = nodes.get_mut(ni) {
            *slot = node;
        }
    }
}

/// The nodes of the tree over `order`, the first its root.
fn nodes_of<T: Triangles + ?Sized, C: Centre>(src: &Source<T, C>, order: &mut [u32], levels: u32) -> Vec<Node> {
    let mut nodes = vec![Node::EMPTY; most_nodes(order.len(), src.leaf, &mut HashMap::new())];
    subtree(src, order, 0, &mut nodes, 0, levels);
    nodes
}

/// The levels of a tree whose halves are split side by side.
fn levels_beside() -> u32 {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(16);
    usize::BITS - threads.leading_zeros() - 1
}

/// A bounding-volume hierarchy over a mesh's triangles: the nearest point of the surface, and
/// the triangles a line can cross.
pub struct TriangleTree {
    /// The mesh's triangles with finite corners, in tree order.
    tris: Corners,
    /// Each one's index in the mesh.
    ids: Vec<u32>,
    /// Each one's kind ([`TriangleTree::over_kinds`]), or none.
    kinds: Vec<u8>,
    nodes: Vec<Node>,
}

/// Where a [`TriangleTree`]'s triangles' corners are read from.
enum Corners {
    /// Its own copy, in tree order.
    Own(Vec<[Vec3; 3]>),
    /// The mesh it was built over, shared ([`TriangleTree::over`]): each triangle by its index
    /// in the mesh.
    Shared(std::sync::Arc<Mesh>),
}

/// A node of a [`TriangleTree`], 36 bytes: its box in single precision, each side rounded
/// outward so it still holds every triangle (in double the nodes of a model meshed in 55 million
/// triangles were 2.4 GB).
#[derive(Clone, Copy)]
struct Node {
    min: [f32; 3],
    max: [f32; 3],
    /// A leaf holds `tris[a..b]`; an inner node has the children `a` and `b`.
    a: u32,
    b: u32,
    /// The kinds its triangles are of, a bit each, and [`LEAF_BIT`] on a leaf.
    kinds: u32,
}

/// `x` in single precision, no greater.
fn down(x: f64) -> f32 {
    let f = x as f32;
    if f64::from(f) > x { f.next_down() } else { f }
}

/// `x` in single precision, no less.
fn up(x: f64) -> f32 {
    let f = x as f32;
    if f64::from(f) < x { f.next_up() } else { f }
}

impl Node {
    const EMPTY: Node = Node { min: [f32::INFINITY; 3], max: [f32::NEG_INFINITY; 3], a: 0, b: 0, kinds: LEAF_BIT };

    fn new(bbox: &Aabb3, a: usize, b: usize, kinds: u32, leaf: bool) -> Node {
        Node {
            min: [down(bbox.min.x), down(bbox.min.y), down(bbox.min.z)],
            max: [up(bbox.max.x), up(bbox.max.y), up(bbox.max.z)],
            a: a as u32,
            b: b as u32,
            kinds: (kinds & ALL_KINDS) | if leaf { LEAF_BIT } else { 0 },
        }
    }

    fn leaf(&self) -> bool {
        self.kinds & LEAF_BIT != 0
    }

    fn bbox(&self) -> Aabb3 {
        let v = |c: [f32; 3]| Vec3::new(f64::from(c[0]), f64::from(c[1]), f64::from(c[2]));
        Aabb3 { min: v(self.min), max: v(self.max) }
    }

    /// Squared distance from `p` to the node's box (0 inside it).
    fn dist2(&self, p: Vec3) -> f64 {
        let along = |k: usize, x: f64| (f64::from(self.min[k]) - x).max(x - f64::from(self.max[k])).max(0.0);
        let (x, y, z) = (along(0, p.x), along(1, p.y), along(2, p.z));
        x * x + y * y + z * z
    }
}

impl TriangleTree {
    pub fn new(mesh: &Mesh) -> TriangleTree {
        TriangleTree::of(&mesh.positions, &mesh.triangles)
    }

    /// [`TriangleTree::new`] of triangles over `positions`, without a mesh made to hold them. A
    /// large mesh's halves are split side by side, a few levels down: the same tree as split one
    /// after the other (a scan of 28 million triangles took 14 s on one thread).
    pub fn of(positions: &[Vec3], triangles: &[[u32; 3]]) -> TriangleTree {
        TriangleTree::of_split(positions, triangles, levels_beside())
    }

    /// [`TriangleTree::of`], its halves split side by side for `levels` levels.
    fn of_split(positions: &[Vec3], triangles: &[[u32; 3]], levels: u32) -> TriangleTree {
        let mut tris = Vec::with_capacity(triangles.len());
        let mut ids = Vec::with_capacity(triangles.len());
        let tri = |t: &[u32; 3]| Some([*positions.get(t[0] as usize)?, *positions.get(t[1] as usize)?, *positions.get(t[2] as usize)?]);
        for (i, t) in triangles.iter().enumerate() {
            if let (Some(tri), Ok(i)) = (tri(t), u32::try_from(i))
                && tri.iter().all(|p| p.is_finite())
            {
                tris.push(tri);
                ids.push(i);
            }
        }
        let centres: Vec<Vec3> = tris.iter().map(|t| (t[0] + t[1] + t[2]) / 3.0).collect();
        let mut order: Vec<u32> = (0..u32::try_from(tris.len()).unwrap_or(u32::MAX)).collect();
        let nodes = nodes_of(&Source { tris: tris.as_slice(), centres: &centres, kinds: &[], leaf: LEAF }, &mut order, levels);
        drop(centres);
        let tris_in_order = order.iter().filter_map(|&i| tris.get(i as usize).copied()).collect();
        let ids_in_order = order.iter().filter_map(|&i| ids.get(i as usize).copied()).collect();
        TriangleTree { tris: Corners::Own(tris_in_order), ids: ids_in_order, kinds: Vec::new(), nodes }
    }

    /// [`TriangleTree::of`] `mesh`'s triangles, reading their corners from `mesh` itself rather
    /// than a copy of its own: a scan's copy was 72 bytes a triangle (2 GB for 28 million), held
    /// as long as the tree. The same tree, found the same way.
    pub fn over(mesh: std::sync::Arc<Mesh>) -> TriangleTree {
        let all = 0..u32::try_from(mesh.triangle_count()).unwrap_or(u32::MAX);
        TriangleTree::shared(mesh, all, &[])
    }

    /// [`TriangleTree::over`] the triangles `which` of `mesh` alone (their indices in it, which
    /// [`Self::nearest`] gives back): the tree [`TriangleTree::of`] makes of those triangles in
    /// that order, without a copy of them.
    pub fn over_some(mesh: std::sync::Arc<Mesh>, which: &[u32]) -> TriangleTree {
        TriangleTree::shared(mesh, which.iter().copied(), &[])
    }

    /// [`TriangleTree::over`] `mesh`, each triangle of the kind `kinds` gives it by its index in
    /// the mesh (below [`KINDS`]; any other, or none given, is of no kind): one tree in which
    /// [`Self::nearest_of`] finds the nearest triangle of some kinds, as a tree of those alone
    /// would, each node knowing which kinds lie under it.
    pub fn over_kinds(mesh: std::sync::Arc<Mesh>, kinds: &[u8]) -> TriangleTree {
        let all = 0..u32::try_from(mesh.triangle_count()).unwrap_or(u32::MAX);
        let none = [KINDS];
        TriangleTree::shared(mesh, all, if kinds.is_empty() { &none } else { kinds })
    }

    /// The tree over the triangles `which` of `mesh`, built reading their corners from the mesh:
    /// no copy of them is made even while it is built (a copy in the mesh's order and one in the
    /// tree's were 144 bytes a triangle). `kinds` is each triangle's kind by its index in the
    /// mesh, empty for a tree not sorted into kinds.
    fn shared(mesh: std::sync::Arc<Mesh>, which: impl Iterator<Item = u32>, kinds: &[u8]) -> TriangleTree {
        let (mut ids, mut centres, mut kind) = (Vec::new(), Vec::new(), Vec::new());
        for i in which {
            if let Some(t) = mesh.triangle_indices().get(i as usize).and_then(|t| mesh.tri(t))
                && t.iter().all(|p| p.is_finite())
            {
                ids.push(i);
                centres.push((t[0] + t[1] + t[2]) / 3.0);
                if !kinds.is_empty() {
                    kind.push(kinds.get(i as usize).copied().filter(|&k| k < KINDS).unwrap_or(KINDS));
                }
            }
        }
        let mut order: Vec<u32> = (0..u32::try_from(ids.len()).unwrap_or(u32::MAX)).collect();
        let src = Source { tris: &Picked { mesh: &mesh, ids: &ids }, centres: &centres, kinds: &kind, leaf: LEAF };
        let nodes = nodes_of(&src, &mut order, levels_beside());
        drop(centres);
        let ids_in_order = order.iter().filter_map(|&i| ids.get(i as usize).copied()).collect();
        let kinds_in_order = if kind.is_empty() { Vec::new() } else { order.iter().filter_map(|&i| kind.get(i as usize).copied()).collect() };
        TriangleTree { tris: Corners::Shared(mesh), ids: ids_in_order, kinds: kinds_in_order, nodes }
    }

    /// The tree over `mesh`'s triangles that serves rays alone ([`Self::first_along`]) and is small
    /// for it: 5 to 6 bytes a triangle, 150 MB for a scan of 28 million (112 MB of it the triangles'
    /// order), where [`Self::over`]'s is 716 MB. While it is built it takes 12 bytes a triangle more
    /// (336 MB). `None` when there is no memory for it, or more triangles than a `u32` numbers.
    pub(crate) fn for_rays(mesh: std::sync::Arc<Mesh>) -> Option<TriangleTree> {
        let count = u32::try_from(mesh.triangle_count()).ok()?;
        let (mut centres, mut order) = (Vec::<[f32; 3]>::new(), Vec::<u32>::new());
        centres.try_reserve_exact(mesh.triangle_count()).ok()?;
        order.try_reserve_exact(mesh.triangle_count()).ok()?;
        for i in 0..count {
            // No ray hits a triangle without finite corners ([`RayFrame::hit`]).
            let corners = mesh.corners(i as usize).filter(|t| t.iter().all(|p| p.is_finite()));
            if corners.is_some() {
                order.push(i);
            }
            centres.push(corners.map_or([0.0; 3], |[a, b, c]| ((a + b + c) / 3.0).to_f32()));
        }
        let most = most_nodes(order.len(), RAY_LEAF, &mut HashMap::new());
        let mut nodes = Vec::new();
        nodes.try_reserve_exact(most).ok()?;
        nodes.resize(most, Node::EMPTY);
        let src = Source { tris: &*mesh, centres: &centres, kinds: &[], leaf: RAY_LEAF };
        subtree(&src, &mut order, 0, &mut nodes, 0, levels_beside());
        Some(TriangleTree { tris: Corners::Shared(mesh), ids: order, kinds: Vec::new(), nodes })
    }

    /// Where the ray from `o` along `dir` first meets a triangle, and the triangle's index in the
    /// mesh: what [`crate::MeshGeom::raycast`] finds trying every triangle, the distance the same
    /// to the bit and of triangles exactly as near the first in the mesh. The boxes nearer along
    /// the ray are looked in first; one is left out only where no triangle in it can be hit
    /// ([`RayFrame::reach`]), or none as near as the nearest hit so far.
    pub(crate) fn first_along(&self, o: Vec3, dir: Vec3) -> Option<(f64, usize)> {
        self.first_along_counted(o, dir, &mut 0)
    }

    /// [`Self::first_along`], the triangles it tries added to `tried`.
    fn first_along_counted(&self, o: Vec3, dir: Vec3, tried: &mut usize) -> Option<(f64, usize)> {
        let frame = RayFrame::new(o, dir).filter(|_| o.is_finite() && dir.is_finite())?;
        let reach = |i: u32| self.nodes.get(i as usize).and_then(|n| frame.reach(n.min.map(f64::from), n.max.map(f64::from)));
        let mut best: Option<(f64, u32)> = None;
        let mut stack = vec![(0, reach(0)?)];
        while let Some((i, from)) = stack.pop() {
            let Some(node) = self.nodes.get(i as usize).filter(|_| best.is_none_or(|(t, _)| from <= t)) else { continue };
            if node.leaf() {
                *tried += (node.b - node.a) as usize;
                for k in node.a..node.b {
                    if let (Some(corners), Some(&id)) = (self.tri(k as usize), self.ids.get(k as usize))
                        && let Some(t) = frame.hit(corners)
                        && best.is_none_or(|(least, first)| t < least || (t == least && id < first))
                    {
                        best = Some((t, id));
                    }
                }
                continue;
            }
            let mut halves = [(node.a, reach(node.a)), (node.b, reach(node.b))];
            // The nearer half is looked in first (pushed last).
            if let [(_, Some(a)), (_, Some(b))] = halves
                && a <= b
            {
                halves.swap(0, 1);
            }
            stack.extend(halves.into_iter().filter_map(|(i, from)| Some((i, from?))));
        }
        best.map(|(t, i)| (t, i as usize))
    }

    /// The corners of the triangle at place `k` in the tree.
    fn tri(&self, k: usize) -> Option<[Vec3; 3]> {
        match &self.tris {
            Corners::Own(tris) => tris.get(k).copied(),
            Corners::Shared(mesh) => mesh.tri(mesh.triangle_indices().get(*self.ids.get(k)? as usize)?),
        }
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// The distance from `p` to the nearest point of the surface, and the index in the mesh of
    /// the triangle it lies on (`None` for an empty mesh or a point that isn't finite). Of
    /// triangles exactly as near (a point over an edge is as far from the faces on both sides of
    /// it), the first in the mesh: the same answer however the tree was built.
    pub fn nearest(&self, p: Vec3) -> Option<(f64, u32)> {
        self.search(p, ANY, f64::INFINITY, &mut |_, _| true).map(|(d2, i)| (d2.sqrt(), i))
    }

    /// [`Self::nearest`] among the triangles of the kinds in `kinds` (a bit each) that come within
    /// `reach` of `p`: what a tree over those triangles alone finds ([`Self::over_kinds`]).
    pub fn nearest_of(&self, p: Vec3, kinds: u32, reach: f64) -> Option<(f64, u32)> {
        if !(reach >= 0.0) {
            return None;
        }
        // Just past the reach squared, so a triangle exactly at it is not lost to rounding.
        let limit2 = reach * reach * (1.0 + 1e-12);
        self.search(p, kinds & ALL_KINDS, limit2, &mut |_, _| true).map(|(d2, i)| (d2.sqrt(), i)).filter(|(d, _)| *d <= reach)
    }

    /// [`Self::nearest`] among triangles within `reach` of `p` for which `keep(id, corners)` is true.
    pub fn nearest_within_matching(&self, p: Vec3, reach: f64, mut keep: impl FnMut(u32, [Vec3; 3]) -> bool) -> Option<(f64, u32)> {
        if !(reach >= 0.0) {
            return None;
        }
        let limit2 = if reach.is_finite() { reach * reach * (1.0 + 1e-12) } else { f64::INFINITY };
        self.search(p, ANY, limit2, &mut keep).map(|(d2, i)| (cad_geom::det::sqrt(d2), i)).filter(|(d, _)| *d <= reach)
    }

    /// The nearest triangle of the kinds `want` no farther than `limit2` (squared): its squared
    /// distance and its index in the mesh, of those exactly as near the first in the mesh.
    fn search(&self, p: Vec3, want: u32, limit2: f64, keep: &mut impl FnMut(u32, [Vec3; 3]) -> bool) -> Option<(f64, u32)> {
        if !p.is_finite() || self.ids.is_empty() {
            return None;
        }
        let wanted = |kinds: u32| want == ANY || kinds & want != 0;
        let (mut best2, mut hit): (f64, Option<u32>) = (limit2, None);
        let mut stack: Vec<u32> = Vec::with_capacity(64);
        stack.push(0);
        while let Some(ni) = stack.pop() {
            let Some(node) = self.nodes.get(ni as usize) else { continue };
            if !wanted(node.kinds) || node.dist2(p) > best2 {
                continue;
            }
            if node.leaf() {
                for k in node.a..node.b {
                    if want != ANY && !self.kinds.get(k as usize).is_none_or(|&kind| kind < KINDS && want & (1 << kind) != 0) {
                        continue;
                    }
                    let Some([a, b, c]) = self.tri(k as usize) else { continue };
                    let Some(&id) = self.ids.get(k as usize) else { continue };
                    if !keep(id, [a, b, c]) {
                        continue;
                    }
                    let d2 = (closest_on_triangle(p, a, b, c) - p).len2();
                    if d2 < best2 || (d2 == best2 && hit.is_none_or(|h| id < h)) {
                        best2 = d2;
                        hit = Some(id);
                    }
                }
                continue;
            }
            let d = |i: u32| self.nodes.get(i as usize).filter(|n| wanted(n.kinds)).map_or(f64::INFINITY, |n| n.dist2(p));
            let (da, db) = (d(node.a), d(node.b));
            // The nearer child is searched first (pushed last).
            let (near, far, dn, df) = if da <= db { (node.a, node.b, da, db) } else { (node.b, node.a, db, da) };
            if df <= best2 {
                stack.push(far);
            }
            if dn <= best2 {
                stack.push(near);
            }
        }
        hit.map(|i| (best2, i))
    }

    /// Whether `near` says yes of any triangle whose box comes within `radius` of `p`: the
    /// triangles are offered nearest box first and the search stops at the first yes, never
    /// looking in a box clearly farther off than `radius`. With `near` asking whether a triangle
    /// itself comes within `radius`, this is what [`Self::nearest`] says with its distance held to
    /// `radius`, found sooner (a reduction held to a scan asks it millions of times, of points
    /// that mostly are within, where `nearest` goes on to the nearest of all).
    pub fn any_near(&self, p: Vec3, radius: f64, mut near: impl FnMut([Vec3; 3]) -> bool) -> bool {
        if !p.is_finite() || !(radius >= 0.0) || self.ids.is_empty() {
            return false;
        }
        // A box is left out only when it is clearly farther than the radius: a triangle is judged
        // by `near`, never by its box's rounding.
        let limit = radius * radius * (1.0 + 1e-9) + f64::MIN_POSITIVE;
        let mut stack: Vec<u32> = Vec::with_capacity(64);
        stack.push(0);
        while let Some(ni) = stack.pop() {
            let Some(node) = self.nodes.get(ni as usize) else { continue };
            if node.dist2(p) > limit {
                continue;
            }
            if node.leaf() {
                for k in node.a..node.b {
                    let Some(corners) = self.tri(k as usize) else { continue };
                    if near(corners) {
                        return true;
                    }
                }
                continue;
            }
            let d = |i: u32| self.nodes.get(i as usize).map_or(f64::INFINITY, |n| n.dist2(p));
            // The nearer child is searched first (pushed last).
            if d(node.a) <= d(node.b) {
                stack.push(node.b);
                stack.push(node.a);
            } else {
                stack.push(node.a);
                stack.push(node.b);
            }
        }
        false
    }

    /// The index in the mesh of every triangle with a point within `radius` of `p`, added to `out`.
    pub fn within(&self, p: Vec3, radius: f64, out: &mut Vec<u32>) {
        if !p.is_finite() || !(radius >= 0.0) || self.ids.is_empty() {
            return;
        }
        let limit = radius * radius;
        let mut stack: Vec<u32> = vec![0];
        while let Some(ni) = stack.pop() {
            let Some(node) = self.nodes.get(ni as usize) else { continue };
            if node.dist2(p) > limit {
                continue;
            }
            if node.leaf() {
                for k in node.a..node.b {
                    let Some([a, b, c]) = self.tri(k as usize) else { continue };
                    if (closest_on_triangle(p, a, b, c) - p).len2() <= limit
                        && let Some(&id) = self.ids.get(k as usize)
                    {
                        out.push(id);
                    }
                }
            } else {
                stack.push(node.a);
                stack.push(node.b);
            }
        }
    }

    /// Every triangle (by its place in the tree) whose box overlaps `bx` on the two axes other
    /// than `axis`: the triangles a line along `axis` through `bx` can cross.
    fn column(&self, bx: &Aabb3, axis: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack: Vec<u32> = if self.ids.is_empty() { Vec::new() } else { vec![0] };
        while let Some(ni) = stack.pop() {
            let Some(node) = self.nodes.get(ni as usize) else { continue };
            if !boxes_meet(&node.bbox(), bx, axis) {
                continue;
            }
            if node.leaf() {
                out.extend((node.a..node.b).map(|k| k as usize).filter(|&k| self.tri(k).is_some_and(|t| boxes_meet(&box_of(&t), bx, axis))));
            } else {
                stack.push(node.a);
                stack.push(node.b);
            }
        }
        out
    }
}

fn longest_edge(t: &[Vec3; 3]) -> f64 {
    t[0].dist(t[1]).max(t[1].dist(t[2])).max(t[2].dist(t[0]))
}

/// Pieces one triangle is sampled in, at most.
const MAX_PIECES: usize = 1 << 22;

/// About how many pieces [`for_each_sample`] cuts the triangle into.
fn pieces_estimate(t: &[Vec3; 3], h: f64) -> f64 {
    let l = longest_edge(t);
    if !(l > h) {
        return 1.0;
    }
    let area = (t[1] - t[0]).cross(t[2] - t[0]).len() * 0.5;
    (4.0 * area / (h * h)).max(2.0 * l / h).clamp(1.0, MAX_PIECES as f64)
}

/// Calls `f` with every sample point of the triangle and the area it stands for. The triangle is
/// halved across its longest side until every piece's sides are at most `h` long; the centre of
/// each piece stands for the piece, its corners (which find what lies along the edges) for none.
fn for_each_sample(t: &[Vec3; 3], h: f64, stack: &mut Vec<[Vec3; 3]>, mut f: impl FnMut(Vec3, f64)) {
    stack.clear();
    stack.push(*t);
    let mut pieces = 0usize;
    while let Some([a, b, c]) = stack.pop() {
        let (lab, lbc, lca) = (a.dist(b), b.dist(c), c.dist(a));
        let l = lab.max(lbc).max(lca);
        pieces += 1;
        if !(l > h) || pieces + stack.len() >= MAX_PIECES {
            for p in [a, b, c] {
                f(p, 0.0);
            }
            f((a + b + c) / 3.0, (b - a).cross(c - a).len() * 0.5);
            continue;
        }
        // Midpoints are computed from the same two corners on both sides of an inner edge, so
        // the pieces either side share them exactly.
        if lab >= lbc && lab >= lca {
            let m = (a + b) * 0.5;
            stack.push([a, m, c]);
            stack.push([m, b, c]);
        } else if lbc >= lca {
            let m = (b + c) * 0.5;
            stack.push([a, b, m]);
            stack.push([a, m, c]);
        } else {
            let m = (c + a) * 0.5;
            stack.push([a, b, m]);
            stack.push([m, b, c]);
        }
    }
}

/// The spacing at which `mesh` needs about `max` sample points (at least `want`; a mesh whose
/// triangles alone need more gets one piece per triangle).
fn spacing_for(mesh: &Mesh, want: f64, max: usize, stop: Option<Stop>) -> Option<f64> {
    if stopped(stop) {
        return None;
    }
    let tris: Vec<[Vec3; 3]> = mesh.triangles.iter().filter_map(|t| mesh.tri(t)).filter(|t| t.iter().all(|p| p.is_finite())).collect();
    // Every piece is sampled at its centre and its corners, each corner once: a triangulated
    // surface has about half as many corners as triangles, so 1.5 samples a piece.
    let fewest = 1.5 * tris.len() as f64;
    let max = max.max(1) as f64;
    let coarser = |h: f64, total: f64| h * (total / max).sqrt() * 1.02;
    let mut h = if want.is_finite() && want > 0.0 { want } else { 1.0 };
    // A spacing known to need too many, to close in on from above.
    let mut over = None;
    // First from the estimate, cheaply; then from the exact count, which the estimate can be
    // a few times under (long thin triangles, the halving's steps).
    for _ in 0..40 {
        if stopped(stop) {
            return None;
        }
        let total = tris.iter().map(|t| 1.5 * pieces_estimate(t, h)).sum::<f64>();
        if total <= max || total <= fewest * 1.001 {
            break;
        }
        over = Some(h);
        h = coarser(h, total);
    }
    let mut stack = Vec::new();
    let mut count = |h: f64| -> Option<f64> {
        let mut pieces = 0usize;
        for (i, t) in tris.iter().enumerate() {
            if i & 1023 == 0 && stopped(stop) {
                return None;
            }
            for_each_sample(t, h, &mut stack, |_, w| pieces += usize::from(w > 0.0));
        }
        Some(1.5 * pieces as f64)
    };
    let mut total = count(h)?;
    for _ in 0..12 {
        if total <= max || total <= fewest * 1.001 {
            break;
        }
        over = Some(h);
        h = coarser(h, total);
        total = count(h)?;
    }
    // The count falls in steps (each halving doubles a triangle's pieces), so the last step may
    // have gone a step too far: the finest spacing within the budget lies between.
    if let Some(mut lo) = over.filter(|_| total <= max) {
        for _ in 0..10 {
            let mid = (lo * h).sqrt();
            if count(mid)? <= max {
                h = mid;
            } else {
                lo = mid;
            }
        }
    }
    Some(h)
}

/// Triangles one job samples.
const CHUNK: usize = 1024;

/// A sample further than the tolerance from the other surface.
#[derive(Clone, Copy)]
struct Off {
    p: Vec3,
    d: f64,
    w: f64,
    face: u32,
}

#[derive(Default)]
struct Part {
    max: f64,
    at: Vec3,
    sum: f64,
    weight: f64,
    beyond: f64,
    points: usize,
    off: Vec<Off>,
    face_area: HashMap<u32, f64>,
}

/// Runs `job` for every index below `n` through `each` and returns the results in order, or
/// `None` if `stop` fires (skipping any inline fallback for unfinished items).
fn gather<T: Send + Sync>(n: usize, each: Each, stop: Option<Stop>, job: impl Fn(usize) -> Option<T> + Sync) -> Option<Vec<T>> {
    if stopped(stop) {
        return None;
    }
    let slots: Vec<OnceLock<Option<T>>> = (0..n).map(|_| OnceLock::new()).collect();
    each(n, &|i| {
        if stopped(stop) {
            return;
        }
        if let Some(slot) = slots.get(i) {
            let _ = slot.set(job(i));
        }
    });
    if stopped(stop) {
        return None;
    }
    slots.into_iter().enumerate().map(|(i, s)| s.into_inner().unwrap_or_else(|| if stopped(stop) { None } else { job(i) })).collect()
}

/// How far the samples of `from` lie from the surface in `to` (distances capped at `cap`).
fn deviate(from: &Mesh, to: &TriangleTree, h: f64, tol: f64, cap: f64, each: Each, stop: Option<Stop>) -> Option<Part> {
    let n = from.triangles.len();
    let parts = gather(n.div_ceil(CHUNK), each, stop, |k| {
        let mut part = Part::default();
        let mut seen: HashSet<[u64; 3]> = HashSet::new();
        let mut stack = Vec::new();
        for ti in k * CHUNK..((k + 1) * CHUNK).min(n) {
            if (ti & 63) == 0 && stopped(stop) {
                return None;
            }
            let Some(t) = from.triangles.get(ti).and_then(|t| from.tri(t)) else { continue };
            if !t.iter().all(|p| p.is_finite()) {
                continue;
            }
            let face = from.tri_face.get(ti).copied().unwrap_or(0);
            for_each_sample(&t, h, &mut stack, |p, w| {
                // A corner is shared by the pieces around it: measured once.
                if w == 0.0 && !seen.insert([p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]) {
                    return;
                }
                let d = to.nearest(p).map_or(cap, |(d, _)| d.min(cap));
                part.points += 1;
                if w > 0.0 {
                    *part.face_area.entry(face).or_default() += w;
                }
                part.sum += w * d;
                part.weight += w;
                if d > part.max {
                    part.max = d;
                    part.at = p;
                }
                if d > tol {
                    part.beyond += w;
                    part.off.push(Off { p, d, w, face });
                }
            });
        }
        Some(part)
    })?;
    let mut all = Part::default();
    for p in parts {
        if p.max > all.max {
            all.max = p.max;
            all.at = p.at;
        }
        all.sum += p.sum;
        all.weight += p.weight;
        all.beyond += p.beyond;
        all.points += p.points;
        all.off.extend(p.off);
        for (f, w) in p.face_area {
            *all.face_area.entry(f).or_default() += w;
        }
    }
    Some(all)
}

fn deviation(p: &Part) -> Deviation {
    Deviation {
        max: p.max,
        at: p.at,
        mean: if p.weight > 0.0 { p.sum / p.weight } else { 0.0 },
        beyond_area: p.beyond,
        area: p.weight,
        points: p.points,
    }
}

/// Deviating samples kept for the regions, at most (beyond it, every k-th, standing for k).
const MAX_OFF: usize = 4_000_000;

/// A deviating sample and the side of the material it bounds.
#[derive(Clone, Copy)]
struct Pt {
    off: Off,
    from_a: bool,
    side: Side,
}

/// The deviating samples of `from` with their sides: outside the other mesh, they bound
/// material only `from` has; inside it, material only the other has.
fn sided(mut off: Vec<Off>, other: &Mesh, from_a: bool, each: Each, stop: Option<Stop>) -> Option<Vec<Pt>> {
    if off.len() > MAX_OFF {
        let k = off.len().div_ceil(MAX_OFF);
        off = off.into_iter().step_by(k).map(|o| Off { w: o.w * k as f64, ..o }).collect();
    }
    if off.is_empty() {
        return Some(Vec::new());
    }
    if stopped(stop) {
        return None;
    }
    let inside = other.inside_index();
    let off = &off;
    let parts = gather(off.len().div_ceil(CHUNK), each, stop, |k| {
        if stopped(stop) {
            return None;
        }
        let mut out = Vec::with_capacity(CHUNK.min(off.len().saturating_sub(k * CHUNK)));
        for (idx, o) in off.iter().skip(k * CHUNK).take(CHUNK).enumerate() {
            if idx & 63 == 0 && stopped(stop) {
                return None;
            }
            let within = inside.contains(o.p);
            let side = if within == from_a { Side::OnlyInB } else { Side::OnlyInA };
            out.push(Pt { off: *o, from_a, side });
        }
        Some(out)
    })?;
    Some(parts.into_iter().flatten().collect())
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    for _ in 0..parent.len() {
        let Some(&p) = parent.get(i) else { return i };
        if p == i {
            return i;
        }
        let gp = parent.get(p).copied().unwrap_or(p);
        if let Some(slot) = parent.get_mut(i) {
            *slot = gp;
        }
        i = gp;
    }
    i
}

fn union(parent: &mut [usize], a: usize, b: usize) -> bool {
    let (ra, rb) = (find(parent, a), find(parent, b));
    if ra == rb {
        return false;
    }
    if let Some(slot) = parent.get_mut(ra.max(rb)) {
        *slot = ra.min(rb);
    }
    true
}

/// Groups of samples (indices into `pts`), one side each: samples in the same or neighbouring
/// cells of a grid of `cell` join, and so do groups of one side whose boxes, grown by `cell`,
/// overlap (so that no two regions measure the same material).
fn clusters(pts: &[Pt], cell: f64, stop: Option<Stop>) -> Option<Vec<Vec<usize>>> {
    if stopped(stop) {
        return None;
    }
    let key = |p: Vec3| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64, (p.z / cell).floor() as i64);
    let mut cells: HashMap<(bool, i64, i64, i64), usize> = HashMap::new();
    let mut of_point = Vec::with_capacity(pts.len());
    for (i, pt) in pts.iter().enumerate() {
        if i & 1023 == 0 && stopped(stop) {
            return None;
        }
        let (x, y, z) = key(pt.off.p);
        let next = cells.len();
        of_point.push(*cells.entry((pt.side == Side::OnlyInA, x, y, z)).or_insert(next));
    }
    let mut parent: Vec<usize> = (0..cells.len()).collect();
    for (ci, (&(s, x, y, z), &id)) in cells.iter().enumerate() {
        if ci & 1023 == 0 && stopped(stop) {
            return None;
        }
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(&o) = cells.get(&(s, x + dx, y + dy, z + dz)) {
                        union(&mut parent, id, o);
                    }
                }
            }
        }
    }
    let groups_of = |parent: &mut [usize]| -> Vec<usize> { of_point.iter().map(|&c| find(parent, c)).collect() };
    // Join groups of one side whose grown boxes overlap, until none do (sort and sweep along X).
    for _ in 0..16 {
        if stopped(stop) {
            return None;
        }
        let groups = groups_of(&mut parent);
        let mut boxes: HashMap<usize, (Side, Aabb3)> = HashMap::new();
        for (pt, g) in pts.iter().zip(&groups) {
            boxes.entry(*g).or_insert((pt.side, Aabb3::EMPTY)).1.add(pt.off.p);
        }
        let mut list: Vec<(usize, Side, Aabb3)> = boxes.into_iter().map(|(g, (s, b))| (g, s, b.inflated(cell))).collect();
        list.sort_by(|a, b| a.2.min.x.total_cmp(&b.2.min.x).then(a.0.cmp(&b.0)));
        let mut joined = false;
        for (k, (ga, sa, ba)) in list.iter().enumerate() {
            for (gb, sb, bb) in list.iter().skip(k + 1) {
                if bb.min.x > ba.max.x {
                    break;
                }
                if sa == sb && boxes_meet(ba, bb, 3) {
                    joined |= union(&mut parent, *ga, *gb);
                }
            }
        }
        if !joined {
            break;
        }
    }
    let mut by: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, g) in groups_of(&mut parent).into_iter().enumerate() {
        by.entry(g).or_default().push(i);
    }
    let mut out: Vec<Vec<usize>> = by.into_values().collect();
    out.sort_by_key(|g| g.first().copied().unwrap_or(0));
    Some(out)
}

/// Line and triangle pairs tested for one region, at most; beyond it, its volume is not measured.
const MAX_LINE_WORK: usize = 200_000_000;

/// Where the lines lie in their cells, across the axis (off the middle, so that lines through
/// the edges and corners of a mesh are rare).
const LINE_OFFSET: [f64; 2] = [0.513_72, 0.527_18];

enum VolumeResult {
    Done((f64, Vec3, Aabb3, Lines)),
    OverWork,
    Cancelled,
}

/// The volume of the material only `side`'s mesh has inside `bx`, from lines along the box's
/// shortest axis: `Done`, `OverWork` when that would take too much work, or `Cancelled`.
fn region_volume(trees: [&TriangleTree; 2], bx: &Aabb3, side: Side, max_lines: usize, stop: Option<Stop>) -> VolumeResult {
    let size = bx.size();
    let k = if size.x <= size.y && size.x <= size.z {
        0
    } else if size.y <= size.z {
        1
    } else {
        2
    };
    let (ku, kv) = ((k + 1) % 3, (k + 2) % 3);
    let (eu, ev) = (comp(size, ku), comp(size, kv));
    let max_lines = max_lines.max(1);
    let ds = (eu * ev / max_lines as f64).sqrt();
    let count = |e: f64| if ds > 0.0 && ds.is_finite() { (e / ds).ceil().clamp(1.0, max_lines as f64) as usize } else { 1 };
    let (nu, nv) = (count(eu), count(ev));
    let (du, dv) = (eu / nu as f64, ev / nv as f64);
    let (u0, v0, t0, t1) = (comp(bx.min, ku), comp(bx.min, kv), comp(bx.min, k), comp(bx.max, k));
    let line_u = |i: usize| u0 + (i as f64 + LINE_OFFSET[0]) * du;
    let line_v = |j: usize| v0 + (j as f64 + LINE_OFFSET[1]) * dv;
    // The lines whose positions fall in [lo, hi].
    let span = |lo: f64, hi: f64, origin: f64, step: f64, offset: f64, n: usize| -> Option<(usize, usize)> {
        if !(step > 0.0) {
            return Some((0, 0));
        }
        let a = ((lo - origin) / step - offset).ceil().max(0.0);
        let b = ((hi - origin) / step - offset).floor().min(n as f64 - 1.0);
        (a <= b).then_some((a as usize, b as usize))
    };
    // Where each line crosses each mesh: (line, coordinate along the axis, +1 in / -1 out, mesh).
    let mut hits: Vec<(u32, f64, i8, u8)> = Vec::new();
    let mut work = 0usize;
    for (m, tree) in trees.iter().enumerate() {
        for (idx, ti) in tree.column(bx, k).into_iter().enumerate() {
            if idx & 63 == 0 && stopped(stop) {
                return VolumeResult::Cancelled;
            }
            let Some(t) = tree.tri(ti) else { continue };
            let nk = comp((t[1] - t[0]).cross(t[2] - t[0]), k);
            if nk == 0.0 || !nk.is_finite() {
                continue;
            }
            // Lines run towards +axis: they enter where the outward normal points against them.
            let sign: i8 = if nk < 0.0 { 1 } else { -1 };
            let tb = box_of(&t);
            let (Some((i0, i1)), Some((j0, j1))) = (
                span(comp(tb.min, ku), comp(tb.max, ku), u0, du, LINE_OFFSET[0], nu),
                span(comp(tb.min, kv), comp(tb.max, kv), v0, dv, LINE_OFFSET[1], nv),
            ) else {
                continue;
            };
            work = work.saturating_add((i1 - i0 + 1).saturating_mul(j1 - j0 + 1));
            if work > MAX_LINE_WORK {
                return VolumeResult::OverWork;
            }
            for i in i0..=i1 {
                let pu = line_u(i);
                for j in j0..=j1 {
                    let pv = line_v(j);
                    // Watertight edge tests (Woop, Benthin & Wald, JCGT 2013) in the plane across
                    // the axis: two triangles get exactly opposite values on the edge they share.
                    let at = |p: Vec3| (comp(p, ku) - pu, comp(p, kv) - pv);
                    let ((ax, ay), (bx2, by), (cx, cy)) = (at(t[0]), at(t[1]), at(t[2]));
                    let u = cx * by - cy * bx2;
                    let v = ax * cy - ay * cx;
                    let w = bx2 * ay - by * ax;
                    if (u < 0.0 || v < 0.0 || w < 0.0) && (u > 0.0 || v > 0.0 || w > 0.0) {
                        continue;
                    }
                    let det = u + v + w;
                    if det == 0.0 {
                        continue;
                    }
                    let along = (u * comp(t[0], k) + v * comp(t[1], k) + w * comp(t[2], k)) / det;
                    if let (true, Ok(line)) = (along.is_finite(), u32::try_from(i * nv + j)) {
                        hits.push((line, along, sign, m as u8));
                    }
                }
            }
        }
    }
    hits.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let wanted = |w: [i32; 2]| match side {
        Side::OnlyInA => w[0] > 0 && w[1] <= 0,
        Side::OnlyInB => w[1] > 0 && w[0] <= 0,
    };
    let (mut length, mut moment, mut found, mut skipped) = (0.0, Vec3::ZERO, Aabb3::EMPTY, 0);
    let mut pieces: Vec<(f64, f64)> = Vec::new();
    let mut rest = hits.as_slice();
    let mut line_steps = 0usize;
    while let Some(first) = rest.first() {
        if line_steps & 255 == 0 && stopped(stop) {
            return VolumeResult::Cancelled;
        }
        line_steps += 1;
        let line = first.0;
        let (this, after) = rest.split_at(rest.iter().take_while(|h| h.0 == line).count());
        rest = after;
        let (pu, pv) = (line_u(line as usize / nv), line_v(line as usize % nv));
        let (mut w, mut last) = ([0i32; 2], [None::<(f64, i8)>; 2]);
        let mut prev = f64::NEG_INFINITY;
        pieces.clear();
        for &(_, along, sign, m) in this {
            let m = usize::from(m.min(1));
            // A line through an edge or corner shared by several triangles crosses there once.
            let eps = 1e-9 * (1.0 + along.abs());
            if last.get(m).copied().flatten().is_some_and(|(t, s)| s == sign && (along - t).abs() <= eps) {
                continue;
            }
            if wanted(w) {
                let (s0, s1) = (prev.max(t0), along.min(t1));
                // Where the two surfaces meet, rounding leaves pieces of no length between them.
                if s1 - s0 > 1e-9 * (1.0 + s1.abs()) {
                    pieces.push((s0, s1));
                }
            }
            if let Some(x) = w.get_mut(m) {
                *x += i32::from(sign);
            }
            if let Some(x) = last.get_mut(m) {
                *x = Some((along, sign));
            }
            prev = along;
        }
        // A line that leaves a mesh more or less often than it enters passed through a gap.
        if w != [0, 0] {
            skipped += 1;
            continue;
        }
        for &(s0, s1) in &pieces {
            let l = s1 - s0;
            length += l;
            moment += from_axes(k, pu, pv, (s0 + s1) * 0.5) * l;
            found.add(from_axes(k, pu - du * 0.5, pv - dv * 0.5, s0));
            found.add(from_axes(k, pu + du * 0.5, pv + dv * 0.5, s1));
        }
    }
    let centre = if length > 0.0 { moment / length } else { bx.center() };
    VolumeResult::Done((length * du * dv, centre, found, Lines { axis: k, spacing: [du, dv], count: nu * nv, skipped }))
}

/// Compare the closed meshes `a` and `b` (in one frame): see the module documentation.
pub fn compare(a: &Mesh, b: &Mesh, o: &CompareOptions, each: Each) -> Comparison {
    compare_inner(a, b, o, each, None).unwrap_or_default()
}

/// Like [`compare`], stopping early and returning `None` once `stop()` turns true.
pub fn compare_until(a: &Mesh, b: &Mesh, o: &CompareOptions, each: Each, stop: Stop) -> Option<Comparison> {
    compare_inner(a, b, o, each, Some(stop))
}

fn compare_inner(a: &Mesh, b: &Mesh, o: &CompareOptions, each: Each, stop: Option<Stop>) -> Option<Comparison> {
    let tol = if o.tolerance.is_finite() { o.tolerance.max(0.0) } else { 0.01 };
    let max_points = o.max_points.max(1);
    let h = spacing_for(a, o.spacing, max_points, stop)?.max(spacing_for(b, o.spacing, max_points, stop)?);
    let cap = a.bounds().union(&b.bounds()).diagonal().max(1.0);
    let Ok([ta, tb]) = <[TriangleTree; 2]>::try_from(gather(2, each, stop, |i| Some(TriangleTree::new(if i == 0 { a } else { b })))?) else {
        return Some(Comparison::default());
    };
    let mut pa = deviate(a, &tb, h, tol, cap, each, stop)?;
    let mut pb = deviate(b, &ta, h, tol, cap, each, stop)?;
    let (a_to_b, b_to_a) = (deviation(&pa), deviation(&pb));
    let face_area = [std::mem::take(&mut pa.face_area), std::mem::take(&mut pb.face_area)];
    let mut pts = sided(pa.off, b, true, each, stop)?;
    pts.extend(sided(pb.off, a, false, each, stop)?);
    // Samples on one surface are at most `h` apart, and the two surfaces at a region's rim come
    // within the tolerance of each other: cells of that size keep a region together.
    let cell = h.max(3.0 * tol).max(1e-6);
    struct Found {
        side: Side,
        area: [f64; 2],
        bbox: Aabb3,
        max: f64,
        at: Vec3,
        faces: [Vec<(u32, f64)>; 2],
        weight: f64,
    }
    let mut found: Vec<Found> = clusters(&pts, cell, stop)?
        .iter()
        .filter_map(|g| {
            let first = pts.get(*g.first()?)?;
            let mut f = Found {
                side: first.side,
                area: [0.0; 2],
                bbox: Aabb3::EMPTY,
                max: 0.0,
                at: first.off.p,
                faces: [Vec::new(), Vec::new()],
                weight: 0.0,
            };
            let mut faces: [HashMap<u32, f64>; 2] = Default::default();
            for pt in g.iter().filter_map(|&i| pts.get(i)) {
                let m = usize::from(!pt.from_a);
                if let Some(x) = f.area.get_mut(m) {
                    *x += pt.off.w;
                }
                if let Some(x) = faces.get_mut(m) {
                    *x.entry(pt.off.face).or_default() += pt.off.w;
                }
                f.bbox.add(pt.off.p);
                f.weight += pt.off.w * pt.off.d;
                if pt.off.d > f.max {
                    f.max = pt.off.d;
                    f.at = pt.off.p;
                }
            }
            for (to, from) in f.faces.iter_mut().zip(faces) {
                *to = from.into_iter().collect();
                to.sort_unstable_by_key(|x| x.0);
            }
            Some(f)
        })
        .collect();
    // Which to measure: largest first by the volume the surfaces suggest (area × distance).
    found.sort_by(|x, y| y.weight.total_cmp(&x.weight).then(y.max.total_cmp(&x.max)));
    let unlisted = found.len().saturating_sub(o.max_regions);
    found.truncate(o.max_regions);
    let measured = gather(found.len(), each, stop, |i| {
        let res = match found.get(i) {
            Some(f) => region_volume([&ta, &tb], &f.bbox.inflated(cell), f.side, o.max_lines, stop),
            None => VolumeResult::OverWork,
        };
        match res {
            VolumeResult::Cancelled => None,
            VolumeResult::OverWork => Some(None),
            VolumeResult::Done(v) => Some(Some(v)),
        }
    })?;
    let mut regions: Vec<Region> = found
        .into_iter()
        .zip(measured)
        .map(|(f, m)| {
            let (volume, center, bbox, lines) = match m {
                Some((v, c, b, l)) if v > 0.0 => (v, c, b, l),
                Some((v, _, _, l)) => (v, f.bbox.center(), f.bbox, l),
                None => (f64::NAN, f.bbox.center(), f.bbox, Lines::default()),
            };
            let [faces_a, faces_b] = f.faces;
            Region {
                side: f.side,
                volume,
                center,
                bbox,
                area_a: f.area[0],
                area_b: f.area[1],
                max_deviation: f.max,
                at: f.at,
                faces_a,
                faces_b,
                lines,
            }
        })
        .collect();
    let key = |r: &Region| if r.volume.is_finite() { r.volume } else { -1.0 };
    regions.sort_by(|x, y| key(y).total_cmp(&key(x)).then(y.max_deviation.total_cmp(&x.max_deviation)));
    Some(Comparison { a_to_b, b_to_a, regions, unlisted, spacing: h, face_area })
}

#[cfg(test)]
#[path = "compare_tests.rs"]
mod tests;
