//! How far a scan is from the model built from it: each scan point's signed distance to the
//! model's surface (outside positive), and what the distances add up to. The model is given as a
//! fine mesh of its surface, wound outward, as Compare Bodies measures one.

use solidcore_record::Vec3;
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

fn measure_with(points: &[Vec3], model: &Mesh, tree: &TriangleTree, tolerance: f64, reach: f64) -> Deviation {
    // A whole scan's points (tens of millions when a selection reads every triangle) are measured
    // across the threads; each point on its own, so the order and the answer do not change.
    let values: Vec<f32> = crate::par::map(points.len(), |i| {
        let Some(&p) = points.get(i) else { return f32::NAN };
        // Of triangles exactly as near, the first in the model, as a model read a piece at a time
        // takes it ([`read_in_pieces`]).
        let Some((d2, t)) = tree.nearest2_first(p) else { return f32::NAN };
        let distance = d2.sqrt();
        if !(distance <= reach) {
            return f32::NAN;
        }
        let sign = side_of(model, t, p);
        (sign * distance) as f32
    });
    summed(values, tolerance)
}

/// Which side of the model's triangle `t` the point `p` is: -1 behind it (inside), else 1.
fn side_of(model: &Mesh, t: u32, p: Vec3) -> f64 {
    model
        .triangles
        .get(t as usize)
        .and_then(|&[a, b, c]| Some([*model.positions.get(a as usize)?, *model.positions.get(b as usize)?, *model.positions.get(c as usize)?]))
        .and_then(|[a, b, c]| {
            let normal = (b - a).cross(c - a).normalized()?;
            let off = p - closest_on_triangle(p, a, b, c);
            Some(if off.dot(normal) < 0.0 { -1.0 } else { 1.0 })
        })
        .unwrap_or(1.0)
}

/// What the distances `values` add up to ([`Deviation`]).
fn summed(values: Vec<f32>, tolerance: f64) -> Deviation {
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
    Deviation {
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
    }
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
    if !values[..n].iter().any(|v| is_beyond(*v, tolerance)) {
        return values.to_vec();
    }
    let normals = scan_normals(positions, triangles, n);
    let ways = ways();
    let corner = |i: u32| model.positions.get(i as usize).copied();
    let face = |t: &[u32; 3]| Some([corner(t[0])?, corner(t[1])?, corner(t[2])?]);
    // Each way's triangles by their place in the model, and its tree reading them from the model
    // itself: a copy of each way's triangles and of their corners was 100 bytes a triangle more.
    let mut sorted: Vec<Vec<u32>> = vec![Vec::new(); ways.len()];
    for (k, t) in model.triangles.iter().enumerate() {
        let Some(way) = face(t).and_then(|c| way_of(&ways, c)) else { continue };
        let Ok(k) = u32::try_from(k) else { continue };
        sorted[way].push(k);
    }
    let trees: Vec<Option<TriangleTree>> =
        sorted.iter().map(|faces| (!faces.is_empty()).then(|| TriangleTree::over_some(model.clone(), faces))).collect();
    drop(sorted);
    let faced = |i: usize| {
        let Some(normal) = normals[i].normalized() else { return values[i] };
        let p = positions[i];
        let found = ways.iter().zip(&trees).filter(|(way, _)| way.dot(normal) >= SAME_WAY).map(|(_, tree)| {
            let (d2, t) = tree.as_ref().and_then(|tree| tree.nearest2_first(p))?;
            Some((d2.sqrt(), model.triangles.get(t as usize).and_then(face).map_or(0.0, |c| square_side(p, c))))
        });
        faced_from(values[i], found, tolerance, reach)
    };
    spread_out(values, triangles, n, tolerance, faced)
}

/// Whether a distance is beyond the tolerance.
fn is_beyond(v: f32, tolerance: f64) -> bool {
    v.is_finite() && f64::from(v.abs()) > tolerance
}

/// The scan's normal at each of its first `n` points: its triangles', by their areas.
fn scan_normals(positions: &[Vec3], triangles: &[[u32; 3]], n: usize) -> Vec<Vec3> {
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
    normals
}

/// The 26 ways the model's faces are sorted by: along the axes, the edges and the corners of a cube.
fn ways() -> Vec<Vec3> {
    (-1..=1)
        .flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| Vec3::new(f64::from(x), f64::from(y), f64::from(z)))))
        .filter_map(|v| v.normalized())
        .collect()
}

/// Which of `ways` a triangle faces most nearly (`None` for one with no normal).
fn way_of(ways: &[Vec3], [a, b, c]: [Vec3; 3]) -> Option<usize> {
    let normal = (b - a).cross(c - a).normalized()?;
    (0..ways.len()).max_by(|&i, &j| ways[i].dot(normal).total_cmp(&ways[j].dot(normal)))
}

/// Which side of the model triangle `[a, b, c]` the point `p` is, as 1 or -1, when it lies square
/// off it (within [`SQUARE_OFF`]); 0 when it does not, or the triangle has no normal. Only a face
/// the point lies square off counts, as a dent's floor lies under the face the material left. One
/// reached past its edge is another part of the surface facing that way: a thin slab's rim corner,
/// its normal halfway between the top and the side, found a patch 1.9 mm along the rim that way,
/// six times the slab's thickness, where the nearest surface was 0.16 mm off.
fn square_side(p: Vec3, [a, b, c]: [Vec3; 3]) -> f64 {
    let Some(m) = (b - a).cross(c - a).normalized() else { return 0.0 };
    let off = p - closest_on_triangle(p, a, b, c);
    if off.len() > 1e-9 && off.dot(m).abs() < SQUARE_OFF * off.len() {
        return 0.0;
    }
    if off.dot(m) < 0.0 { -1.0 } else { 1.0 }
}

/// A point's distance as [`facing`] reads it: `value` (its distance from the nearest of the
/// model's surface), or the distance to the nearest face facing its way, from `found`: for each of
/// the ways it faces, in order, the nearest face that way (its distance, and its side from
/// [`square_side`]), `None` where the model has none.
fn faced_from(value: f32, found: impl Iterator<Item = Option<(f64, f64)>>, tolerance: f64, reach: f64) -> f32 {
    let mut best: Option<(f64, f64)> = None;
    for (distance, side) in found.flatten() {
        if !(distance <= reach) || best.is_some_and(|(d, _)| d <= distance) || side == 0.0 {
            continue;
        }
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
}

/// `values` with the points beyond the tolerance read by `faced`, then round after round the points
/// next to one that came out beyond it.
fn spread_out(values: &[f32], triangles: &[[u32; 3]], n: usize, tolerance: f64, faced: impl Fn(usize) -> f32 + Sync + Send) -> Vec<f32> {
    let mut out = values.to_vec();
    let mut done = vec![false; n];
    let mut front: Vec<usize> = (0..n).filter(|&i| is_beyond(values[i], tolerance)).collect();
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
            if is_beyond(value, tolerance) {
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

/// What a verdict reads of the model ([`read_in_pieces`]): the scan's distances from it as
/// [`measure`] gives them, each point's as [`facing`] reads it, and places on it as [`places`]
/// spreads them.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub deviation: Deviation,
    pub faced: Vec<f32>,
    pub places: Vec<(Vec3, f64)>,
}

/// [`measure`], [`facing`] and [`places`] of a model given a piece at a time: `piece(k)` for each
/// `k` below `pieces` is the next piece of its mesh, the pieces' triangles one after another being
/// the model's in its order (`expected` of them, if known). A model meshed fine for a verdict (a
/// 4 m wrap within a micron) took 21 GB as one mesh and its trees; a piece is meshed, measured and
/// dropped. Each point takes the nearest over the pieces, so the numbers are those of the whole
/// mesh; only a point exactly as far from two triangles in different pieces may take its side from
/// the other. `piece` is asked for each piece once, or twice when some of the scan lies beyond the
/// tolerance (for [`facing`]) or `expected` was not the count.
#[allow(clippy::too_many_arguments)]
pub fn read_in_pieces(
    positions: &[Vec3],
    triangles: &[[u32; 3]],
    pieces: usize,
    piece: &dyn Fn(usize) -> Option<Mesh>,
    expected: Option<usize>,
    tolerance: f64,
    reach: f64,
    most: usize,
) -> Read {
    let n = positions.len();
    let most = most.max(1);
    // Each point's nearest squared distance so far, that triangle's place in the model (of those
    // exactly as near, the first, as [`measure`] takes it) and the point's side of it.
    let mut near: Vec<(f64, usize, f64)> = vec![(f64::INFINITY, usize::MAX, 1.0); n];
    let mut kept: Vec<[Vec3; 3]> = Vec::new();
    let guess = expected.map(|t| t.div_ceil(most).max(1));
    let mut total = 0usize;
    for k in 0..pieces {
        let Some(m) = piece(k) else { continue };
        if let Some(stride) = guess {
            kept_every(&m, total, stride, &mut kept);
        }
        total += m.triangles.len();
        let Some(bounds) = bounds_of(&m.positions) else { continue };
        let tree = TriangleTree::new(&m);
        let from = total - m.triangles.len();
        crate::par::each_mut(&mut near, |i, (best2, first, side)| {
            let Some(&p) = positions.get(i) else { return };
            if !p.is_finite() || box_dist2(bounds, p) > *best2 {
                return;
            }
            if let Some((d2, t)) = tree.nearest2_first(p)
                && (d2 < *best2 || (d2 == *best2 && from + (t as usize) < *first))
            {
                (*best2, *first, *side) = (d2, from + t as usize, side_of(&m, t, p));
            }
        });
    }
    let values: Vec<f32> = near
        .iter()
        .map(|&(d2, _, side)| {
            let d = d2.sqrt();
            if d <= reach { (side * d) as f32 } else { f32::NAN }
        })
        .collect();
    drop(near);
    let stride = total.div_ceil(most).max(1);
    let places_known = guess == Some(stride);
    if !places_known {
        kept.clear();
    }
    let any_beyond = values.iter().any(|v| is_beyond(*v, tolerance));
    // The ways each point faces, for the points [`facing`] may read: (point, way, the nearest face
    // that way so far, its side from [`square_side`]).
    let normals = if any_beyond { scan_normals(positions, triangles, n) } else { Vec::new() };
    let ways = ways();
    let mut slots: Vec<(u32, u8, f64, usize, f64)> = Vec::new();
    for (i, normal) in normals.iter().enumerate() {
        let own = f64::from(values[i]);
        let (Some(normal), Ok(point)) = (normal.normalized(), u32::try_from(i)) else { continue };
        if own.is_finite() && own > tolerance {
            continue;
        }
        for (w, way) in ways.iter().enumerate() {
            if way.dot(normal) >= SAME_WAY {
                slots.push((point, w as u8, f64::INFINITY, usize::MAX, 0.0));
            }
        }
    }
    if !places_known || !slots.is_empty() {
        let mut at = 0usize;
        for k in 0..pieces {
            let Some(m) = piece(k) else { continue };
            if !places_known {
                kept_every(&m, at, stride, &mut kept);
            }
            let from = at;
            at += m.triangles.len();
            if slots.is_empty() {
                continue;
            }
            // Each way's triangles, in the model's order, and each one's place in the piece.
            let mut sorted: Vec<Vec<[u32; 3]>> = vec![Vec::new(); ways.len()];
            let mut place: Vec<Vec<usize>> = vec![Vec::new(); ways.len()];
            for (k, t) in m.triangles.iter().enumerate() {
                if let Some(w) = m.tri(t).and_then(|c| way_of(&ways, c)) {
                    sorted[w].push(*t);
                    place[w].push(k);
                }
            }
            let trees: Vec<Option<(TriangleTree, [Vec3; 2])>> = sorted
                .iter()
                .map(|tris| {
                    let corners: Vec<Vec3> = tris.iter().filter_map(|t| m.tri(t)).flatten().collect();
                    Some((TriangleTree::of(&m.positions, tris), bounds_of(&corners)?))
                })
                .collect();
            crate::par::each_mut(&mut slots, |_, (point, way, best2, first, side)| {
                let w = usize::from(*way);
                let (Some(Some((tree, bounds))), Some(&p)) = (trees.get(w), positions.get(*point as usize)) else { return };
                let gap = box_dist2(*bounds, p);
                if gap > *best2 || gap.sqrt() > reach {
                    return;
                }
                let Some((d2, t)) = tree.nearest2_first(p) else { return };
                let Some(at) = place.get(w).and_then(|p| p.get(t as usize)).map(|k| from + k) else { return };
                if d2 < *best2 || (d2 == *best2 && at < *first) {
                    (*best2, *first) = (d2, at);
                    *side = sorted.get(w).and_then(|tris| m.tri(tris.get(t as usize)?)).map_or(0.0, |c| square_side(p, c));
                }
            });
        }
    }
    let places = places_of(kept, most);
    let faced = if any_beyond {
        let mut read = values.clone();
        let mut k = 0;
        while k < slots.len() {
            let point = slots[k].0;
            let end = k + slots[k..].iter().take_while(|s| s.0 == point).count();
            let found = slots[k..end].iter().map(|&(_, _, d2, _, side)| d2.is_finite().then_some((d2.sqrt(), side)));
            read[point as usize] = faced_from(values[point as usize], found, tolerance, reach);
            k = end;
        }
        let n = n.min(values.len());
        spread_out(&values, triangles, n, tolerance, |i| read[i])
    } else {
        values.clone()
    };
    Read { deviation: summed(values, tolerance), faced, places }
}

/// The corners of every `stride`th triangle of the model, counting from the first of `m`, whose
/// place in the model is `from`.
fn kept_every(m: &Mesh, from: usize, stride: usize, kept: &mut Vec<[Vec3; 3]>) {
    let first = (stride - from % stride) % stride;
    kept.extend(m.triangles.iter().skip(first).step_by(stride).filter_map(|t| m.tri(t)));
}

/// The box round the finite points (`None` with none).
fn bounds_of(points: &[Vec3]) -> Option<[Vec3; 2]> {
    let mut finite = points.iter().filter(|p| p.is_finite());
    let first = *finite.next()?;
    Some(finite.fold([first, first], |[lo, hi], p| [lo.min(*p), hi.max(*p)]))
}

/// The squared distance from `p` to the box (0 inside it).
fn box_dist2([lo, hi]: [Vec3; 2], p: Vec3) -> f64 {
    (lo - p).max(p - hi).max(Vec3::ZERO).len2()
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
}

/// The most places a model is measured at.
pub const MOST_PLACES: usize = 200_000;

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

/// [`Shares`] of the scan `positions`/`triangles` from its distances `values` (as [`measure`] gives
/// them, NaN where too far to measure).
pub fn shares(positions: &[Vec3], triangles: &[[u32; 3]], values: &[f32], tolerance: f64, far: f64) -> Shares {
    let n = positions.len().min(values.len());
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
/// piece's middle. A mesh of more triangles than `most` gives the middles of evenly spaced ones.
/// The same model gives the same places.
pub fn places(model: &Mesh, most: usize) -> Vec<(Vec3, f64)> {
    let most = most.max(1);
    let corners =
        |t: &[u32; 3]| Some([*model.positions.get(t[0] as usize)?, *model.positions.get(t[1] as usize)?, *model.positions.get(t[2] as usize)?]);
    let stride = model.triangles.len().div_ceil(most).max(1);
    places_of(model.triangles.iter().step_by(stride).filter_map(corners).collect(), most)
}

/// [`places`] on the triangles `kept` (the model's every so many).
fn places_of(kept: Vec<[Vec3; 3]>, most: usize) -> Vec<(Vec3, f64)> {
    let most = most.max(1);
    let area = |[a, b, c]: [Vec3; 3]| 0.5 * (b - a).cross(c - a).len();
    let kept: Vec<[Vec3; 3]> = kept.into_iter().filter(|t| area(*t) > 0.0 && area(*t).is_finite()).collect();
    let total: f64 = kept.iter().map(|t| area(*t)).sum();
    if !(total > 0.0) {
        return Vec::new();
    }
    let each = total / most as f64;
    let mut out = Vec::with_capacity(most + kept.len());
    for [a, b, c] in kept {
        let whole = area([a, b, c]);
        let n = ((whole / each).sqrt().ceil() as usize).clamp(1, MOST_ACROSS);
        let (u, v, piece) = ((b - a) / n as f64, (c - a) / n as f64, whole / (n * n) as f64);
        for i in 0..n {
            for j in 0..n - i {
                // The piece standing on the lattice point (i, j), and the one upside down beside it.
                let corner = a + u * i as f64 + v * j as f64;
                out.push((corner + (u + v) / 3.0, piece));
                if i + j + 1 < n {
                    out.push((corner + (u + v) * (2.0 / 3.0), piece));
                }
            }
        }
    }
    out
}

/// The most pieces along a triangle's side: a model that is one vast triangle is still measured
/// at no more than about half a million places.
const MOST_ACROSS: usize = 1024;

/// `places` on the model (each with its area) measured to the scan `scan`: see [`Borne`].
pub fn borne_out(places: &[(Vec3, f64)], scan: &TriangleTree, tolerance: f64, limit: f64, reach: f64) -> Borne {
    let distances: Vec<f64> = crate::par::map(places.len(), |i| places.get(i).and_then(|(p, _)| scan.nearest(*p)).map_or(f64::INFINITY, |(d, _)| d));
    let (mut all, mut within, mut covered, mut beyond, mut squares, mut max) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0_f64);
    let (mut farthest, mut uncovered): (Option<usize>, Option<usize>) = (None, None);
    for (i, ((_, area), d)) in places.iter().zip(&distances).enumerate() {
        all += area;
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
    let share = |part: f64| if all > 0.0 { part / all } else { 0.0 };
    Borne {
        within: share(within),
        covered: share(covered),
        beyond: share(beyond),
        max,
        rms: if covered > 0.0 { (squares / covered).sqrt() } else { 0.0 },
        places: places.len(),
        farthest_at: uncovered.or(farthest).and_then(|i| places.get(i)).map(|(p, _)| *p),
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

#[cfg(test)]
mod tests {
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
        let cell = (19.5 / f64::from(cells)).powi(2);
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
    /// A model read a piece at a time gives the numbers it gives read whole: each point's distance
    /// and side, each as [`facing`] reads it, and the places spread on it, whatever the pieces.
    #[test]
    fn a_model_read_in_pieces_reads_as_the_whole_does() {
        use super::*;
        // A bumpy floor 40 mm square with a wall along one side, cut fine (as a verdict's model is).
        let cells = 60u32;
        let mut model = Mesh::default();
        let at = |i: u32, j: u32| {
            let (x, y) = (40.0 * f64::from(i) / f64::from(cells), 40.0 * f64::from(j) / f64::from(cells));
            Vec3::new(x, y, 0.3 * (x / 3.0).sin() * (y / 4.0).cos())
        };
        for i in 0..=cells {
            for j in 0..=cells {
                model.positions.push(at(i, j));
            }
        }
        let index = |i: u32, j: u32| i * (cells + 1) + j;
        for i in 0..cells {
            for j in 0..cells {
                model.triangles.push([index(i, j), index(i + 1, j), index(i + 1, j + 1)]);
                model.triangles.push([index(i, j), index(i + 1, j + 1), index(i, j + 1)]);
            }
        }
        let base = model.positions.len() as u32;
        model.positions.extend([Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 40.0, 0.0), Vec3::new(0.0, 40.0, -10.0), Vec3::new(0.0, 0.0, -10.0)]);
        model.triangles.extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
        // The scan: worn 1.5 deep by the wall, a lump on the far side, and noise.
        let n = 90u32;
        let mut positions = Vec::new();
        for i in 0..=n {
            for j in 0..=n {
                let (x, y) = (0.2 + 39.6 * f64::from(i) / f64::from(n), 0.2 + 39.6 * f64::from(j) / f64::from(n));
                let worn = -1.5 * ((5.0 - x) / 3.0).clamp(0.0, 1.0);
                let lump = if (x - 30.0).powi(2) + (y - 20.0).powi(2) < 16.0 { 0.8 } else { 0.0 };
                let noise = 0.02 * ((7.0 * x + 3.0 * y).sin());
                positions.push(Vec3::new(x, y, 0.3 * (x / 3.0).sin() * (y / 4.0).cos() + worn + lump + noise));
            }
        }
        let mut triangles = Vec::new();
        let at = |i: u32, j: u32| i * (n + 1) + j;
        for i in 0..n {
            for j in 0..n {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        let (tolerance, reach, most) = (0.1, 20.0, 500);
        let whole = std::sync::Arc::new(model);
        let d = measure(&positions, &whole, tolerance, reach);
        let want = Read { faced: facing(&positions, &triangles, &whole, &d.values, tolerance, reach), places: places(&whole, most), deviation: d };
        assert!(want.faced.iter().zip(&want.deviation.values).any(|(a, b)| a != b), "some points read by the face they face");
        // Cut into runs of triangles, as a plan's faces are, each run its own mesh.
        let count = whole.triangles.len();
        for size in [count, 997, 64, 1] {
            let runs: Vec<std::ops::Range<usize>> = (0..count).step_by(size).map(|a| a..(a + size).min(count)).collect();
            let piece = |k: usize| {
                let run = runs.get(k)?.clone();
                let mut m = Mesh::default();
                for t in &whole.triangles[run] {
                    let base = m.positions.len() as u32;
                    m.positions.extend(t.map(|v| whole.positions[v as usize]));
                    m.triangles.push([base, base + 1, base + 2]);
                }
                Some(m)
            };
            for expected in [Some(count), None, Some(count + 7)] {
                let got = read_in_pieces(&positions, &triangles, runs.len(), &piece, expected, tolerance, reach, most);
                // Compared as written out: a point past the reach would be NaN, which equals nothing.
                assert_eq!(format!("{got:?}"), format!("{want:?}"), "pieces of {size}, {expected:?} expected");
            }
        }
    }

    #[test]
    fn a_dents_volume_and_region_are_read_off_an_open_scan() {
        use super::*;
        let (n, size, radius, depth) = (160u32, 40.0, 8.0, 1.5);
        let at = |i: u32, j: u32| {
            let (x, y) = (size * f64::from(i) / f64::from(n) - size / 2.0, size * f64::from(j) / f64::from(n) - size / 2.0);
            let r = x.hypot(y) / radius;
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
        assert!(dent.below && (dent.deepest - depth).abs() < 1e-6 && positions[dent.at].x.hypot(positions[dent.at].y) < 1e-9, "{dent:?}");
        let patch = std::f64::consts::PI * radius * radius;
        assert!((dent.area - patch).abs() < 0.1 * patch && (dent.volume - found.volume_below).abs() < 1e-9, "{dent:?}");
        // Two dents apart are two regions, the larger volume first.
        let mut twice = positions.clone();
        for p in &mut twice {
            let r = (p.x - 14.0).hypot(p.y - 14.0) / 3.0;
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

    /// A box against a scan of all of it but its top: five sixths of the model has the scan on it,
    /// the top has none within reach, and the place farthest from the scan is on the top. Against
    /// a scan of the whole box every place has the scan on it.
    #[test]
    fn a_model_face_the_scan_does_not_have_is_not_borne_out() {
        let model = box_mesh(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0));
        let spread = places(&model, 6000);
        let area: f64 = spread.iter().map(|(_, a)| a).sum();
        assert!((area - 600.0).abs() < 1e-9, "the places stand for the whole surface: {area}");
        assert!(spread.len() >= 6000 && spread.len() < 7000, "{}", spread.len());
        assert_eq!(places(&model, 6000), spread, "the same places each time");
        let whole = borne_out(&spread, &TriangleTree::new(&model), 0.1, 0.5, 2.0);
        assert!((whole.within - 1.0).abs() < 1e-12 && (whole.covered - 1.0).abs() < 1e-12 && whole.max < 1e-9, "{whole:?}");
        // The scan: the box's bottom and four sides, a tray standing 0.05 above where the model's top is not.
        let mut open = model.clone();
        open.triangles.retain(|t| !t.iter().all(|&i| open.positions[i as usize].z == 10.0));
        let partly = borne_out(&spread, &TriangleTree::new(&open), 0.1, 0.5, 2.0);
        // Of the top (100 of 600), only the strip within 0.1 of a side's rim has the scan within
        // the tolerance: 100 - 9.8 * 9.8 = 3.96. Within 2 of it: 100 - 6 * 6 = 64.
        // The places are some 0.4 apart, so they find between none and all of that strip.
        assert!(partly.within > 500.0 / 600.0 - 1e-9 && partly.within < 503.96 / 600.0 + 1e-9, "{partly:?}");
        assert!((partly.covered - (500.0 + 64.0) / 600.0).abs() < 0.01, "{partly:?}");
        // Farther than 0.5 from the scan: the top less the 0.5 strip round it, 9 * 9 of 600.
        assert!((partly.beyond - 81.0 / 600.0).abs() < 0.01 && whole.beyond == 0.0, "{partly:?}");
        assert!((far_share(&[0.1, -0.6, f32::NAN, 0.5], 0.5) - 0.5).abs() < 1e-12 && far_share(&[], 0.5) == 0.0);
        assert!(partly.farthest_at.is_some_and(|p| (p.z - 10.0).abs() < 1e-9), "{partly:?}");
        assert!(partly.max <= 2.0 && partly.max > 1.5, "the farthest place with scan within reach: {partly:?}");
        assert_eq!(borne_out(&[], &TriangleTree::new(&model), 0.1, 0.5, 2.0).places, 0);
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
}
