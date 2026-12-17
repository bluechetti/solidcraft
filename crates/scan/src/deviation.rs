//! How far a scan is from the model built from it: each scan point's signed distance to the
//! model's surface (outside positive), and what the distances add up to. The model is given as a
//! fine mesh of its surface, wound outward, as Compare Bodies measures one.

use cad_values::Vec3;
use solidcraft_geom::Mesh;
use solidcraft_geom::compare::{TriangleTree, closest_on_triangle};
use solidcraft_geom::prelude::*;

/// Each scan point's distance from the model and what they add up to.
#[derive(Clone, Debug, PartialEq)]
pub struct Deviation {
    /// Per scan point, in mm: outside the model positive, inside negative; NaN where the point
    /// is farther than the reach from the model (a part of the scan the model leaves out).
    pub values: Vec<f32>,
    /// Over the points within reach: root mean square, mean, and the largest above and below.
    pub rms: f64,
    pub mean: f64,
    pub max_above: f64,
    pub max_below: f64,
    /// Which point is the largest above and which the largest below (`None` when no measured point
    /// is on that side).
    pub max_above_at: Option<usize>,
    pub max_below_at: Option<usize>,
    /// The share of the points within reach that are within the tolerance, 0 to 1.
    pub within: f64,
    /// How many points were within reach, and how many were not.
    pub measured: usize,
    pub unmatched: usize,
}

/// The deviation of `points` from `model`. Points farther than `reach` from it are left out of the
/// numbers; `tolerance` is what counts as on it.
pub fn measure(points: &[Vec3], model: &Mesh, tolerance: f64, reach: f64) -> Deviation {
    measure_with(points, model, &TriangleTree::new(model), tolerance, reach)
}

/// [`measure`] against a model that is shared: its tree reads the model's own triangles, with no
/// copy of them (a model meshed fine for a verdict is tens of millions). The same numbers.
pub fn measure_over(points: &[Vec3], model: &std::sync::Arc<Mesh>, tolerance: f64, reach: f64) -> Deviation {
    measure_with(points, model, &TriangleTree::over(model.clone()), tolerance, reach)
}

/// Unsigned nearest distance of each point in `points` to an already-built `tree`, or `NaN` when
/// farther than `reach`. Used for open surface bodies (fitted faces), which have no interior.
pub fn measure_unsigned_with(points: &[Vec3], tree: &TriangleTree, reach: f64) -> Vec<f32> {
    crate::par::map(points.len(), |i| {
        let Some(&p) = points.get(i) else { return f32::NAN };
        let Some((distance, _)) = tree.nearest(p) else { return f32::NAN };
        if distance <= reach { distance as f32 } else { f32::NAN }
    })
}

/// Distance of `points` to closed `solids` (signed: negative inside) combined with open `fitted`
/// surface bodies (unsigned: never marks points behind an open sheet as interior/extra).
pub fn measure_hybrid(points: &[Vec3], solids: Option<&Mesh>, fitted: Option<&Mesh>, tolerance: f64, reach: f64) -> Vec<f32> {
    match (solids, fitted) {
        (Some(s), None) => measure(points, s, tolerance, reach).values,
        (None, Some(f)) => measure_unsigned_with(points, &TriangleTree::new(f), reach),
        (Some(s), Some(f)) => {
            let solid_d = measure(points, s, tolerance, reach).values;
            let fitted_d = measure_unsigned_with(points, &TriangleTree::new(f), reach);
            let tol = tolerance as f32;
            solid_d
                .into_iter()
                .zip(fitted_d)
                .map(|(ds, df)| cad_geom::deviation::hybrid_distance(Some(ds), df, tol))
                .collect()
        }
        (None, None) => vec![f32::NAN; points.len()],
    }
}

/// A model to measure scans against, its tree built once: [`measure_on`] and [`facing_on`] both
/// search it. A tree for the one and 26 more for the other, each way the faces face a tree of
/// its own, were the model's triangles sorted twice and their boxes held twice (of a model meshed
/// in 55 million triangles, 9 GB while they were built).
pub struct Model {
    mesh: std::sync::Arc<Mesh>,
    /// The model's triangles, each of the kind of the way it faces (its place in `ways`).
    tree: TriangleTree,
    /// The 26 ways the faces are sorted by: along the axes, the edges and the corners of a cube.
    ways: Vec<Vec3>,
}

impl Model {
    pub fn new(mesh: std::sync::Arc<Mesh>) -> Model {
        let ways: Vec<Vec3> = (-1..=1)
            .flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| Vec3::new(f64::from(x), f64::from(y), f64::from(z)))))
            .filter_map(|v| v.normalized())
            .collect();
        let none = solidcraft_geom::compare::KINDS;
        let kinds: Vec<u8> = crate::par::map(mesh.triangles.len(), |k| {
            let normal = mesh.triangles.get(k).and_then(|t| mesh.tri(t)).and_then(|[a, b, c]| (b - a).cross(c - a).normalized());
            let Some(normal) = normal else { return none };
            let way = (0..ways.len()).max_by(|&i, &j| ways[i].dot(normal).total_cmp(&ways[j].dot(normal)));
            way.and_then(|w| u8::try_from(w).ok()).unwrap_or(none)
        });
        let tree = TriangleTree::over_kinds(mesh.clone(), &kinds);
        Model { mesh, tree, ways }
    }

    pub fn mesh(&self) -> &std::sync::Arc<Mesh> {
        &self.mesh
    }
}

/// [`measure`] against a [`Model`]. The same numbers.
pub fn measure_on(points: &[Vec3], model: &Model, tolerance: f64, reach: f64) -> Deviation {
    measure_with(points, &model.mesh, &model.tree, tolerance, reach)
}

/// [`measure_on`], and with it the model face each point is nearest ([`NO_FACE`] for a point too
/// far to measure, or a model mesh that names no faces): what [`crate::form`] reads.
pub fn measure_on_faces(points: &[Vec3], model: &Model, tolerance: f64, reach: f64) -> (Deviation, Vec<u32>) {
    measured_with(points, &model.mesh, &model.tree, tolerance, reach)
}

/// The face of a point no model face was read for.
pub const NO_FACE: u32 = u32::MAX;

fn measure_with(points: &[Vec3], model: &Mesh, tree: &TriangleTree, tolerance: f64, reach: f64) -> Deviation {
    measured_with(points, model, tree, tolerance, reach).0
}

fn measured_with(points: &[Vec3], model: &Mesh, tree: &TriangleTree, tolerance: f64, reach: f64) -> (Deviation, Vec<u32>) {
    // A whole scan's points (tens of millions when a selection reads every triangle) are measured
    // across the threads; each point on its own, so the order and the answer do not change.
    let read: Vec<(f32, u32)> = crate::par::map(points.len(), |i| {
        let none = (f32::NAN, NO_FACE);
        let Some(&p) = points.get(i) else { return none };
        let Some((distance, t)) = tree.nearest(p) else { return none };
        if !(distance <= reach) {
            return none;
        }
        let sign = model
            .triangles
            .get(t as usize)
            .and_then(|&[a, b, c]| Some([*model.positions.get(a as usize)?, *model.positions.get(b as usize)?, *model.positions.get(c as usize)?]))
            .and_then(|[a, b, c]| {
                let normal = (b - a).cross(c - a).normalized()?;
                let off = p - closest_on_triangle(p, a, b, c);
                Some(if off.dot(normal) < 0.0 { -1.0 } else { 1.0 })
            })
            .unwrap_or(1.0);
        ((sign * distance) as f32, model.tri_face.get(t as usize).copied().unwrap_or(NO_FACE))
    });
    let (values, faces): (Vec<f32>, Vec<u32>) = read.into_iter().unzip();
    let measured: Vec<f64> = values.iter().filter(|v| v.is_finite()).map(|&v| f64::from(v)).collect();
    let n = measured.len().max(1) as f64;
    let extreme = |side: f32| {
        values
            .iter()
            .enumerate()
            .filter(|(_, v)| v.is_finite() && **v * side > 0.0)
            .max_by(|(_, a), (_, b)| (**a * side).total_cmp(&(**b * side)))
            .map(|(i, _)| i)
    };
    let (max_above_at, max_below_at) = (extreme(1.0), extreme(-1.0));
    let deviation = Deviation {
        rms: (measured.iter().map(|v| v * v).sum::<f64>() / n).sqrt(),
        mean: measured.iter().sum::<f64>() / n,
        max_above: measured.iter().copied().fold(0.0, f64::max),
        max_below: measured.iter().copied().fold(0.0, f64::min),
        max_above_at,
        max_below_at,
        within: measured.iter().filter(|v| v.abs() <= tolerance).count() as f64 / n,
        measured: measured.len(),
        unmatched: values.len() - measured.len(),
        values,
    };
    (deviation, faces)
}

/// A scan point and a model face are the same side of the part when their normals are within this
/// of each other (a cosine: 45° from the middle of one of the 26 ways the faces are sorted by).
const SAME_WAY: f64 = 0.707;

/// A scan point lies square off a model face when the line from its foot on the face to it is
/// within this of the face's normal (a cosine: about 25°).
const SQUARE_OFF: f64 = 0.9;

/// Each scan point's distance for measuring what was worn off or added: as `values` (from
/// [`measure`]: the nearest of the model's surface), but for a point beyond `tolerance`, to the
/// nearest model face that faces the way the scan does there. Beside a wall or a step the nearest
/// surface is the wall, not the face the material left: a dent 1.5 deep half a millimetre from a
/// slot's side is half a millimetre from the model, and its volume read by that came out a sixth
/// short. So is a point next along the scan to one found beyond it this way, and so on outward (the
/// dent's floor right by the wall is within the tolerance of the wall). A point with no such face
/// within `reach` keeps its value. Both scan and model are wound outward.
pub fn facing(positions: &[Vec3], triangles: &[[u32; 3]], model: &std::sync::Arc<Mesh>, values: &[f32], tolerance: f64, reach: f64) -> Vec<f32> {
    let n = positions.len().min(values.len());
    if !values[..n].iter().any(|v| v.is_finite() && f64::from(v.abs()) > tolerance) {
        return values.to_vec();
    }
    facing_on(positions, triangles, &Model::new(model.clone()), values, tolerance, reach)
}

/// [`facing`] against a [`Model`]. The same distances.
pub fn facing_on(positions: &[Vec3], triangles: &[[u32; 3]], on: &Model, values: &[f32], tolerance: f64, reach: f64) -> Vec<f32> {
    let model = &on.mesh;
    let n = positions.len().min(values.len());
    let beyond = |v: f32| v.is_finite() && f64::from(v.abs()) > tolerance;
    if !values[..n].iter().any(|v| beyond(*v)) {
        return values.to_vec();
    }
    // The scan's normal at each point: its triangles', by their areas.
    let mut normals = vec![Vec3::ZERO; n];
    for t in triangles {
        let [a, b, c] = t.map(|i| i as usize);
        if a < n && b < n && c < n {
            let cross = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
            if cross.is_finite() {
                normals[a] += cross;
                normals[b] += cross;
                normals[c] += cross;
            }
        }
    }
    let corner = |i: u32| model.positions.get(i as usize).copied();
    let face = |t: &[u32; 3]| Some([corner(t[0])?, corner(t[1])?, corner(t[2])?]);
    let faced = |i: usize| {
        let value = values[i];
        let Some(normal) = normals[i].normalized() else { return value };
        let p = positions[i];
        let mut best: Option<(f64, f64)> = None;
        // Each way the scan faces there, searched for on its own: the nearest face that way may
        // not be one the point lies square off, where the next way's is.
        for (way, _) in on.ways.iter().enumerate().filter(|(_, way)| way.dot(normal) >= SAME_WAY) {
            // No farther than the reach, nor than the face already found.
            let within = best.map_or(reach, |(d, _)| d.min(reach));
            let Some((distance, t)) = on.tree.nearest_of(p, 1 << way, within) else { continue };
            if !(distance <= reach) || best.is_some_and(|(d, _)| d <= distance) {
                continue;
            }
            let Some((m, foot)) = model
                .triangles
                .get(t as usize)
                .and_then(face)
                .and_then(|[a, b, c]| Some(((b - a).cross(c - a).normalized()?, closest_on_triangle(p, a, b, c))))
            else {
                continue;
            };
            // Only a face the point lies square off (within [`SQUARE_OFF`]), as a dent's floor lies
            // under the face the material left. One reached past its edge is another part of the
            // surface facing that way: a thin slab's rim corner, its normal halfway between the top
            // and the side, found a patch 1.9 mm along the rim that way, six times the slab's
            // thickness, where the nearest surface was 0.16 mm off.
            let off = p - foot;
            if off.len() > 1e-9 && off.dot(m).abs() < SQUARE_OFF * off.len() {
                continue;
            }
            // Above or below that face.
            let side = if off.dot(m) < 0.0 { -1.0 } else { 1.0 };
            best = Some((distance, side));
        }
        // A point clearly in or out of the material (beyond the tolerance of the nearest surface)
        // keeps that side: a face facing its way but on the other side is across a cavity from it
        // (a blob a depth camera left inside a hollow part's chamber, 20 mm from the far wall), not
        // the face this material left; read by it, regions came out on the wrong side and about the
        // reach deep. A dent's floor beside a slot's wall is on the side the wall says.
        // A point clearly outside the material (material added, or the blob in a chamber) is
        // measured to the nearest surface: the face it would have left is a worn point's question.
        let own = f64::from(value);
        if own.is_finite() && own > tolerance {
            return value;
        }
        best.filter(|(_, side)| !(own.is_finite() && own.abs() > tolerance && own.signum() != *side))
            .map_or(value, |(distance, side)| (side * distance) as f32)
    };
    // The points beyond the tolerance first, then round after round the points next to one that
    // came out beyond it.
    let mut out = values.to_vec();
    let mut done = vec![false; n];
    let mut front: Vec<usize> = (0..n).filter(|&i| beyond(values[i])).collect();
    front.iter().for_each(|&i| done[i] = true);
    let mut beside: Vec<Vec<u32>> = Vec::new();
    while !front.is_empty() {
        let found = crate::par::map(front.len(), |k| faced(front[k]));
        if beside.is_empty() {
            beside = vec![Vec::new(); n];
            for t in triangles {
                let [a, b, c] = t.map(|i| i as usize);
                if a < n && b < n && c < n {
                    beside[a].extend([t[1], t[2]]);
                    beside[b].extend([t[0], t[2]]);
                    beside[c].extend([t[0], t[1]]);
                }
            }
        }
        let mut next = Vec::new();
        for (&i, value) in front.iter().zip(found) {
            out[i] = value;
            if beyond(value) {
                for &j in &beside[i] {
                    if !std::mem::replace(&mut done[j as usize], true) {
                        next.push(j as usize);
                    }
                }
            }
        }
        front = next;
    }
    out
}

/// A patch of the scan beyond the tolerance on one side of the model: a dent, a worn place, a
/// lump of extra material.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    /// Inside the model (material missing: wear, a dent) or outside it (material added).
    pub below: bool,
    /// The area of the model it lies over (mm²) and the volume between it and the model (mm³):
    /// each scan point's distance times the area it stands for.
    pub area: f64,
    pub volume: f64,
    /// Its largest distance from the model (mm, unsigned) and the scan point where.
    pub deepest: f64,
    pub at: usize,
}

/// What of the scan lies beyond the tolerance: areas (mm²) and volumes (mm³) above and below the
/// model, and the regions they fall into, the largest volume first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beyond {
    pub area_above: f64,
    pub area_below: f64,
    pub volume_above: f64,
    pub volume_below: f64,
    pub regions: Vec<Region>,
}

/// What of the scan (`positions`, `triangles`) lies beyond `tolerance` of the model, from each
/// point's distance (`values`, as [`measure`] gives them for the scan's points). Each point stands
/// for a third of the area of its triangles as the model sees them (a triangle leaning against the
/// model's surface counts by what it covers of it), and the volume between scan and model there is
/// that area times its distance. Neither scan nor model needs to be closed. A region is points beyond the tolerance on one side, joined along the
/// scan's edges.
pub fn beyond(positions: &[Vec3], triangles: &[[u32; 3]], values: &[f32], tolerance: f64) -> Beyond {
    let n = positions.len().min(values.len());
    let mut area = vec![0.0f64; n];
    for t in triangles {
        let [a, b, c] = t.map(|i| i as usize);
        if a >= n || b >= n || c >= n {
            continue;
        }
        let (u, v) = (positions[b] - positions[a], positions[c] - positions[a]);
        let cross = u.cross(v);
        let twice = cross.len();
        if !(twice > 0.0 && twice.is_finite()) {
            continue;
        }
        // The triangle's area as the model sees it: a triangle leaning against the model's
        // surface (a dent's wall) covers less of it than its own area, by the cosine of the lean.
        // The distance changes along the triangle at the sine of that lean, so its slope across
        // the triangle (from the three corners' distances) gives the cosine.
        let (da, db, dc) = (f64::from(values[a]), f64::from(values[b]), f64::from(values[c]));
        let facing = if da.is_finite() && db.is_finite() && dc.is_finite() {
            let normal = cross / twice;
            let slope = (normal.cross(v) * (db - da) + u.cross(normal) * (dc - da)) / twice;
            (1.0 - slope.len2().min(1.0)).sqrt()
        } else {
            1.0
        };
        let third = facing * twice / 6.0;
        area[a] += third;
        area[b] += third;
        area[c] += third;
    }
    // Which side each point is beyond the tolerance on: 1 above, -1 below, 0 within or unmeasured.
    let side: Vec<i8> = values[..n]
        .iter()
        .map(|&v| {
            let v = f64::from(v);
            if !v.is_finite() || v.abs() <= tolerance {
                0
            } else if v > 0.0 {
                1
            } else {
                -1
            }
        })
        .collect();
    // Points of one side joined along the scan's edges are one region.
    let mut parent: Vec<u32> = (0..n as u32).collect();
    fn root(parent: &mut [u32], mut i: u32) -> u32 {
        while parent[i as usize] != i {
            let up = parent[parent[i as usize] as usize];
            parent[i as usize] = up;
            i = up;
        }
        i
    }
    for t in triangles {
        let [a, b, c] = *t;
        for (x, y) in [(a, b), (b, c), (c, a)] {
            let (i, j) = (x as usize, y as usize);
            if i < n && j < n && side[i] != 0 && side[i] == side[j] {
                let (ri, rj) = (root(&mut parent, x), root(&mut parent, y));
                if ri != rj {
                    parent[ri.max(rj) as usize] = ri.min(rj);
                }
            }
        }
    }
    let mut out = Beyond::default();
    let mut regions: std::collections::HashMap<u32, Region> = std::collections::HashMap::new();
    for i in 0..n {
        if side[i] == 0 {
            continue;
        }
        let (distance, below) = (f64::from(values[i]).abs(), side[i] < 0);
        let volume = area[i] * distance;
        if below {
            out.area_below += area[i];
            out.volume_below += volume;
        } else {
            out.area_above += area[i];
            out.volume_above += volume;
        }
        let region = regions.entry(root(&mut parent, i as u32)).or_insert(Region { below, area: 0.0, volume: 0.0, deepest: 0.0, at: i });
        region.area += area[i];
        region.volume += volume;
        if distance > region.deepest {
            (region.deepest, region.at) = (distance, i);
        }
    }
    out.regions = regions.into_values().collect();
    out.regions.sort_by(|a, b| b.volume.total_cmp(&a.volume).then(a.at.cmp(&b.at)));
    out
}

/// Where a deviation sits on the colour scale, -1 to 1: 0 within the tolerance, rising to ±1 at the
/// limit and held there beyond it; `None` for a point the model leaves out.
pub fn scale(value: f32, tolerance: f64, limit: f64) -> Option<f64> {
    let v = f64::from(value);
    if !v.is_finite() {
        return None;
    }
    if v.abs() <= tolerance {
        return Some(0.0);
    }
    let span = (limit - tolerance).max(1e-12);
    Some(v.signum() * ((v.abs() - tolerance) / span).min(1.0))
}

/// The share of the scan the automatic colour range covers: the distance below which this share
/// of the measured points lie, so a few stray points do not stretch the scale for all the others.
pub const AUTO_SHARE: f64 = 0.99;

/// The distance (unsigned, mm) that `share` (0 to 1) of the measured `values` lie within; `None`
/// when none was measured.
pub fn spread(values: &[f32], share: f64) -> Option<f64> {
    let mut d: Vec<f32> = values.iter().filter(|v| v.is_finite()).map(|v| v.abs()).collect();
    if d.is_empty() || !share.is_finite() {
        return None;
    }
    let k = ((share.clamp(0.0, 1.0) * d.len() as f64).ceil() as usize).clamp(1, d.len()) - 1;
    let (_, v, _) = d.select_nth_unstable_by(k, f32::total_cmp);
    Some(f64::from(*v))
}

/// How much of the model the scan bears out: places spread evenly over the model's surface, each
/// measured to the scan. The other half of [`measure`]: a model with material the scan does not
/// have (a hole filled, a boss made up, a profile closed) has every scan point on it, and only
/// this way round shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Borne {
    /// The share of the model's surface with the scan within the tolerance of it, 0 to 1. A place
    /// with no scan within reach counts as not within.
    pub within: f64,
    /// The share of the model's surface with any scan within reach of it.
    pub covered: f64,
    /// The share of the model's surface farther than the limit from the scan (a place with no
    /// scan within reach among them): a feature made up, however small beside the whole.
    pub beyond: f64,
    /// Over the places with scan within reach: the largest distance and the root mean square.
    pub max: f64,
    pub rms: f64,
    /// How many places were measured.
    pub places: usize,
    /// The place farthest from the scan: one with no scan within reach when there is any, else
    /// the one at `max`.
    pub farthest_at: Option<Vec3>,
    /// The share of the model's surface the scan cannot bear out or deny: beyond the tolerance
    /// of the scan, with the scan's nearest place on its open rim (a hole, a side the scanner did
    /// not see). It is left out of what `within` is a share of, and of `beyond`, `max` and `rms`.
    pub unchecked: f64,
}

/// The open rim of a scan: the sides of its triangles that no other triangle shares, and their
/// ends. What lies past it the scanner did not see, so a model's surface there is not shown to be
/// right or wrong by the scan.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rim {
    /// Per triangle, a bit for each open side (side k runs from corner k to corner k + 1).
    sides: Vec<u8>,
    /// Per position, whether an open side ends there.
    ends: Vec<bool>,
}

impl Rim {
    /// The rim of the scan `positions`, `triangles`; positions at the same place are one point.
    pub fn of(positions: &[Vec3], triangles: &[[u32; 3]]) -> Rim {
        let one = crate::welded(positions);
        let at = |i: u32| one.get(i as usize).copied();
        // Each side by its two points, with the triangle and side it is: a side alone in its run is open.
        let mut all: Vec<(u64, u32)> = Vec::with_capacity(3 * triangles.len());
        for (t, tri) in triangles.iter().enumerate() {
            for k in 0..3 {
                if let (Some(a), Some(b)) = (at(tri[k]), at(tri[(k + 1) % 3]))
                    && a != b
                {
                    all.push(((u64::from(a.min(b)) << 32) | u64::from(a.max(b)), (t as u32) << 2 | k as u32));
                }
            }
        }
        all.sort_unstable();
        let mut sides = vec![0u8; triangles.len()];
        let mut open_at = vec![false; positions.len()];
        for run in all.chunk_by(|x, y| x.0 == y.0) {
            if let [(key, side)] = run {
                if let Some(bits) = sides.get_mut((side >> 2) as usize) {
                    *bits |= 1 << (side & 3);
                }
                for end in [(key >> 32) as usize, (key & 0xffff_ffff) as usize] {
                    if let Some(open) = open_at.get_mut(end) {
                        *open = true;
                    }
                }
            }
        }
        let ends = one.iter().map(|&i| open_at.get(i as usize).copied().unwrap_or(false)).collect();
        Rim { sides, ends }
    }

    /// The rim of the scan `mesh`.
    pub fn of_mesh(mesh: &Mesh) -> Rim {
        Rim::of(&mesh.positions, &mesh.triangles)
    }

    /// Whether the scan has an open rim at all.
    pub fn any(&self) -> bool {
        self.sides.iter().any(|bits| *bits != 0)
    }

    /// Whether the place of triangle `t` (`tri`, of `positions`) nearest `p` lies on the rim: on
    /// an open side of it, or at a corner an open side ends at.
    fn holds(&self, positions: &[Vec3], tri: [u32; 3], t: usize, p: Vec3) -> bool {
        let corner = |k: usize| positions.get(tri[k] as usize).copied();
        let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else { return false };
        let q = closest_on_triangle(p, a, b, c);
        // On a side or a corner the nearest place is there to rounding; inside, it is not.
        let near = 1e-9 * (1.0 + (b - a).len().max((c - a).len()));
        let at = [a, b, c];
        if let Some(k) = (0..3).find(|&k| q.dist(at[k]) <= near) {
            return self.ends.get(tri[k] as usize).copied().unwrap_or(false);
        }
        let bits = self.sides.get(t).copied().unwrap_or(0);
        (0..3).any(|k| {
            let (from, along) = (at[k], at[(k + 1) % 3] - at[k]);
            let share = ((q - from).dot(along) / along.dot(along)).clamp(0.0, 1.0);
            bits & (1 << k) != 0 && q.dist(from + along * share) <= near
        })
    }
}

/// A scan a model is measured against: its triangles, the tree over them and its open rim.
#[derive(Clone, Copy)]
pub struct Against<'a> {
    pub positions: &'a [Vec3],
    pub triangles: &'a [[u32; 3]],
    pub tree: &'a TriangleTree,
    pub rim: &'a Rim,
}

impl<'a> Against<'a> {
    /// The scan `mesh` with the `tree` over it and its `rim`.
    pub fn of(mesh: &'a Mesh, tree: &'a TriangleTree, rim: &'a Rim) -> Against<'a> {
        Against { positions: &mesh.positions, triangles: &mesh.triangles, tree, rim }
    }
}

/// The most places a model is measured at.
pub const MOST_PLACES: usize = 200_000;

/// A model's surface by how the scan bears it out, in mm² or as shares of the whole: the model
/// side of a verdict, which [`Borne`] gives as one share.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Side {
    /// The scan within the tolerance of it.
    pub within: f64,
    /// The scan near but off: beyond the tolerance, no farther than `far`. A face in the wrong
    /// place or of the wrong size, a round of another radius, a wall that should lean.
    pub near_off: f64,
    /// The scan farther than `far`, within reach: material of another shape than the part's.
    pub far_off: f64,
    /// No scan within reach at all: material the part does not have.
    pub no_scan: f64,
    /// Beyond the tolerance with the scan's nearest place on its open rim: the scan cannot say.
    pub unchecked: f64,
}

/// One face of the model read against the scan: [`Side`] in mm², and its place farthest from
/// the scan among those the scan can check, with how far.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceSide {
    pub face: u32,
    pub side: Side,
    pub worst_at: Vec3,
    pub worst: f64,
}

/// The model's surface (`places`, each with its face and the area it stands for) read against
/// the scan: the whole as shares that add up to 1, and each face in mm², the face with the most
/// area beyond the tolerance first. Read as [`borne_out`] reads it: the same places, the same
/// distances, the open rim's the same.
pub fn model_side(places: &[(Vec3, f64, u32)], scan: Against, tolerance: f64, far: f64, reach: f64) -> (Side, Vec<FaceSide>) {
    let open = scan.rim.any();
    let read: Vec<(f64, bool)> = crate::par::map(places.len(), |i| {
        let Some((d, t)) = places.get(i).and_then(|(p, _, _)| scan.tree.nearest(*p)) else { return (f64::INFINITY, false) };
        let past = open
            && d > tolerance
            && places.get(i).zip(scan.triangles.get(t as usize)).is_some_and(|((p, _, _), tri)| scan.rim.holds(scan.positions, *tri, t as usize, *p));
        (d, past)
    });
    let mut whole = Side::default();
    let mut faces: std::collections::BTreeMap<u32, FaceSide> = std::collections::BTreeMap::new();
    for ((at, area, face), (d, past)) in places.iter().zip(&read) {
        let entry = faces.entry(*face).or_insert(FaceSide { face: *face, side: Side::default(), worst_at: *at, worst: 0.0 });
        for side in [&mut whole, &mut entry.side] {
            let slot = if *past {
                &mut side.unchecked
            } else if *d <= tolerance {
                &mut side.within
            } else if *d <= far {
                &mut side.near_off
            } else if *d <= reach {
                &mut side.far_off
            } else {
                &mut side.no_scan
            };
            *slot += area;
        }
        if !*past && *d > entry.worst {
            (entry.worst_at, entry.worst) = (*at, *d);
        }
    }
    let all = whole.within + whole.near_off + whole.far_off + whole.no_scan + whole.unchecked;
    if all > 0.0 {
        for share in [&mut whole.within, &mut whole.near_off, &mut whole.far_off, &mut whole.no_scan, &mut whole.unchecked] {
            *share /= all;
        }
    }
    let off = |f: &FaceSide| f.side.near_off + f.side.far_off + f.side.no_scan;
    let mut faces: Vec<FaceSide> = faces.into_values().collect();
    faces.sort_by(|a, b| off(b).total_cmp(&off(a)).then(a.face.cmp(&b.face)));
    (whole, faces)
}

/// The share of `values` (a scan's distances from its model, NaN where too far to measure) that
/// are farther than `limit` or too far to measure, 0 to 1: what the model does not have, however
/// small beside the whole scan.
pub fn far_share(values: &[f32], limit: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().filter(|v| !(f64::from(v.abs()) <= limit)).count() as f64 / values.len() as f64
}

/// What share of a scan lies within `tolerance` of its model and beyond `far`, by area: each point
/// stands for a third of its triangles' area. Counted point by point, a CAD mesh's long thin
/// triangles weighed as a tiny one's (T-LESS's CAD meshes: a face of one fan of slivers beside a
/// finely meshed round). A scan with no triangles (a point cloud) counts its points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shares {
    /// Of the points measured (within reach of the model).
    pub within: f64,
    /// Of the whole scan, the points too far to measure counted as not within.
    pub within_all: f64,
    /// Of the whole scan: farther than `far` or too far to measure.
    pub far_off: f64,
}

/// The area each of the scan's first `n` points stands for: a third of its triangles'. A scan
/// with no triangles (a point cloud) counts its points, 1 each.
pub(crate) fn point_areas(positions: &[Vec3], triangles: &[[u32; 3]], n: usize) -> Vec<f64> {
    let n = n.min(positions.len());
    let mut area = vec![0.0f64; n];
    for t in triangles {
        let [a, b, c] = t.map(|i| i as usize);
        if a >= n || b >= n || c >= n {
            continue;
        }
        let third = 0.5 * (positions[b] - positions[a]).cross(positions[c] - positions[a]).len() / 3.0;
        if third.is_finite() {
            area[a] += third;
            area[b] += third;
            area[c] += third;
        }
    }
    if !(area.iter().sum::<f64>() > 0.0) {
        area.iter_mut().for_each(|a| *a = 1.0);
    }
    area
}

/// [`Shares`] of the scan `positions`/`triangles` from its distances `values` (as [`measure`] gives
/// them, NaN where too far to measure).
pub fn shares(positions: &[Vec3], triangles: &[[u32; 3]], values: &[f32], tolerance: f64, far: f64) -> Shares {
    let n = positions.len().min(values.len());
    let area = point_areas(positions, triangles, n);
    let (mut all, mut measured, mut within, mut off) = (0.0, 0.0, 0.0, 0.0);
    for (v, a) in values[..n].iter().zip(&area) {
        let v = f64::from(*v);
        all += a;
        if v.is_finite() {
            measured += a;
            if v.abs() <= tolerance {
                within += a;
            }
        }
        if !(v.abs() <= far) {
            off += a;
        }
    }
    let of = |x: f64, total: f64| if total > 0.0 { x / total } else { 0.0 };
    Shares { within: of(within, measured), within_all: of(within, all), far_off: of(off, all) }
}

/// Places spread evenly over `model`'s surface, each with the area it stands for: every triangle
/// cut into n x n alike, n chosen so each piece is about a `most`th of the whole, a place at each
/// piece's middle. In a mesh of more triangles than `most`, the triangles smaller than a piece
/// are taken a run at a time, in the mesh's order and never across two faces: a place at the
/// middle of the triangle where the run reaches half its area, standing for all of it. So every
/// part of the surface is stood for by a place on it, however finely it is meshed (the middles of
/// evenly spaced triangles, each standing for its own area alone, read a share a point apart on
/// two meshes of one model). The same model gives the same places.
pub fn places(model: &Mesh, most: usize) -> Vec<(Vec3, f64)> {
    places_on_faces(model, most).into_iter().map(|(at, area, _)| (at, area)).collect()
}

/// [`places`], each with the model face it lies on ([`NO_FACE`] for a mesh that names none).
pub fn places_on_faces(model: &Mesh, most: usize) -> Vec<(Vec3, f64, u32)> {
    let most = most.max(1);
    let corners =
        |t: &[u32; 3]| Some([*model.positions.get(t[0] as usize)?, *model.positions.get(t[1] as usize)?, *model.positions.get(t[2] as usize)?]);
    let area = |[a, b, c]: [Vec3; 3]| 0.5 * (b - a).cross(c - a).len();
    let sound = |t: &[Vec3; 3]| area(*t) > 0.0 && area(*t).is_finite();
    let total: f64 = model.triangles.iter().filter_map(corners).filter(sound).map(area).sum();
    if !(total > 0.0) {
        return Vec::new();
    }
    let each = total / most as f64;
    let runs = model.triangles.len() > most;
    let faces = (model.tri_face.len() == model.triangles.len()).then_some(&model.tri_face);
    let mut out = Vec::with_capacity(2 * most);
    // The run of small triangles being gathered: its area, its triangles' middles and areas, its face.
    let mut run: (f64, Vec<(Vec3, f64)>, Option<u32>) = (0.0, Vec::new(), None);
    let close = |run: &mut (f64, Vec<(Vec3, f64)>, Option<u32>), out: &mut Vec<(Vec3, f64, u32)>| {
        let mut so_far = 0.0;
        let half = run.1.iter().find(|(_, a)| {
            so_far += a;
            so_far >= run.0 / 2.0
        });
        if let Some((middle, _)) = half.or(run.1.last()) {
            out.push((*middle, run.0, run.2.unwrap_or(NO_FACE)));
        }
        run.0 = 0.0;
        run.1.clear();
    };
    for (k, t) in model.triangles.iter().enumerate() {
        let Some([a, b, c]) = corners(t).filter(sound) else { continue };
        let whole = area([a, b, c]);
        let face = faces.and_then(|f| f.get(k)).copied();
        if runs && whole < each {
            if run.2 != face && !run.1.is_empty() {
                close(&mut run, &mut out);
            }
            run.2 = face;
            run.0 += whole;
            run.1.push(((a + b + c) / 3.0, whole));
            if run.0 >= each {
                close(&mut run, &mut out);
            }
            continue;
        }
        let n = ((whole / each).sqrt().ceil() as usize).clamp(1, MOST_ACROSS);
        let (u, v, piece) = ((b - a) / n as f64, (c - a) / n as f64, whole / (n * n) as f64);
        for i in 0..n {
            for j in 0..n - i {
                // The piece standing on the lattice point (i, j), and the one upside down beside it.
                let corner = a + u * i as f64 + v * j as f64;
                out.push((corner + (u + v) / 3.0, piece, face.unwrap_or(NO_FACE)));
                if i + j + 1 < n {
                    out.push((corner + (u + v) * (2.0 / 3.0), piece, face.unwrap_or(NO_FACE)));
                }
            }
        }
    }
    if !run.1.is_empty() {
        close(&mut run, &mut out);
    }
    out
}

/// The most pieces along a triangle's side: a model that is one vast triangle is still measured
/// at no more than about half a million places.
const MOST_ACROSS: usize = 1024;

/// `places` on the model (each with its area) measured to the scan `scan`: see [`Borne`].
pub fn borne_out(places: &[(Vec3, f64)], scan: Against, tolerance: f64, limit: f64, reach: f64) -> Borne {
    // Each place's distance to the scan, and whether the scan cannot speak for it: beyond the
    // tolerance, with the scan's nearest place on its open rim.
    let open = scan.rim.any();
    let read: Vec<(f64, bool)> = crate::par::map(places.len(), |i| {
        let Some((d, t)) = places.get(i).and_then(|(p, _)| scan.tree.nearest(*p)) else { return (f64::INFINITY, false) };
        let past = open
            && d > tolerance
            && places.get(i).zip(scan.triangles.get(t as usize)).is_some_and(|((p, _), tri)| scan.rim.holds(scan.positions, *tri, t as usize, *p));
        (d, past)
    });
    let (mut all, mut within, mut covered, mut beyond, mut squares, mut max, mut unchecked) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0_f64, 0.0);
    let (mut farthest, mut uncovered): (Option<usize>, Option<usize>) = (None, None);
    for (i, ((_, area), (d, past))) in places.iter().zip(&read).enumerate() {
        all += area;
        if *past {
            unchecked += area;
            if *d <= reach {
                covered += area;
            }
            continue;
        }
        if !(*d <= limit) {
            beyond += area;
        }
        if !(*d <= reach) {
            uncovered = uncovered.or(Some(i));
            continue;
        }
        covered += area;
        squares += area * d * d;
        if *d <= tolerance {
            within += area;
        }
        if *d > max || farthest.is_none() {
            (max, farthest) = (*d, Some(i));
        }
    }
    let share = |part: f64, of: f64| if of > 0.0 { part / of } else { 0.0 };
    let checked = all - unchecked;
    let measured = covered - places.iter().zip(&read).filter(|(_, (d, past))| *past && *d <= reach).map(|((_, a), _)| a).sum::<f64>();
    Borne {
        within: share(within, checked),
        covered: share(covered, all),
        beyond: share(beyond, all),
        max,
        rms: if measured > 0.0 { (squares / measured).sqrt() } else { 0.0 },
        places: places.len(),
        farthest_at: uncovered.or(farthest).and_then(|i| places.get(i)).map(|(p, _)| *p),
        unchecked: share(unchecked, all),
    }
}

/// A place on the colour scale (-1 to 1) put on one of `bands` steps each side of within, the step
/// it reaches into; 0 bands leaves it as it is (a smooth scale). Within stays within.
pub fn banded(s: f64, bands: u32) -> f64 {
    if bands == 0 || s == 0.0 || !s.is_finite() {
        return s;
    }
    let n = f64::from(bands);
    s.signum() * ((s.abs() * n).ceil() / n).min(1.0)
}

/// The share of `surface`'s area on the faces `on` holds (0 for a mesh of no area).
pub fn share_on_faces(surface: &solidcraft_geom::Mesh, on: impl Fn(u32) -> bool) -> f64 {
    let (mut held, mut all) = (0.0, 0.0);
    for (t, face) in surface.triangles.iter().zip(&surface.tri_face) {
        let Some([a, b, c]) = surface.tri(t) else { continue };
        let area = (b - a).cross(c - a).len() / 2.0;
        if area.is_finite() {
            all += area;
            if on(*face) {
                held += area;
            }
        }
    }
    if all > 0.0 { held / all } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use cad_geom::det::DetMath as _;
    /// A model of four squares of 4 mm² each over a closed box 10 across as the scan: one on its
    /// top, one 0.2 above it, one 0.6 above and one 5 above. At a tolerance of 0.1, far 0.3 and
    /// reach 2 they are within, near but off, far off and with no scan near: a quarter each, and
    /// each face its own 4 mm².
    #[test]
    fn the_model_side_is_read_by_face_and_by_how_far_the_scan_is() {
        use super::*;
        let corner =
            |i: usize| Vec3::new(if i & 1 == 0 { 0.0 } else { 10.0 }, if i & 2 == 0 { 0.0 } else { 10.0 }, if i & 4 == 0 { 0.0 } else { 10.0 });
        let scan_positions: Vec<Vec3> = (0..8).map(corner).collect();
        let scan_triangles: Vec<[u32; 3]> =
            vec![[0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]];
        let scan = Mesh { positions: scan_positions, triangles: scan_triangles, ..Default::default() };
        let mut model = Mesh::default();
        for (face, up) in [10.0, 10.2, 10.6, 15.0].into_iter().enumerate() {
            let base = model.positions.len() as u32;
            model.positions.extend([Vec3::new(4.0, 4.0, up), Vec3::new(6.0, 4.0, up), Vec3::new(6.0, 6.0, up), Vec3::new(4.0, 6.0, up)]);
            model.triangles.extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
            model.tri_face.extend([face as u32, face as u32]);
        }
        let places = places_on_faces(&model, 64);
        let (tree, rim) = (TriangleTree::new(&scan), Rim::of_mesh(&scan));
        let (whole, faces) = model_side(&places, Against::of(&scan, &tree, &rim), 0.1, 0.3, 2.0);
        for share in [whole.within, whole.near_off, whole.far_off, whole.no_scan] {
            assert!((share - 0.25).abs() < 1e-9, "{whole:?}");
        }
        assert_eq!(whole.unchecked, 0.0);
        let of = |face: u32| faces.iter().find(|f| f.face == face).map(|f| f.side).unwrap();
        assert!((of(0).within - 4.0).abs() < 1e-9 && (of(1).near_off - 4.0).abs() < 1e-9, "{faces:?}");
        assert!((of(2).far_off - 4.0).abs() < 1e-9 && (of(3).no_scan - 4.0).abs() < 1e-9, "{faces:?}");
        assert_eq!(faces.last().map(|f| f.face), Some(0), "the face with nothing off comes last");
        assert!((faces.iter().find(|f| f.face == 2).unwrap().worst - 0.6).abs() < 1e-9);
    }

    /// A plate of two triangles beside a fan of a hundred tiny ones the same area all told, the
    /// fan's points off the model: by points, nearly all of the scan is off; by area, half.
    #[test]
    fn shares_weigh_each_point_by_its_area() {
        use super::*;
        let mut positions = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(10.0, 10.0, 0.0), Vec3::new(0.0, 10.0, 0.0)];
        let mut triangles = vec![[0u32, 1, 2], [0, 2, 3]];
        let mut values = vec![0.0f32; 4];
        // The fan: a 10 × 10 square at x 20…30 in 10 × 10 cells, every point 1 mm off.
        let base = positions.len() as u32;
        for j in 0..=10 {
            for i in 0..=10 {
                positions.push(Vec3::new(20.0 + f64::from(i), f64::from(j), 0.0));
                values.push(1.0);
            }
        }
        for j in 0..10u32 {
            for i in 0..10u32 {
                let k = base + j * 11 + i;
                triangles.push([k, k + 1, k + 12]);
                triangles.push([k, k + 12, k + 11]);
            }
        }
        let s = shares(&positions, &triangles, &values, 0.1, 0.5);
        assert!((s.within_all - 0.5).abs() < 1e-9 && (s.far_off - 0.5).abs() < 1e-9, "{s:?}");
        let by_points = values.iter().filter(|v| v.abs() <= 0.1).count() as f64 / values.len() as f64;
        assert!(by_points < 0.04, "{by_points}");
        // A point cloud (no triangles) counts its points.
        assert!((shares(&positions, &[], &values, 0.1, 0.5).within_all - by_points).abs() < 1e-12);
    }

    /// A hollow part's chamber: its floor at z = 0 facing up into it and its roof at z = 20 facing
    /// down into it, and a scan patch 1 mm above the floor facing down (a blob a depth camera left
    /// inside, its underside). The patch is outside the material, 1 mm from the floor: it reads 1
    /// above, not 19 to the roof that faces its way across the chamber (regions on a hollow part came
    /// out about 20 deep, on the roof's side).
    #[test]
    fn a_blob_in_a_chamber_is_measured_to_the_nearest_surface() {
        use super::*;
        let model = Mesh {
            positions: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0),
                Vec3::new(20.0, 20.0, 0.0),
                Vec3::new(0.0, 20.0, 0.0),
                Vec3::new(0.0, 0.0, 20.0),
                Vec3::new(20.0, 0.0, 20.0),
                Vec3::new(20.0, 20.0, 20.0),
                Vec3::new(0.0, 20.0, 20.0),
            ],
            // The floor facing up, the roof facing down.
            triangles: vec![[0, 1, 2], [0, 2, 3], [4, 6, 5], [4, 7, 6]],
            ..Mesh::default()
        };
        let cells = 10u32;
        let index = |i: u32, j: u32| i * (cells + 1) + j;
        let positions: Vec<Vec3> =
            (0..=cells).flat_map(|i| (0..=cells).map(move |j| Vec3::new(8.0 + 0.4 * f64::from(i), 8.0 + 0.4 * f64::from(j), 1.0))).collect();
        let mut triangles = Vec::new();
        for i in 0..cells {
            for j in 0..cells {
                // Facing down.
                triangles.push([index(i, j), index(i + 1, j + 1), index(i + 1, j)]);
                triangles.push([index(i, j), index(i, j + 1), index(i + 1, j + 1)]);
            }
        }
        let d = measure(&positions, &model, 0.05, 30.0);
        let model = std::sync::Arc::new(model);
        // Read from the model itself, the numbers are those of a tree with its own copy.
        assert_eq!(measure_over(&positions, &model, 0.05, 30.0), d);
        let faced = facing(&positions, &triangles, &model, &d.values, 0.05, 30.0);
        assert!(faced.iter().all(|v| (f64::from(*v) - 1.0).abs() < 1e-6), "{:?}", &faced[..5]);
        let regions = beyond(&positions, &triangles, &faced, 0.05).regions;
        assert!(regions.iter().all(|r| !r.below && (r.deepest - 1.0).abs() < 1e-6), "{regions:?}");
    }

    /// A floor with a slot beside it (the slot's wall goes down from the floor's edge), and a scan
    /// of it worn 2 deep in a strip along that edge, rising back to the floor. The nearest of the model to the worn
    /// points by the edge is the slot's wall, half a millimetre away, so the volume read by the
    /// nearest surface is far short; read to the face the scan faces (the floor) it is the strip's.
    #[test]
    fn wear_beside_a_wall_is_measured_to_the_face_it_left() {
        use super::*;
        let model = Mesh {
            positions: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0),
                Vec3::new(20.0, 20.0, 0.0),
                Vec3::new(0.0, 20.0, 0.0),
                Vec3::new(0.0, 0.0, -10.0),
                Vec3::new(0.0, 20.0, -10.0),
            ],
            // The floor facing up, and the slot's wall at x = 0 facing the slot (-x).
            triangles: vec![[0, 1, 2], [0, 2, 3], [0, 3, 5], [0, 5, 4]],
            ..Mesh::default()
        };
        let cells = 80u32;
        let at = |i: u32, j: u32| {
            let (x, y) = (0.25 + 19.5 * f64::from(i) / f64::from(cells), 0.25 + 19.5 * f64::from(j) / f64::from(cells));
            // Worn 2 deep by the slot, rising back to the floor between x = 3 and x = 6.
            Vec3::new(x, y, -2.0 * ((6.0 - x) / 3.0).clamp(0.0, 1.0))
        };
        let index = |i: u32, j: u32| i * (cells + 1) + j;
        let positions: Vec<Vec3> = (0..=cells).flat_map(|i| (0..=cells).map(move |j| at(i, j))).collect();
        let mut triangles = Vec::new();
        for i in 0..cells {
            for j in 0..cells {
                triangles.push([index(i, j), index(i + 1, j), index(i + 1, j + 1)]);
                triangles.push([index(i, j), index(i + 1, j + 1), index(i, j + 1)]);
            }
        }
        let d = measure(&positions, &model, 0.05, 10.0);
        let by_nearest = beyond(&positions, &triangles, &d.values, 0.05).volume_below;
        let model = std::sync::Arc::new(model);
        // Read from the model itself, the numbers are those of a tree with its own copy.
        assert_eq!(measure_over(&positions, &model, 0.05, 10.0), d);
        let faced = facing(&positions, &triangles, &model, &d.values, 0.05, 10.0);
        let by_face = beyond(&positions, &triangles, &faced, 0.05).volume_below;
        // What was worn off: under each cell of the floor, its area times its corners' mean depth.
        let cell = (19.5 / f64::from(cells)).det_powi(2);
        let worn: f64 = (0..cells)
            .flat_map(|i| (0..cells).map(move |j| (i, j)))
            .map(|(i, j)| -cell * (at(i, j).z + at(i + 1, j).z + at(i + 1, j + 1).z + at(i, j + 1).z) / 4.0)
            .sum();
        assert!((by_face - worn).abs() < 0.03 * worn, "{by_face} against the {worn} worn off");
        assert!(by_nearest < 0.85 * worn, "the wall is nearer than the floor by the edge: {by_nearest} of {worn}");
        // Away from any wall the two are one: those points keep their values.
        assert!(positions.iter().zip(d.values.iter().zip(&faced)).filter(|(p, _)| p.x > 3.0).all(|(_, (a, b))| a == b));
    }

    /// A flat 40 × 40 scan with a dent 1.5 deep over a round patch of radius 8, against the flat
    /// model: the volume lost is the dent's (π R² D / 2 for its parabolic bowl), one region below
    /// the model, deepest at its middle; nothing above. The scan is open, and so is the model.
    #[test]
    fn a_dents_volume_and_region_are_read_off_an_open_scan() {
        use super::*;
        let (n, size, radius, depth) = (160u32, 40.0, 8.0, 1.5);
        let at = |i: u32, j: u32| {
            let (x, y) = (size * f64::from(i) / f64::from(n) - size / 2.0, size * f64::from(j) / f64::from(n) - size / 2.0);
            let r = x.det_hypot(y) / radius;
            Vec3::new(x, y, if r < 1.0 { -depth * (1.0 - r * r) } else { 0.0 })
        };
        let index = |i: u32, j: u32| i * (n + 1) + j;
        let positions: Vec<Vec3> = (0..=n).flat_map(|i| (0..=n).map(move |j| at(i, j))).collect();
        let mut triangles = Vec::new();
        for i in 0..n {
            for j in 0..n {
                triangles.push([index(i, j), index(i + 1, j), index(i + 1, j + 1)]);
                triangles.push([index(i, j), index(i + 1, j + 1), index(i, j + 1)]);
            }
        }
        let half = size / 2.0;
        let model = Mesh {
            positions: vec![Vec3::new(-half, -half, 0.0), Vec3::new(half, -half, 0.0), Vec3::new(half, half, 0.0), Vec3::new(-half, half, 0.0)],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            ..Mesh::default()
        };
        let d = measure(&positions, &model, 0.05, 10.0);
        let found = beyond(&positions, &triangles, &d.values, 0.05);
        let expected = std::f64::consts::PI * radius * radius * depth / 2.0;
        assert!((found.volume_below - expected).abs() < 0.02 * expected, "{} against {expected}", found.volume_below);
        assert!(found.volume_above == 0.0 && found.area_above == 0.0, "{found:?}");
        assert_eq!(found.regions.len(), 1, "{:?}", found.regions);
        let dent = found.regions[0];
        assert!(dent.below && (dent.deepest - depth).abs() < 1e-6 && positions[dent.at].x.det_hypot(positions[dent.at].y) < 1e-9, "{dent:?}");
        let patch = std::f64::consts::PI * radius * radius;
        assert!((dent.area - patch).abs() < 0.1 * patch && (dent.volume - found.volume_below).abs() < 1e-9, "{dent:?}");
        // Two dents apart are two regions, the larger volume first.
        let mut twice = positions.clone();
        for p in &mut twice {
            let r = (p.x - 14.0).det_hypot(p.y - 14.0) / 3.0;
            if r < 1.0 {
                p.z = -0.6 * (1.0 - r * r);
            }
        }
        let d = measure(&twice, &model, 0.05, 10.0);
        let found = beyond(&twice, &triangles, &d.values, 0.05);
        assert_eq!(found.regions.len(), 2, "{:?}", found.regions);
        assert!(found.regions[0].volume > found.regions[1].volume && (found.regions[1].deepest - 0.6).abs() < 0.02, "{:?}", found.regions);
    }

    use super::*;

    /// A closed box mesh from `lo` to `hi`, wound outward.
    /// A mesh of more triangles than places: the places stand for the whole surface between
    /// them, each on its own face, and two meshes of one surface read the same share of it.
    #[test]
    fn places_on_a_fine_mesh_stand_for_all_of_its_surface() {
        // A 10 x 10 square in z = 0 (face 0) and one beside it in z = 1 (face 1), each cut n x n.
        let squares = |n: usize| {
            let mut m = Mesh::default();
            for (face, z) in [(0u32, 0.0), (1, 1.0)] {
                let h = 10.0 / n as f64;
                for i in 0..n {
                    for j in 0..n {
                        let base = m.positions.len() as u32;
                        let (x, y) = (i as f64 * h + 20.0 * z, j as f64 * h);
                        m.positions.extend([Vec3::new(x, y, z), Vec3::new(x + h, y, z), Vec3::new(x + h, y + h, z), Vec3::new(x, y + h, z)]);
                        m.triangles.extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
                        m.tri_face.extend([face, face]);
                    }
                }
            }
            m
        };
        let share_left_of = |m: &Mesh, x: f64| {
            let places = places(m, 500);
            assert!(places.len() <= 1100, "{}", places.len());
            let all: f64 = places.iter().map(|(_, a)| a).sum();
            assert!((all - 200.0).abs() < 1e-6, "all the surface stood for: {all}");
            // No place stands for a run across the two faces.
            assert!(places.iter().all(|(p, _)| p.z == 0.0 || p.z == 1.0));
            let on_first: f64 = places.iter().filter(|(p, _)| p.z == 0.0).map(|(_, a)| a).sum();
            assert!((on_first - 100.0).abs() < 1e-6, "{on_first}");
            places.iter().filter(|(p, _)| p.z == 0.0 && p.x < x).map(|(_, a)| a).sum::<f64>() / 100.0
        };
        let (coarse, fine) = (share_left_of(&squares(40), 3.3), share_left_of(&squares(97), 3.3));
        assert!((coarse - 0.33).abs() < 0.03 && (fine - 0.33).abs() < 0.03, "{coarse} {fine}");
    }

    fn box_mesh(lo: Vec3, hi: Vec3) -> Mesh {
        let p = |i: u32| Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
        let triangles =
            vec![[0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]];
        Mesh { positions: (0..8).map(p).collect(), triangles, ..Mesh::default() }
    }

    #[test]
    fn points_outside_are_above_inside_below_and_far_ones_left_out() {
        let model = box_mesh(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0));
        let points = [Vec3::new(5.0, 5.0, 10.2), Vec3::new(5.0, 5.0, 9.95), Vec3::new(5.0, 5.0, 10.05), Vec3::new(5.0, 5.0, 40.0)];
        let d = measure(&points, &model, 0.1, 5.0);
        assert!((d.values[0] - 0.2).abs() < 1e-6 && (d.values[1] + 0.05).abs() < 1e-6, "{:?}", d.values);
        assert!(d.values[3].is_nan(), "beyond the reach");
        assert_eq!((d.measured, d.unmatched), (3, 1));
        assert!((d.max_above - 0.2).abs() < 1e-6 && (d.max_below + 0.05).abs() < 1e-6);
        assert!((d.within - 2.0 / 3.0).abs() < 1e-9, "the 0.05 below and the 0.05 above are within 0.1");
        assert_eq!(scale(0.05, 0.1, 0.5), Some(0.0));
        assert!(scale(0.3, 0.1, 0.5).is_some_and(|s| (s - 0.5).abs() < 1e-6));
        assert_eq!(scale(-0.9, 0.1, 0.5), Some(-1.0));
        assert_eq!(scale(f32::NAN, 0.1, 0.5), None);
        assert_eq!((d.max_above_at, d.max_below_at), (Some(0), Some(1)), "the 0.2 above and the 0.05 below");
    }

    /// A box against a scan of all of it but its top: the top lies past the scan's open rim, so
    /// the scan cannot say whether it is there (unchecked) and all it can check is within. Against
    /// a scan of the whole box every place has the scan on it, and a top the whole scan does not
    /// have is not borne out.
    #[test]
    fn a_model_face_past_the_scans_rim_is_unchecked_and_one_the_scan_denies_is_not_borne_out() {
        let model = box_mesh(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0));
        let spread = places(&model, 6000);
        let area: f64 = spread.iter().map(|(_, a)| a).sum();
        assert!((area - 600.0).abs() < 1e-9, "the places stand for the whole surface: {area}");
        assert!(spread.len() >= 6000 && spread.len() < 7000, "{}", spread.len());
        assert_eq!(places(&model, 6000), spread, "the same places each time");
        fn against(mesh: &Mesh, places: &[(Vec3, f64)]) -> Borne {
            let (tree, rim) = (TriangleTree::new(mesh), Rim::of(&mesh.positions, &mesh.triangles));
            borne_out(places, Against { positions: &mesh.positions, triangles: &mesh.triangles, tree: &tree, rim: &rim }, 0.1, 0.5, 2.0)
        }
        let whole = against(&model, &spread);
        assert!((whole.within - 1.0).abs() < 1e-12 && (whole.covered - 1.0).abs() < 1e-12 && whole.max < 1e-9 && whole.unchecked == 0.0, "{whole:?}");
        // The scan: the box's bottom and four sides, a tray open where the model's top is.
        let mut open = model.clone();
        open.triangles.retain(|t| !t.iter().all(|&i| open.positions[i as usize].z == 10.0));
        let partly = against(&open, &spread);
        // Of the top (100 of 600), the strip within 0.1 of a side's rim has the scan within the
        // tolerance: 100 - 9.8 * 9.8 = 3.96. The rest has the tray's rim nearest: the scan does
        // not say whether a top is there, so it is unchecked, and every place checked is within.
        // The places are some 0.4 apart, so they find between none and all of that strip.
        assert!(partly.unchecked > 96.04 / 600.0 - 1e-9 && partly.unchecked < 100.0 / 600.0 + 1e-9, "{partly:?}");
        assert!((partly.within - 1.0).abs() < 1e-12 && partly.beyond == 0.0 && partly.max <= 0.1, "{partly:?}");
        assert!((partly.covered - (500.0 + 64.0) / 600.0).abs() < 0.01, "{partly:?}");
        // The same top standing 1 mm above a scan of the whole box is material the part does not
        // have: the scan's nearest place is its own top, not a rim, and the top is not within.
        let raised: Vec<(Vec3, f64)> = spread.iter().map(|(p, a)| (if p.z == 10.0 { *p + Vec3::new(0.0, 0.0, 1.0) } else { *p }, *a)).collect();
        let made_up = against(&model, &raised);
        assert!(
            made_up.unchecked == 0.0 && (made_up.within - 500.0 / 600.0).abs() < 1e-9 && (made_up.beyond - 100.0 / 600.0).abs() < 1e-9,
            "{made_up:?}"
        );
        assert!(made_up.farthest_at.is_some_and(|p| (p.z - 11.0).abs() < 1e-9), "{made_up:?}");
        // Over the open tray the raised top is past the rim all over.
        assert!(against(&open, &raised).unchecked > 0.16, "{:?}", against(&open, &raised));
        assert!((far_share(&[0.1, -0.6, f32::NAN, 0.5], 0.5) - 0.5).abs() < 1e-12 && far_share(&[], 0.5) == 0.0);
        assert_eq!(against(&model, &[]).places, 0);
    }

    #[test]
    fn the_spread_leaves_out_the_stray_few() {
        // 99 points 0.01 … 0.99 mm off and one stray 50 mm: 99 % of them lie within 0.99.
        let mut v: Vec<f32> = (1..=99).map(|i| i as f32 / 100.0 * if i % 2 == 0 { 1.0 } else { -1.0 }).collect();
        v.push(50.0);
        v.push(f32::NAN);
        assert!((spread(&v, AUTO_SHARE).unwrap() - 0.99).abs() < 1e-6);
        assert_eq!(spread(&v, 1.0), Some(50.0));
        assert_eq!(spread(&[f32::NAN], 0.5), None);
        assert_eq!(spread(&[], 0.5), None);
        assert_eq!(spread(&[0.3], f64::NAN), None);
    }

    #[test]
    fn bands_step_the_scale_and_leave_within_alone() {
        assert_eq!(banded(0.0, 4), 0.0);
        assert_eq!(banded(0.1, 4), 0.25);
        assert_eq!(banded(0.25, 4), 0.25);
        assert_eq!(banded(-0.26, 4), -0.5);
        assert_eq!(banded(1.0, 4), 1.0);
        assert_eq!(banded(0.37, 0), 0.37, "no bands: smooth");
        assert!(banded(f64::NAN, 3).is_nan());
    }

    #[test]
    fn measure_hybrid_keeps_open_sheet_missing_positive_and_solid_interior_negative() {
        let solid = box_mesh(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0));
        // Open sheet lying on z = 10 over x in [10, 20] (top of a missing right-hand wing).
        let open_up = Mesh {
            positions: vec![
                Vec3::new(10.0, 0.0, 10.0),
                Vec3::new(20.0, 0.0, 10.0),
                Vec3::new(20.0, 10.0, 10.0),
                Vec3::new(10.0, 10.0, 10.0),
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            ..Default::default()
        };
        let mut open_down = open_up.clone();
        for t in &mut open_down.triangles {
            t.swap(1, 2);
        }
        let pts = vec![
            Vec3::new(15.0, 5.0, 10.0), // on open sheet -> covered (~0)
            Vec3::new(15.0, 5.0, 0.0),  // unmodeled underside behind open sheet -> positive (missing!)
            Vec3::new(5.0, 5.0, 5.0),   // inside closed solid -> negative (extra!)
            Vec3::new(5.0, 5.0, 15.0),  // above closed solid -> positive (missing!)
        ];
        for sheet in [&open_up, &open_down] {
            let d = measure_hybrid(&pts, Some(&solid), Some(sheet), 0.2, f64::INFINITY);
            assert!(d[0].abs() < 1e-5, "covered by sheet: {d:?}");
            assert!(d[1] > 4.9, "behind open sheet must be positive (missing), not negative: {d:?}");
            assert!(d[2] < -4.9, "inside closed solid must stay negative (extra): {d:?}");
            assert!(d[3] > 4.9, "outside solid must be positive (missing): {d:?}");
            // Open sheet alone (no solid): every point is non-negative.
            let alone = measure_hybrid(&pts, None, Some(sheet), 0.2, f64::INFINITY);
            assert!(alone[0].abs() < 1e-5 && alone[1] > 9.9 && alone[2] > 4.9 && alone[3] > 4.9, "{alone:?}");
        }
    }
}
