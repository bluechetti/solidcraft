//! Why a scan is off its model, read face by face of the model: whether the model's face is in
//! the wrong place or of the wrong size, or the scan there is off every face of that kind.
//!
//! A model says what the designer meant: a bore is a cylinder, a seat is a plane. The scan of the
//! real part is off it for two reasons that ask for different things. Where a plane, cylinder,
//! cone, sphere or torus of the model's own kind, placed and sized freely, holds the scan, the
//! model is wrong there and a number in it mends it. Where even the best of that kind does not,
//! the part itself is off that shape (a barrel out of round, a flange bowed) or the model has the
//! wrong kind of face there (a feature it lacks), and no number of the face mends it. The share
//! within the tolerance alone tells neither from the other.
//!
//! Two more causes are told apart, since neither is the part's form nor a number of the face. A
//! face with too little of the scan on it to settle a shape of its kind is `weak`: nothing is
//! read from it either way. And a small raised or sunk patch with a step round it on a face that
//! otherwise fits (cast lettering, a mark, a seam) is `detail`: a feature the model lacks, not
//! the part out of shape.
//!
//! The split is a reading: it changes no verdict.

use cad_geom::det::DetMath as _;
use std::collections::BTreeMap;

use solidcore_record::Vec3;
use solidcraft_geom::Vec3Geom as _;

use crate::Scan;
use crate::deviation::{NO_FACE, point_areas};
use crate::fit::{self, Shape};

/// How many of a face's scan points its best shape is fitted to (an even sample of more).
const FIT_POINTS: usize = 4000;

/// A face with fewer scan triangles wholly on it than this is not fitted at all (the fit itself
/// needs them); whether a fitted face is settled enough to read is [`FaceRead::weak`].
const LEAST_TRIANGLES: usize = 8;

/// How many of a face's scan points its fit's sureness is worked out on (an even sample of more).
const SURE_POINTS: usize = 400;

/// Fused scan points are not independent readings: one reading is taken per patch this many of
/// the scan's edge lengths across.
const PATCH_EDGES: f64 = 3.0;

/// A patch higher than this many tolerances above its face is not detail: a boss or a pad the
/// model lacks. A proposal until measured on more lettering.
const DETAIL_HEIGHTS: f64 = 6.0;

/// A patch of detail has a step round it: across its edge the scan rises at least this steeply
/// (height over distance, the median of the scan edges that cross). A bow or a lobe rises a
/// hundredth of it.
const DETAIL_STEP: f64 = 0.25;

/// At least this share of the scan edges leaving a patch of detail end on its own face where
/// the face fits: the patch stands on the face, not at its edge.
const DETAIL_BOUND: f64 = 0.8;

/// A patch of detail is at most this share of the scan on its face, and at least this many scan
/// points.
const DETAIL_SHARE: f64 = 0.25;
const DETAIL_POINTS: usize = 4;

/// At least this share of a patch of detail lies within the tolerance of its top: a plateau.
const DETAIL_FLAT: f64 = 0.5;

/// The scan's surface by why it is or is not on the model, as shares of its area that add up to 1
/// (each point a third of its triangles', as [`crate::deviation::shares`] counts).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Split {
    /// Within the tolerance of the model.
    pub within: f64,
    /// Beyond the tolerance of the model, within it of the best shape of the model face's own
    /// kind: the model's face is in the wrong place or of the wrong size.
    pub model_off: f64,
    /// Beyond the tolerance of the model, yet on the model face's own surface carried past its
    /// edge: the face ends short there (a hole, a cut or a neighbour the part does not have).
    pub extent_off: f64,
    /// Beyond the tolerance of even that best shape, by no more than `far`: the part is off the
    /// shape there, or the model's face is of the wrong kind.
    pub shape_off: f64,
    /// Farther than `far` from that best shape: a feature the model lacks, or another shape.
    pub shape_far_off: f64,
    /// Beyond the tolerance of that best shape in a small patch with a step round it, on a face
    /// that otherwise fits: lettering, a mark, a seam. A feature the model lacks, not the part's
    /// form.
    pub detail: f64,
    /// Beyond the tolerance on a model face with a shape, but too little of the scan on it to
    /// settle one ([`FaceRead::weak`]).
    pub weak: f64,
    /// Beyond the tolerance on a model face no shape is read for: a spline, a swept or revolved
    /// face.
    pub unread: f64,
    /// Too far from the model to measure.
    pub unmatched: f64,
}

/// A model face that is in the wrong place or of the wrong size, and the shape that holds the
/// scan there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceOff {
    pub face: u32,
    /// The model's face, and the best shape of its kind on the scan.
    pub model: Shape,
    pub best: Shape,
    /// The scan's area (mm²) on this face beyond the tolerance of the model and within it of
    /// `best`.
    pub area: f64,
    /// The farthest such point from the model, and how far (mm, outside the model positive).
    pub at: Vec3,
    pub off: f64,
    /// How the scan on the face reads against `best`.
    pub read: FaceRead,
}

/// What the scan on one model face is worth as a reading of a shape of the face's kind.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaceRead {
    /// The scan's area (mm²) wholly on the face.
    pub area: f64,
    /// How many independent readings that is: the area over a patch [`PATCH_EDGES`] scan edges
    /// across.
    pub readings: f64,
    /// The scan's root-mean-square distance (mm) from the best shape, of what lies within `far`
    /// of it: the part's form and the scan's noise together.
    pub rms: f64,
    /// The scan's noise there (mm, one standard deviation): what neighbouring points differ by
    /// about the best shape. The part's form is `rms` with this taken off in quadrature.
    pub noise: f64,
    /// How far (mm) the best shape may be off where the scan is, at the worst place, one
    /// standard deviation: the fit's covariance carried onto the surface. (Not how unsure each
    /// number of the shape is: a short arc's radius and centre trade against each other, and a
    /// drafted wall's apex lies metres away, with the surface there settled all the same. By
    /// each freedom's own variance every cone of a cast bracket was weak, 2026-12-09.)
    pub unsure: f64,
    /// Too little to read: fewer readings than the shape has freedoms and one (`few`), a fit
    /// whose freedoms the scan there does not tell apart, or `unsure` above half the tolerance.
    pub weak: bool,
    pub few: bool,
}

/// A patch of detail: scan raised above or sunk below a model face that otherwise fits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    pub face: u32,
    /// The scan's area (mm²) in the patch, and how many scan points.
    pub area: f64,
    pub points: usize,
    /// Its top (the bottom of a sunk one), and how far that is from the face's best shape (mm,
    /// outside positive).
    pub at: Vec3,
    pub height: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub split: Split,
    /// The faces with any area in [`Split::model_off`], the largest area first.
    pub faces: Vec<FaceOff>,
    /// The patches of detail, the largest area first.
    pub details: Vec<Detail>,
    /// How many of the model's faces with a shape the scan read, and how many of them weakly.
    pub read_faces: usize,
    pub weak_faces: usize,
    /// The weak faces by the kind of their shape, the largest share of the scan first.
    pub weak_kinds: Vec<WeakKind>,
}

/// The weak faces of one kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeakKind {
    pub kind: fit::Kind,
    /// How many, and how many of them for too few readings (the rest: a freedom too unsure).
    pub faces: usize,
    pub few: usize,
    /// The share of the scan beyond the tolerance on them.
    pub share: f64,
    /// The median `unsure` (mm) of those not `few`.
    pub unsure: f64,
}

/// The reading of `scan` against its model: `values` each point's distance from the model and
/// `faces` the model face it is nearest (both as [`crate::deviation::measure_on_faces`] gives
/// them), `shapes` the model's faces that are a plane, cylinder, cone, sphere or torus.
pub fn read(scan: &Scan, values: &[f32], faces: &[u32], shapes: &BTreeMap<u32, Shape>, tolerance: f64, far: f64) -> Form {
    let n = scan.positions.len().min(values.len()).min(faces.len());
    let area = point_areas(scan.positions, scan.triangles, n);
    let value = |i: usize| values.get(i).copied().map(f64::from).filter(|v| v.is_finite());
    // The scan's triangles wholly on one face, measured at every corner.
    let mut on: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (t, tri) in scan.triangles.iter().enumerate() {
        let [a, b, c] = tri.map(|i| i as usize);
        let Some(&face) = faces.get(a).filter(|f| **f != NO_FACE && shapes.contains_key(f)) else { continue };
        if faces.get(b) == Some(&face) && faces.get(c) == Some(&face) && [a, b, c].iter().all(|&i| i < n && value(i).is_some()) {
            on.entry(face).or_default().push(t);
        }
    }
    let best: BTreeMap<u32, (Shape, FaceRead)> = on
        .iter()
        .filter(|(_, region)| region.len() >= LEAST_TRIANGLES)
        .filter_map(|(face, region)| {
            let shape = best_shape(scan, region, shapes.get(face)?, &area, tolerance, far);
            Some((*face, (shape, sureness(scan, region, &shape, tolerance, far))))
        })
        .collect();
    let read_faces = best.len();
    let weak_faces = best.values().filter(|(_, read)| read.weak).count();
    // Each point's distance from its face's best shape, where that is settled.
    let from_best: Vec<Option<f64>> = (0..n)
        .map(|i| best.get(&faces[i]).filter(|(_, read)| !read.weak).map(|(shape, _)| shape.distance(scan.positions[i])).filter(|d| d.is_finite()))
        .collect();
    // What would be read as off the shape: beyond the tolerance of the model, of its surface
    // carried on, and of the best shape.
    let off_shape = |i: usize| -> Option<f64> {
        let v = value(i)?;
        let d = from_best[i]?;
        let model = shapes.get(&faces[i])?;
        (v.abs() > tolerance && d.abs() > tolerance && model.distance(scan.positions[i]).abs() > tolerance).then_some(d)
    };
    let (in_detail, details) = details(scan, n, faces, &area, &from_best, &off_shape, &best, tolerance);
    let mut split = Split::default();
    let mut weak_area: BTreeMap<fit::Kind, f64> = BTreeMap::new();
    let mut off: BTreeMap<u32, FaceOff> = BTreeMap::new();
    for i in 0..n {
        let a = area[i];
        let Some(v) = value(i) else {
            split.unmatched += a;
            continue;
        };
        if v.abs() <= tolerance {
            split.within += a;
            continue;
        }
        let face = faces[i];
        let Some(model) = shapes.get(&face) else {
            split.unread += a;
            continue;
        };
        let Some((shape, read)) = best.get(&face).filter(|(_, read)| !read.weak) else {
            split.weak += a;
            *weak_area.entry(model.kind()).or_insert(0.0) += a;
            continue;
        };
        let d = shape.distance(scan.positions[i]).abs();
        if model.distance(scan.positions[i]).abs() <= tolerance {
            split.extent_off += a;
        } else if d <= tolerance {
            split.model_off += a;
            let entry =
                off.entry(face).or_insert(FaceOff { face, model: *model, best: *shape, area: 0.0, at: scan.positions[i], off: v, read: *read });
            entry.area += a;
            if v.abs() > entry.off.abs() {
                (entry.at, entry.off) = (scan.positions[i], v);
            }
        } else if in_detail[i] {
            split.detail += a;
        } else if d <= far {
            split.shape_off += a;
        } else {
            split.shape_far_off += a;
        }
    }
    let all: f64 = area.iter().sum();
    if all > 0.0 {
        for share in [
            &mut split.within,
            &mut split.model_off,
            &mut split.extent_off,
            &mut split.shape_off,
            &mut split.shape_far_off,
            &mut split.detail,
            &mut split.weak,
            &mut split.unread,
            &mut split.unmatched,
        ] {
            *share /= all;
        }
    }
    let mut faces: Vec<FaceOff> = off.into_values().collect();
    faces.sort_by(|a, b| b.area.total_cmp(&a.area).then(a.face.cmp(&b.face)));
    let mut weak_kinds: Vec<WeakKind> = Vec::new();
    for (face, (_, read)) in best.iter().filter(|(_, (_, read))| read.weak) {
        let Some(kind) = shapes.get(face).map(Shape::kind) else { continue };
        let at = weak_kinds.iter().position(|w| w.kind == kind).unwrap_or_else(|| {
            weak_kinds.push(WeakKind {
                kind,
                faces: 0,
                few: 0,
                share: if all > 0.0 { weak_area.get(&kind).copied().unwrap_or(0.0) / all } else { 0.0 },
                unsure: 0.0,
            });
            weak_kinds.len() - 1
        });
        weak_kinds[at].faces += 1;
        weak_kinds[at].few += usize::from(read.few);
    }
    for w in &mut weak_kinds {
        let mut unsure: Vec<f64> = best
            .iter()
            .filter(|(f, (_, r))| r.weak && !r.few && shapes.get(f).is_some_and(|s| s.kind() == w.kind))
            .map(|(_, (_, r))| r.unsure)
            .collect();
        unsure.sort_by(f64::total_cmp);
        w.unsure = unsure.get(unsure.len() / 2).copied().unwrap_or(0.0);
    }
    weak_kinds.sort_by(|a, b| b.share.total_cmp(&a.share));
    Form { split, faces, details, read_faces, weak_faces, weak_kinds }
}

/// The patches of detail among the points `off_shape` gives a distance for (off their face's
/// best shape), and which points are in one. A patch is points joined by scan edges on one face
/// and one side of it, that:
/// - stands on the face: most scan edges leaving it end on the same face within the tolerance of
///   its best shape ([`DETAIL_BOUND`]), and the scan steps up across them ([`DETAIL_STEP`]);
/// - is small beside the face ([`DETAIL_SHARE`]) and low ([`DETAIL_HEIGHTS`]);
/// - is a plateau ([`DETAIL_FLAT`]).
#[allow(clippy::too_many_arguments)]
fn details(
    scan: &Scan,
    n: usize,
    faces: &[u32],
    area: &[f64],
    from_best: &[Option<f64>],
    off_shape: &dyn Fn(usize) -> Option<f64>,
    best: &BTreeMap<u32, (Shape, FaceRead)>,
    tolerance: f64,
) -> (Vec<bool>, Vec<Detail>) {
    let off: Vec<Option<f64>> = (0..n).map(off_shape).collect();
    let joined = |a: usize, b: usize| matches!((off[a], off[b]), (Some(x), Some(y)) if faces[a] == faces[b] && (x > 0.0) == (y > 0.0));
    // Union-find over the scan's edges.
    let mut root: Vec<u32> = (0..n as u32).collect();
    fn find(root: &mut [u32], mut i: usize) -> usize {
        while root[i] as usize != i {
            root[i] = root[root[i] as usize];
            i = root[i] as usize;
        }
        i
    }
    let edges = |tri: &[u32; 3]| {
        let [a, b, c] = tri.map(|i| i as usize);
        [(a, b), (b, c), (c, a)]
    };
    for tri in scan.triangles {
        for (a, b) in edges(tri) {
            if a < n && b < n && joined(a, b) {
                let (ra, rb) = (find(&mut root, a), find(&mut root, b));
                if ra != rb {
                    root[ra.max(rb)] = ra.min(rb) as u32;
                }
            }
        }
    }
    #[derive(Default)]
    struct Patch {
        points: Vec<usize>,
        /// The scan edges leaving it: how many, how many of them end on the face where it fits,
        /// and those edges' steepness.
        leaving: usize,
        bounded: usize,
        steps: Vec<f64>,
    }
    let mut patches: BTreeMap<usize, Patch> = BTreeMap::new();
    for (i, d) in off.iter().enumerate() {
        if d.is_some() {
            let r = find(&mut root, i);
            patches.entry(r).or_default().points.push(i);
        }
    }
    for tri in scan.triangles {
        for (a, b) in edges(tri) {
            if a >= n || b >= n {
                continue;
            }
            for (inside, outside) in [(a, b), (b, a)] {
                let Some(d) = off[inside] else { continue };
                if joined(inside, outside) {
                    continue;
                }
                let r = find(&mut root, inside);
                let Some(patch) = patches.get_mut(&r) else { continue };
                patch.leaving += 1;
                let Some(other) = from_best[outside].filter(|o| faces[outside] == faces[inside] && o.abs() <= tolerance) else { continue };
                patch.bounded += 1;
                let run = (scan.positions[inside] - scan.positions[outside]).len();
                if run > 0.0 {
                    patch.steps.push((d - other).abs() / run);
                }
            }
        }
    }
    let mut inside = vec![false; n];
    let mut found = Vec::new();
    for patch in patches.values_mut() {
        let Some(&first) = patch.points.first() else { continue };
        let face = faces[first];
        let Some((_, read)) = best.get(&face) else { continue };
        let patch_area: f64 = patch.points.iter().map(|&i| area[i]).sum();
        if patch.points.len() < DETAIL_POINTS || patch_area > DETAIL_SHARE * read.area || patch.leaving == 0 {
            continue;
        }
        if (patch.bounded as f64) < DETAIL_BOUND * patch.leaving as f64 || patch.steps.is_empty() {
            continue;
        }
        patch.steps.sort_by(f64::total_cmp);
        if patch.steps[patch.steps.len() / 2] < DETAIL_STEP {
            continue;
        }
        let mut heights: Vec<(f64, usize)> = patch.points.iter().filter_map(|&i| Some((off[i]?.abs(), i))).collect();
        heights.sort_by(|a, b| a.0.total_cmp(&b.0));
        let Some(&(top, _)) = heights.get((heights.len() * 9 / 10).min(heights.len().saturating_sub(1))) else { continue };
        if top > DETAIL_HEIGHTS * tolerance {
            continue;
        }
        let flat: f64 = heights.iter().filter(|(h, _)| *h >= top - tolerance).map(|(_, i)| area[*i]).sum();
        if flat < DETAIL_FLAT * patch_area {
            continue;
        }
        let Some(&(_, highest)) = heights.last() else { continue };
        for &i in &patch.points {
            inside[i] = true;
        }
        found.push(Detail { face, area: patch_area, points: patch.points.len(), at: scan.positions[highest], height: off[highest].unwrap_or(0.0) });
    }
    found.sort_by(|a, b| b.area.total_cmp(&a.area).then(a.face.cmp(&b.face)));
    (inside, found)
}

/// The shapes one freedom of `shape` away, each moving the surface about `step` mm near `about`
/// (the scan's middle on the face, `size` its extent): a plane's 3, a cylinder's 5, a cone's 6,
/// a sphere's 4, a torus's 7.
fn nudged(shape: &Shape, about: Vec3, size: f64, step: f64) -> Vec<Shape> {
    let across = |axis: Vec3| -> [Vec3; 2] {
        let seed = if axis.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
        let u = axis.cross(seed).normalized().unwrap_or(seed);
        [u, axis.cross(u).normalized().unwrap_or(seed)]
    };
    let angle = step / size.max(step);
    // `v` turned by `angle` about the unit `u` (Rodrigues).
    let turn = |v: Vec3, u: Vec3| v * angle.det_cos() + u.cross(v) * angle.det_sin() + u * (u.dot(v) * (1.0 - angle.det_cos()));
    let turned = |point: Vec3, axis: Vec3, u: Vec3| (about + turn(point - about, u), turn(axis, u));
    let xyz = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)];
    let mut out = Vec::with_capacity(7);
    match *shape {
        Shape::Plane { point, normal } => {
            out.push(Shape::Plane { point: point + normal * step, normal });
            for u in across(normal) {
                let (point, normal) = turned(point, normal, u);
                out.push(Shape::Plane { point, normal });
            }
        }
        Shape::Cylinder { point, axis, radius } => {
            for u in across(axis) {
                out.push(Shape::Cylinder { point: point + u * step, axis, radius });
                let (point, axis) = turned(point, axis, u);
                out.push(Shape::Cylinder { point, axis, radius });
            }
            out.push(Shape::Cylinder { point, axis, radius: radius + step });
        }
        Shape::Cone { apex, axis, half_angle } => {
            for u in xyz {
                out.push(Shape::Cone { apex: apex + u * step, axis, half_angle });
            }
            for u in across(axis) {
                let (apex, axis) = turned(apex, axis, u);
                out.push(Shape::Cone { apex, axis, half_angle });
            }
            out.push(Shape::Cone { apex, axis, half_angle: half_angle + angle });
        }
        Shape::Sphere { center, radius } => {
            for u in xyz {
                out.push(Shape::Sphere { center: center + u * step, radius });
            }
            out.push(Shape::Sphere { center, radius: radius + step });
        }
        Shape::Torus { center, axis, major, minor } => {
            for u in xyz {
                out.push(Shape::Torus { center: center + u * step, axis, major, minor });
            }
            for u in across(axis) {
                let (center, axis) = turned(center, axis, u);
                out.push(Shape::Torus { center, axis, major, minor });
            }
            out.push(Shape::Torus { center, axis, major: major + step, minor });
            out.push(Shape::Torus { center, axis, major, minor: minor + step });
        }
    }
    out
}

/// What the scan's `region` is worth as a reading of `shape` (its best shape there): the
/// least-squares fit's covariance, from how the surface moves at the scan's points with each
/// freedom of the shape, the scatter about it, and how many independent readings the region is.
fn sureness(scan: &Scan, region: &[usize], shape: &Shape, tolerance: f64, far: f64) -> FaceRead {
    let (mut total, mut edge, mut edges) = (0.0, 0.0, 0usize);
    let mut points: Vec<Vec3> = Vec::with_capacity(region.len() * 3);
    for &t in region {
        let Some([a, b, c]) = scan.corners(t) else { continue };
        total += (b - a).cross(c - a).len() / 2.0;
        edge += (b - a).len() + (c - b).len() + (a - c).len();
        edges += 3;
        points.extend([a, b, c]);
    }
    let weak = FaceRead { area: total, readings: 0.0, rms: 0.0, noise: 0.0, unsure: f64::INFINITY, weak: true, few: true };
    if edges == 0 || !(total > 0.0) {
        return weak;
    }
    let patch = PATCH_EDGES * edge / edges as f64;
    let readings = if patch > 0.0 { total / (patch * patch) } else { 0.0 };
    let points = crate::thinned(&points, SURE_POINTS);
    let (lo, hi) = points.iter().fold((points[0], points[0]), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    let (about, size) = ((lo + hi) * 0.5, (hi - lo).len());
    let near: Vec<(Vec3, f64)> = points.iter().map(|p| (*p, shape.distance(*p))).filter(|(_, d)| d.abs() <= far).collect();
    if near.is_empty() || !(size > 0.0) {
        return FaceRead { readings, ..weak };
    }
    let rms = (near.iter().map(|(_, d)| d * d).sum::<f64>() / near.len() as f64).sqrt();
    // Noise: neighbours across a scan edge differ by it (twice its variance), and hardly at all
    // by the part's form.
    let (mut differed, mut pairs) = (0.0, 0usize);
    for &t in region {
        let Some(corners) = scan.corners(t) else { continue };
        let [a, b, c] = corners.map(|p| shape.distance(p));
        for (x, y) in [(a, b), (b, c), (c, a)] {
            if x.abs() <= far && y.abs() <= far {
                differed += (x - y) * (x - y);
                pairs += 1;
            }
        }
    }
    let noise = if pairs > 0 { (differed / (2.0 * pairs as f64)).sqrt().min(rms) } else { rms };
    // Each sample's row: how far the surface moves there per millimetre of each freedom.
    let step = 1e-4 * size.max(1.0);
    let moved = nudged(shape, about, size, step);
    let freedoms = moved.len();
    let rows: Vec<Vec<f64>> = near.iter().map(|(p, d)| moved.iter().map(|m| (m.distance(*p) - d) / step).collect()).collect();
    let mut normal = vec![vec![0.0; freedoms]; freedoms];
    for row in &rows {
        for (i, a) in row.iter().enumerate() {
            for (j, b) in row.iter().enumerate() {
                normal[i][j] += a * b / rows.len() as f64;
            }
        }
    }
    let read = FaceRead { area: total, readings, rms, noise, unsure: f64::INFINITY, weak: true, few: false };
    if readings < (freedoms + 1) as f64 {
        return FaceRead { few: true, ..read };
    }
    // Freedoms the scan there does not tell apart move the surface there together: a little
    // added to the diagonal keeps the inverse, and leaves what the surface's place is worth.
    let scale = (0..freedoms).map(|i| normal[i][i]).fold(0.0, f64::max);
    for (i, row) in normal.iter_mut().enumerate() {
        row[i] += 1e-9 * scale;
    }
    let Some(inverse) = inverted(normal) else { return read };
    // The variance of the surface's place at a sample: its row through the covariance.
    let worst = rows
        .iter()
        .map(|row| {
            let mut v = 0.0;
            for (i, a) in row.iter().enumerate() {
                for (j, b) in row.iter().enumerate() {
                    v += a * inverse[i][j] * b;
                }
            }
            v
        })
        .fold(0.0, f64::max);
    let unsure = noise * (worst / readings).max(0.0).sqrt();
    FaceRead { unsure, weak: !(unsure <= tolerance / 2.0), ..read }
}

/// The inverse of a small symmetric matrix by Gauss-Jordan with pivoting; `None` where it has
/// none to working precision (freedoms the samples do not tell apart).
fn inverted(mut m: Vec<Vec<f64>>) -> Option<Vec<Vec<f64>>> {
    let n = m.len();
    let scale = (0..n).map(|i| m[i][i].abs()).fold(0.0, f64::max);
    let mut inv: Vec<Vec<f64>> = (0..n).map(|i| (0..n).map(|j| f64::from(u8::from(i == j))).collect()).collect();
    for col in 0..n {
        let pivot = (col..n).max_by(|a, b| m[*a][col].abs().total_cmp(&m[*b][col].abs()))?;
        if !(m[pivot][col].abs() > 1e-10 * scale) {
            return None;
        }
        m.swap(col, pivot);
        inv.swap(col, pivot);
        let p = m[col][col];
        for j in 0..n {
            m[col][j] /= p;
            inv[col][j] /= p;
        }
        for row in 0..n {
            if row != col {
                let f = m[row][col];
                if f != 0.0 {
                    for j in 0..n {
                        m[row][j] -= f * m[col][j];
                        inv[row][j] -= f * inv[col][j];
                    }
                }
            }
        }
    }
    Some(inv)
}

/// The best shape of `model`'s kind on the scan's `region`: the least-squares one, as a form is
/// measured, settled from where the model's is, then again without what lies beyond `far` of
/// that (the scan of a feature the face does not have, which would pull it off the face). Where
/// it holds less of the region within the tolerance than the model's own shape does, the
/// model's stands: what is read as the model's to mend is never more than a shape of its kind
/// mends.
fn best_shape(scan: &Scan, region: &[usize], model: &Shape, area: &[f64], tolerance: f64, far: f64) -> Shape {
    let held = |shape: &Shape| -> f64 {
        let mut held = 0.0;
        for &t in region {
            for &i in scan.triangles.get(t).into_iter().flatten() {
                let i = i as usize;
                if let (Some(p), Some(a)) = (scan.positions.get(i), area.get(i))
                    && shape.distance(*p).abs() <= tolerance
                {
                    held += a;
                }
            }
        }
        held
    };
    let sound = |shape: &Shape| scan.positions.first().is_some_and(|p| shape.distance(*p).is_finite());
    let Some(first) = fit::refined(scan, region, model, FIT_POINTS).filter(sound) else { return *model };
    let near: Vec<usize> =
        region.iter().copied().filter(|&t| scan.corners(t).is_some_and(|corners| corners.iter().all(|p| first.distance(*p).abs() <= far))).collect();
    let fitted = if near.len() >= LEAST_TRIANGLES && near.len() < region.len() {
        fit::refined(scan, &near, &first, FIT_POINTS).filter(sound).unwrap_or(first)
    } else {
        first
    };
    if held(&fitted) >= held(model) { fitted } else { *model }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tube about Z as a scan: `radius(angle)` out, 40 mm long, in 96 by 20 quads.
    fn tube(radius: impl Fn(f64) -> f64) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let (round, along) = (96u32, 20u32);
        let mut positions = Vec::new();
        for j in 0..=along {
            for i in 0..round {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(round);
                let r = radius(a);
                positions.push(Vec3::new(r * a.det_cos(), r * a.det_sin(), 2.0 * f64::from(j)));
            }
        }
        let mut triangles = Vec::new();
        for j in 0..along {
            for i in 0..round {
                let (a, b) = (j * round + i, j * round + (i + 1) % round);
                triangles.push([a, b, a + round]);
                triangles.push([b, b + round, a + round]);
            }
        }
        (positions, triangles)
    }

    fn against(positions: &[Vec3], triangles: &[[u32; 3]], model: Shape, tolerance: f64) -> Form {
        let values: Vec<f32> = positions.iter().map(|p| model.distance(*p) as f32).collect();
        let faces = vec![7u32; positions.len()];
        read(&Scan::new(positions, triangles), &values, &faces, &BTreeMap::from([(7, model)]), tolerance, 3.0 * tolerance)
    }

    fn bore(radius: f64) -> Shape {
        Shape::Cylinder { point: Vec3::ZERO, axis: Vec3::new(0.0, 0.0, 1.0), radius }
    }

    fn whole(s: &Split) -> f64 {
        s.within + s.model_off + s.extent_off + s.shape_off + s.shape_far_off + s.detail + s.weak + s.unread + s.unmatched
    }

    #[test]
    fn a_bore_modelled_too_small_is_the_models_to_mend() {
        let (positions, triangles) = tube(|_| 10.3);
        let form = against(&positions, &triangles, bore(10.0), 0.1);
        assert!(form.split.model_off > 0.999, "{:?}", form.split);
        assert!((whole(&form.split) - 1.0).abs() < 1e-9);
        let [face] = form.faces.as_slice() else { panic!("one face: {:?}", form.faces) };
        assert_eq!(face.face, 7);
        let Shape::Cylinder { radius, .. } = face.best else { panic!("a cylinder: {:?}", face.best) };
        assert!((radius - 10.3).abs() < 1e-6, "{radius}");
        assert!((face.off - 0.3).abs() < 1e-5, "{}", face.off);
    }

    #[test]
    fn a_bore_out_of_round_is_not_the_models() {
        // 0.25 mm out of round each way: no cylinder holds it within 0.1. Within it where
        // |cos 2a| <= 0.4, 0.26 of the turn.
        let (positions, triangles) = tube(|a| 10.0 + 0.25 * (2.0 * a).det_cos());
        let form = against(&positions, &triangles, bore(10.0), 0.1);
        // The best cylinder on the sampled points is 0.03 mm larger than the model's, and holds
        // a little the model's does not.
        assert!(form.split.model_off < 0.06, "{:?}", form.split);
        assert!(form.split.shape_off > 0.65, "{:?}", form.split);
        assert!(form.split.within > 0.2 && form.split.within < 0.32, "{:?}", form.split);
        assert_eq!(form.split.shape_far_off, 0.0);
        assert!((whole(&form.split) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_bore_out_of_round_and_too_small_is_split_between_the_two() {
        let (positions, triangles) = tube(|a| 10.4 + 0.15 * (2.0 * a).det_cos());
        let form = against(&positions, &triangles, bore(10.0), 0.1);
        // Against the model all of it is off; the best cylinder (10.4) holds where the lobes are
        // within 0.1: |cos 2a| <= 2/3, 0.465 of the turn.
        assert_eq!(form.split.within, 0.0);
        assert!((form.split.model_off - 0.465).abs() < 0.03, "{:?}", form.split);
        assert!((form.split.shape_off - 0.535).abs() < 0.03, "{:?}", form.split);
    }

    #[test]
    fn a_boss_the_model_lacks_is_far_off_and_does_not_move_the_face() {
        // A bore right all round but for a pad 2 mm proud over a twelfth of the turn (its points
        // stand for half of each step's wall as well).
        let (positions, triangles) = tube(|a| if a < std::f64::consts::TAU / 12.0 { 12.0 } else { 10.0 });
        let form = against(&positions, &triangles, bore(10.0), 0.1);
        assert!((form.split.shape_far_off - 1.0 / 12.0).abs() < 0.04, "{:?}", form.split);
        assert!(form.split.within > 0.85, "{:?}", form.split);
        assert_eq!(form.split.model_off, 0.0);
        assert!(form.faces.is_empty());
    }

    #[test]
    fn scan_past_a_faces_edge_is_the_faces_extent_not_its_place() {
        // The model's bore is right, but the scan's distances are to a model that ends halfway
        // along (the far half measured to the end's rim, 0.5 mm and more away).
        let (positions, triangles) = tube(|_| 10.0);
        let model = bore(10.0);
        let values: Vec<f32> = positions.iter().map(|p| if p.z > 20.0 { (p.z - 20.0).max(0.5) as f32 } else { 0.0 }).collect();
        let faces = vec![7u32; positions.len()];
        let form = read(&Scan::new(&positions, &triangles), &values, &faces, &BTreeMap::from([(7, model)]), 0.1, 0.3);
        assert!((form.split.extent_off - 0.475).abs() < 0.03, "{:?}", form.split);
        assert_eq!(form.split.model_off, 0.0);
        assert!(form.faces.is_empty());
    }

    #[test]
    fn a_face_with_no_shape_is_unread_and_a_point_too_far_unmatched() {
        let (positions, triangles) = tube(|_| 10.3);
        let model = bore(10.0);
        let mut values: Vec<f32> = positions.iter().map(|p| model.distance(*p) as f32).collect();
        let faces = vec![7u32; positions.len()];
        values[..96].iter_mut().for_each(|v| *v = f32::NAN);
        let form = read(&Scan::new(&positions, &triangles), &values, &faces, &BTreeMap::new(), 0.1, 0.3);
        assert!(form.split.unmatched > 0.0 && form.split.unread > 0.9, "{:?}", form.split);
        assert!((whole(&form.split) - 1.0).abs() < 1e-9);
        assert!(form.faces.is_empty());
    }

    /// A tube about Z of radius `radius(angle, z)`, 40 mm long, in 192 by 80 quads (about 0.33
    /// by 0.5 mm).
    fn fine_tube(radius: impl Fn(f64, f64) -> f64) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let (round, along) = (192u32, 80u32);
        let mut positions = Vec::new();
        for j in 0..=along {
            for i in 0..round {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(round);
                let z = 0.5 * f64::from(j);
                let r = radius(a, z);
                positions.push(Vec3::new(r * a.det_cos(), r * a.det_sin(), z));
            }
        }
        let mut triangles = Vec::new();
        for j in 0..along {
            for i in 0..round {
                let (a, b) = (j * round + i, j * round + (i + 1) % round);
                triangles.push([a, b, a + round]);
                triangles.push([b, b + round, a + round]);
            }
        }
        (positions, triangles)
    }

    #[test]
    fn lettering_on_a_bore_is_detail_not_the_parts_form() {
        // A pad 0.3 mm proud, a twenty-fourth of the turn wide and 10 mm long, on a bore that is
        // right: 1/24 x 1/4 of the tube, 0.0104.
        let raised = |a: f64, z: f64| a > 0.2 && a < 0.2 + std::f64::consts::TAU / 24.0 && z > 15.0 && z < 25.0;
        let (positions, triangles) = fine_tube(|a, z| if raised(a, z) { 10.3 } else { 10.0 });
        let form = against(&positions, &triangles, bore(10.0), 0.1);
        assert!((form.split.detail - 1.0 / 96.0).abs() < 0.003, "{:?}", form.split);
        assert_eq!(form.split.shape_off + form.split.shape_far_off + form.split.model_off, 0.0, "{:?}", form.split);
        assert!((whole(&form.split) - 1.0).abs() < 1e-9);
        let [patch] = form.details.as_slice() else { panic!("one patch: {:?}", form.details) };
        assert!((patch.height - 0.3).abs() < 0.01 && patch.face == 7, "{patch:?}");
        assert!((patch.area - 2.618 * 10.0).abs() < 4.0, "{patch:?}");
    }

    #[test]
    fn a_sunk_mark_is_detail_and_a_pad_too_high_is_not() {
        let marked = |a: f64, z: f64| a > 1.0 && a < 1.3 && z > 10.0 && z < 14.0;
        let pad = |a: f64, z: f64| a > 3.0 && a < 3.3 && z > 10.0 && z < 14.0;
        let (positions, triangles) = fine_tube(|a, z| {
            if marked(a, z) {
                9.75
            } else if pad(a, z) {
                12.0
            } else {
                10.0
            }
        });
        let form = against(&positions, &triangles, bore(10.0), 0.1);
        let [patch] = form.details.as_slice() else { panic!("one patch: {:?}", form.details) };
        assert!((patch.height + 0.25).abs() < 0.01, "{patch:?}");
        assert!(form.split.shape_far_off > 0.003 && form.split.detail > 0.003, "{:?}", form.split);
    }

    #[test]
    fn a_sliver_face_is_weak() {
        // The bore modelled too small, three of its 96 columns a face of their own: 1 mm wide,
        // too little to settle a cylinder of its own, and nothing is read from it.
        let (positions, triangles) = tube(|_| 10.3);
        let model = bore(10.0);
        let values: Vec<f32> = positions.iter().map(|p| model.distance(*p) as f32).collect();
        let faces: Vec<u32> = (0..positions.len()).map(|i| if i % 96 < 3 { 8 } else { 7 }).collect();
        let form = read(&Scan::new(&positions, &triangles), &values, &faces, &BTreeMap::from([(7, model), (8, model)]), 0.1, 0.3);
        assert_eq!((form.read_faces, form.weak_faces), (2, 1), "{form:?}");
        assert!((form.split.weak - 3.0 / 96.0).abs() < 0.005, "{:?}", form.split);
        assert!((form.split.model_off - 93.0 / 96.0).abs() < 0.005, "{:?}", form.split);
        assert_eq!(form.split.unread, 0.0);
        let [face] = form.faces.as_slice() else { panic!("one face: {:?}", form.faces) };
        assert!(face.face == 7 && !face.read.weak && face.read.readings > 50.0 && face.read.unsure < 1e-3, "{face:?}");
    }

    #[test]
    fn a_noisy_short_arc_is_read_less_surely_than_the_whole_bore() {
        // 0.05 mm of scatter on a bore too small by 0.3: all round, the cylinder is settled to
        // a few microns; on a 20° arc of it the surface is settled less well, and still well
        // within the tolerance (its radius alone is not, and is not what is asked).
        let wobble = |a: f64, z: f64| 10.3 + 0.05 * ((37.0 * a).det_sin() * (5.3 * z).det_cos());
        let (positions, triangles) = fine_tube(wobble);
        let model = bore(10.0);
        let values: Vec<f32> = positions.iter().map(|p| model.distance(*p) as f32).collect();
        let faces: Vec<u32> = (0..positions.len()).map(|i| if i % 192 < 11 { 8 } else { 7 }).collect();
        let form = read(&Scan::new(&positions, &triangles), &values, &faces, &BTreeMap::from([(7, model), (8, model)]), 0.1, 0.3);
        assert_eq!((form.read_faces, form.weak_faces), (2, 0), "{form:?}");
        let [whole, arc] = form.faces.as_slice() else { panic!("two faces: {:?}", form.faces) };
        assert!(whole.face == 7 && whole.read.unsure < 0.01 && (whole.read.rms - 0.025).abs() < 0.01 && whole.read.noise > 0.01, "{whole:?}");
        assert!(arc.face == 8 && arc.read.unsure > 2.0 * whole.read.unsure && arc.read.unsure < 0.05, "{arc:?}");
    }
}
