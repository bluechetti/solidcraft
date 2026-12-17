//! Rigid moves that place a scan: stand it on a base, rest it on the grid, centre it over the
//! origin, lay it along its own axes. Each is a turn about the world origin followed by a shift,
//! which is how a Move feature moves a body, so the engine hands it over as one.

use cad_geom::det::DetMath as _;
use cad_values::Vec3;
use solidcraft_geom::prelude::*;

use crate::{Scan, surface_centre};

/// A rigid move, `p ↦ rotation · p + translation`, the rotation given row by row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rigid {
    pub rotation: [[f64; 3]; 3],
    pub translation: Vec3,
}

const IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

impl Rigid {
    pub fn shift(translation: Vec3) -> Self {
        Rigid { rotation: IDENTITY, translation }
    }

    /// The turn by `angle` radians about the unit `axis` through the origin (right-handed).
    pub fn turn(axis: Vec3, angle: f64) -> Self {
        let (s, c) = angle.det_sin_cos();
        let t = 1.0 - c;
        let Vec3 { x, y, z } = axis;
        Rigid {
            rotation: [
                [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
                [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
                [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
            ],
            translation: Vec3::ZERO,
        }
    }

    /// `v` turned, without the shift.
    pub fn turned(&self, v: Vec3) -> Vec3 {
        let [r0, r1, r2] = self.rotation;
        Vec3::new(r0[0] * v.x + r0[1] * v.y + r0[2] * v.z, r1[0] * v.x + r1[1] * v.y + r1[2] * v.z, r2[0] * v.x + r2[1] * v.y + r2[2] * v.z)
    }

    pub fn apply(&self, p: Vec3) -> Vec3 {
        self.turned(p) + self.translation
    }

    /// The rigid move that takes the points `from` onto `to` (the same points, in order), if there
    /// is one: worked out from three of them well apart and checked on every point.
    pub fn between(from: &[Vec3], to: &[Vec3]) -> Option<Rigid> {
        if from.len() != to.len() || from.len() < 3 {
            return None;
        }
        let a = 0;
        let b = (0..from.len()).max_by(|&i, &j| from[i].dist(from[a]).total_cmp(&from[j].dist(from[a])))?;
        let c = (0..from.len()).max_by(|&i, &j| {
            let area = |k: usize| (from[b] - from[a]).cross(from[k] - from[a]).len();
            area(i).total_cmp(&area(j))
        })?;
        let frame = |net: &[Vec3]| -> Option<[Vec3; 3]> {
            let e1 = (net[b] - net[a]).normalized()?;
            let e2 = ((net[c] - net[a]) - e1 * (net[c] - net[a]).dot(e1)).normalized()?;
            Some([e1, e2, e1.cross(e2)])
        };
        let (f, g) = (frame(from)?, frame(to)?);
        // R = G Fᵀ: the frame of `from` turned onto the frame of `to`.
        let row = |i: usize| {
            let pick = |v: Vec3| [v.x, v.y, v.z][i];
            [0, 1, 2].map(|j| (0..3).map(|k| pick(g[k]) * [f[k].x, f[k].y, f[k].z][j]).sum::<f64>())
        };
        let turn = Rigid { rotation: [row(0), row(1), row(2)], translation: Vec3::ZERO };
        let moved = Rigid { translation: to[a] - turn.turned(from[a]), ..turn };
        let size = from.iter().map(|p| p.dist(from[a])).fold(1.0, f64::max);
        from.iter().zip(to).all(|(p, q)| moved.apply(*p).dist(*q) <= 1e-7 * size).then_some(moved)
    }

    /// The move that undoes this one.
    pub fn inverse(&self) -> Rigid {
        let r = self.rotation;
        let rotation = [[r[0][0], r[1][0], r[2][0]], [r[0][1], r[1][1], r[2][1]], [r[0][2], r[1][2], r[2][2]]];
        let back = Rigid { rotation, translation: Vec3::ZERO };
        Rigid { rotation, translation: -back.turned(self.translation) }
    }

    /// The same turn about the point `pivot` instead of the origin: `pivot` stays where it is.
    pub(crate) fn about(self, pivot: Vec3) -> Self {
        Rigid { translation: pivot - self.turned(pivot), ..self }
    }

    /// The turn as a unit axis and an angle in radians (`0..=π`), about the origin; `None` when
    /// there is no turn (to 1e-12 radians).
    pub fn axis_angle(&self) -> Option<(Vec3, f64)> {
        let r = self.rotation;
        let trace = r[0][0] + r[1][1] + r[2][2];
        // The unit quaternion, from its largest component (Shepperd), so that a half turn is as
        // exact as a small one.
        let (w, x, y, z) = if trace > r[0][0].max(r[1][1]).max(r[2][2]) {
            let s = (1.0 + trace).max(0.0).sqrt() * 2.0;
            (s / 4.0, (r[2][1] - r[1][2]) / s, (r[0][2] - r[2][0]) / s, (r[1][0] - r[0][1]) / s)
        } else if r[0][0] >= r[1][1] && r[0][0] >= r[2][2] {
            let s = (1.0 + r[0][0] - r[1][1] - r[2][2]).max(0.0).sqrt() * 2.0;
            ((r[2][1] - r[1][2]) / s, s / 4.0, (r[0][1] + r[1][0]) / s, (r[0][2] + r[2][0]) / s)
        } else if r[1][1] >= r[2][2] {
            let s = (1.0 + r[1][1] - r[0][0] - r[2][2]).max(0.0).sqrt() * 2.0;
            ((r[0][2] - r[2][0]) / s, (r[0][1] + r[1][0]) / s, s / 4.0, (r[1][2] + r[2][1]) / s)
        } else {
            let s = (1.0 + r[2][2] - r[0][0] - r[1][1]).max(0.0).sqrt() * 2.0;
            ((r[1][0] - r[0][1]) / s, (r[0][2] + r[2][0]) / s, (r[1][2] + r[2][1]) / s, s / 4.0)
        };
        let v = Vec3::new(x, y, z);
        let sin_half = v.len();
        let angle = 2.0 * sin_half.det_atan2(w);
        if !(angle.is_finite() && sin_half > 0.0) {
            return None;
        }
        // Keep the angle within half a turn: the same turn the other way about.
        let (axis, angle) = if angle > std::f64::consts::PI { (-(v / sin_half), std::f64::consts::TAU - angle) } else { (v / sin_half, angle) };
        (angle > 1e-12).then_some((axis, angle))
    }

    /// Whether the move shifts no point within `reach` of the origin by more than `distance`.
    pub fn is_negligible(&self, distance: f64, reach: f64) -> bool {
        let angle = self.axis_angle().map_or(0.0, |(_, a)| a);
        self.translation.len() + angle * reach <= distance
    }
}

/// The smallest turn that takes the unit `from` onto the unit `to` (half a turn about a square
/// direction when they are opposite).
pub(crate) fn turn_onto(from: Vec3, to: Vec3) -> Rigid {
    let cross = from.cross(to);
    let cos = from.dot(to).clamp(-1.0, 1.0);
    match cross.normalized() {
        Some(axis) if cross.len() > 1e-12 => Rigid::turn(axis, cross.len().det_atan2(cos)),
        _ if cos > 0.0 => Rigid::shift(Vec3::ZERO),
        _ => Rigid::turn(from.any_perp().normalized().unwrap_or(Vec3::X), std::f64::consts::PI),
    }
}

/// Stands the scan on a base: the smallest turn about `anchor` that makes the base's outward
/// `normal` face straight down, then up or down until `anchor` is on the grid (Z = 0). `None` for
/// a normal with no direction.
pub fn stand_on(normal: Vec3, anchor: Vec3) -> Option<Rigid> {
    let normal = normal.normalized()?;
    if !anchor.is_finite() {
        return None;
    }
    let mut stand = turn_onto(normal, -Vec3::Z).about(anchor);
    stand.translation.z -= stand.apply(anchor).z;
    Some(stand)
}

/// Stands the scan on a base as [`stand_on`] does, then sideways until the middle of the base is
/// over the origin: the face lies flat on the grid's plane at the origin, even when some of the
/// part reaches lower (a face picked part way up), and standing it there again does nothing.
pub fn stand(normal: Vec3, anchor: Vec3) -> Option<Rigid> {
    let mut stand = stand_on(normal, anchor)?;
    let middle = stand.apply(anchor);
    stand.translation.x -= middle.x;
    stand.translation.y -= middle.y;
    Some(stand)
}

/// Up or down until the scan's lowest point is on the grid (Z = 0).
pub fn rest_on_grid(scan: &Scan) -> Option<Rigid> {
    let (lo, _) = scan.bounds()?;
    Some(Rigid::shift(Vec3::new(0.0, 0.0, -lo.z)))
}

/// Sideways until the middle of the scan's box is over the origin; its height is kept.
pub fn center_on_grid(scan: &Scan) -> Option<Rigid> {
    let (lo, hi) = scan.bounds()?;
    let middle = (lo + hi) / 2.0;
    Some(Rigid::shift(Vec3::new(-middle.x, -middle.y, 0.0)))
}

/// A base's normal within this of the thin direction (a cosine: about 25°) is a base along it.
const ALONG_THIN: f64 = 0.9;
/// A part is about as thick as it is wide when its thinnest extent is this share of its middle one.
const CHUNKY: f64 = 0.6;
/// A base elsewhere is taken over the thin side only when no base along the thin direction is
/// this share as steady.
const FAR_STEADIER: f64 = 0.6;

/// Lays the scan along its own directions, square to its own faces: longest along X, thinnest
/// along Z, centred over the origin and resting on the grid. Its spread gives the first guess;
/// then each axis is turned to where the box round the scan is smallest, so a part of flat faces
/// lies square to them (a part 96 x 60 x 56 mm, sides near alike in size, was left turned 10° by
/// its spread alone, and its middle at the origin sank half of it through the grid). `None` for a
/// scan with no area.
pub fn quick_align(scan: &Scan) -> Option<Rigid> {
    let centre = surface_centre(scan)?;
    let mut spread = [[0.0f64; 3]; 3];
    // The exact second moment of each triangle about the centre, ∫ d dᵀ dA = A/12 (Σ dᵢdᵢᵀ + s sᵀ)
    // with s = Σ dᵢ, so that the way a mesh is cut into triangles does not lean the axes.
    for t in 0..scan.triangle_count() {
        let Some(corners) = scan.corners(t) else { continue };
        let [a, b, c] = corners;
        let w = (b - a).cross(c - a).len() / 24.0;
        if !w.is_finite() {
            continue;
        }
        let d = corners.map(|p| p - centre);
        let s = d[0] + d[1] + d[2];
        for q in [d[0], d[1], d[2], s] {
            let q = [q.x, q.y, q.z];
            for (row, qi) in spread.iter_mut().zip(q) {
                for (cell, qj) in row.iter_mut().zip(q) {
                    *cell += w * qi * qj;
                }
            }
        }
    }
    // The spread's axes, largest first, when they are told apart; else the scan's own.
    let first: [Vec3; 3] = match solidcraft_geom::inertia::principal(&spread, 0.0) {
        Some((values, axes)) if values[2] > 0.0 && (values[1] < 0.99 * values[2] || values[0] < 0.99 * values[1]) => {
            [axes[2].normalized()?, axes[1].normalized()?, axes[0].normalized()?]
        }
        _ => [Vec3::X, Vec3::Y, Vec3::Z],
    };
    let sample = sample_of(scan);
    let mut frame = first;
    // Each axis in turn, the frame turned about it to where the box across the other two is
    // smallest; three rounds.
    for _ in 0..3 {
        for k in 0..3 {
            frame = turned_to_least_box(&sample, centre, frame, k)?;
        }
    }
    // Longest along X, thinnest along Z, by the box's own sides.
    let extent = |axis: Vec3| {
        let (lo, hi) = sample.iter().map(|p| (*p - centre).dot(axis)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
        hi - lo
    };
    let mut order = frame;
    order.sort_by(|p, q| extent(*q).total_cmp(&extent(*p)));
    let mut x = order[0];
    let mut z = order[2];
    if x.x < 0.0 {
        x = -x;
    }
    if z.z < 0.0 {
        z = -z;
    }
    // A part that stands far steadier on a base of its own than on its thin side stands on that
    // base (the Stanford bunny is thinnest front to back, and was laid on its back): the base it
    // would take the most tipping off, when none along the thin direction comes near it.
    // Only a part about as thick as it is wide: a disc or a plate lies on its side whatever its
    // rim would bear (a wheel's one-sided scan stood on its tread, a brake disc on its edge).
    let chunky = extent(order[2]) >= CHUNKY * extent(order[1]);
    let bases = if chunky { crate::base::bases(scan) } else { Vec::new() };
    let steady = |b: &&crate::base::Base| matches!(b.kind, crate::base::BaseKind::Flat | crate::base::BaseKind::Resting);
    if let Some(best) = bases.iter().filter(steady).max_by(|a, b| a.score().total_cmp(&b.score())) {
        let along_thin = bases.iter().filter(steady).filter(|b| b.normal.dot(z).abs() >= ALONG_THIN).map(|b| b.score()).fold(0.0, f64::max);
        if best.normal.dot(z).abs() < ALONG_THIN && along_thin < FAR_STEADIER * best.score() {
            let up = -best.normal;
            // Longest across what is left, square to the new up.
            let across = order.iter().copied().filter_map(|a| (a - up * a.dot(up)).normalized().map(|flat| (extent(flat), flat)));
            if let Some((_, flat)) = across.max_by(|a, b| a.0.total_cmp(&b.0)) {
                z = up;
                x = if flat.x < 0.0 { -flat } else { flat };
            }
        }
    }
    laid(scan, x, z)
}

/// The scan's points, a sample (every k-th corner of its triangles, as `thinned` takes them,
/// without a list of all the corners of a scan of tens of millions first).
fn sample_of(scan: &Scan) -> Vec<Vec3> {
    const SAMPLE: usize = 20_000;
    let corners = 3 * (0..scan.triangle_count()).filter(|&t| scan.corners(t).is_some()).count();
    let every = if corners <= SAMPLE { 1 } else { corners / SAMPLE + 1 };
    (0..scan.triangle_count()).filter_map(|t| scan.corners(t)).flatten().step_by(every).collect()
}

/// `frame` turned about its axis `k` to where the box round `sample` (about `centre`) across the
/// other two is smallest: whole degrees first, then a fiftieth of one.
fn turned_to_least_box(sample: &[Vec3], centre: Vec3, frame: [Vec3; 3], k: usize) -> Option<[Vec3; 3]> {
    turned_to_least_box_to(sample, centre, frame, k, false)
}

/// As [`turned_to_least_box`]; `exactly` goes on twice more, each a hundredth of the step before
/// (to 2e-6 of a degree), for a frame that starts anywhere about the axis: a fiftieth of a degree
/// across an 80 mm part is 0.007 mm on its box, where a start from the part's own spread, as
/// Align to Own Axes by the box has, is already on a cuboid's faces.
fn turned_to_least_box_to(sample: &[Vec3], centre: Vec3, mut frame: [Vec3; 3], k: usize, exactly: bool) -> Option<[Vec3; 3]> {
    let (a, b) = ((k + 1) % 3, (k + 2) % 3);
    let points: Vec<(f64, f64)> = sample.iter().map(|p| *p - centre).map(|d| (d.dot(frame[a]), d.dot(frame[b]))).collect();
    let area = |angle: f64| {
        let (sn, cs) = angle.det_sin_cos();
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for (u, v) in &points {
            let (x, y) = (cs * u + sn * v, -sn * u + cs * v);
            lo = [lo[0].min(x), lo[1].min(y)];
            hi = [hi[0].max(x), hi[1].max(y)];
        }
        (hi[0] - lo[0]) * (hi[1] - lo[1])
    };
    let best = |from: f64, to: f64, step: f64| {
        let n = ((to - from) / step).round() as i64;
        (0..=n).map(|i| from + step * i as f64).min_by(|x, y| area(*x).total_cmp(&area(*y))).unwrap_or(0.0)
    };
    let degree = std::f64::consts::PI / 180.0;
    let coarse = best(-45.0 * degree, 45.0 * degree, degree);
    let mut fine = best(coarse - degree, coarse + degree, degree / 50.0);
    if exactly {
        let mut step = degree / 50.0;
        for _ in 0..2 {
            fine = best(fine - step, fine + step, step / 100.0);
            step /= 100.0;
        }
    }
    if fine.abs() < 1e-12 {
        return Some(frame);
    }
    let (sn, cs) = fine.det_sin_cos();
    let (u, v) = (frame[a], frame[b]);
    frame[a] = (u * cs + v * sn).normalized()?;
    frame[b] = (v * cs - u * sn).normalized()?;
    Some(frame)
}

/// The move that lays the scan with `x` along X and `z` up (`y` made square to both), centred
/// over the origin and resting on the grid.
fn laid(scan: &Scan, x: Vec3, z: Vec3) -> Option<Rigid> {
    let y = z.cross(x).normalized()?;
    let x = y.cross(z).normalized()?;
    let turn = Rigid { rotation: [[x.x, x.y, x.z], [y.x, y.y, y.z], [z.x, z.y, z.z]], translation: Vec3::ZERO };
    let (lo, hi) = (0..scan.triangle_count()).filter_map(|t| scan.corners(t)).flatten().map(|p| turn.turned(p)).fold(
        (Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY), Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(p), hi.max(p)),
    );
    Some(Rigid { translation: Vec3::new(-(lo.x + hi.x) / 2.0, -(lo.y + hi.y) / 2.0, -lo.z), ..turn })
}

/// Lays the scan square to one of its faces: the face's outward `normal` straight down (the part
/// standing on it, as Stand on Base stands it), then turned about the up direction to where the
/// box round the scan is smallest, its longer side along X; centred over the origin and resting on
/// the grid. Laid by its spread and box alone, a casting's gasket face was left 7.6° off (a water
/// pump, 2026-11-29). `None` for a normal with no direction or a scan with no area.
pub fn square_to_face(scan: &Scan, normal: Vec3) -> Option<Rigid> {
    let z = -normal.normalized()?;
    let centre = surface_centre(scan)?;
    let x = z.any_perp().normalized()?;
    let sample = sample_of(scan);
    let frame = turned_to_least_box_to(&sample, centre, [x, z.cross(x).normalized()?, z], 2, true)?;
    let extent = |axis: Vec3| {
        let (lo, hi) = sample.iter().map(|p| (*p - centre).dot(axis)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
        hi - lo
    };
    let x = if extent(frame[0]) >= extent(frame[1]) { frame[0] } else { frame[1] };
    laid(scan, if x.x < 0.0 { -x } else { x }, z)
}

/// The least share of a scan's area its largest flat face must be for Align to Own Axes to lay the scan
/// on it unasked (what `base::flat_faces` asks of a face too): a smaller one is a detail of the
/// part, not the face it is made from.
const DATUM_FACE_SHARE: f64 = 0.03;

/// Align to Own Axes as it runs unasked: square to the scan's largest flat face ([`square_to_face`]),
/// wherever that lies, when the scan has one of [`DATUM_FACE_SHARE`] of its area or more; else
/// by its spread and box ([`quick_align`]). A part is drawn from the face it is machined or
/// mounted on, and its box follows whatever stands on that face (a boss, a rib, an impeller).
pub fn quick_align_to_face(scan: &Scan) -> Option<Rigid> {
    let face = crate::base::planes_anywhere(scan, scan.extent()).into_iter().next().filter(|face| face.share >= DATUM_FACE_SHARE);
    face.and_then(|face| square_to_face(scan, face.normal)).or_else(|| quick_align(scan))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_meshes::{cuboid, turned};

    /// A block 60 × 50 × 44 with a wide foot under one of its long narrow sides (80 × 44 × 6, so
    /// it stands on a base 80 × 44, steadier than on its broad side): about as thick as it is
    /// wide, and laid by its box alone it would lie on a broad side with the foot sticking out
    /// sideways; it stands on its foot. A plate with a small foot on its edge still lies flat.
    #[test]
    fn a_chunky_part_stands_on_its_own_steadiest_base() {
        let both = |part: (Vec<Vec3>, Vec<[u32; 3]>), foot: (Vec<Vec3>, Vec<[u32; 3]>)| {
            let (mut positions, mut triangles) = part;
            let base = positions.len() as u32;
            positions.extend(foot.0);
            triangles.extend(foot.1.iter().map(|t| t.map(|i| i + base)));
            (positions, triangles)
        };
        let (positions, triangles) = both(
            crate::test_meshes::fine_cuboid(Vec3::new(0.0, 0.0, 0.0), Vec3::new(60.0, 44.0, 50.0), 12),
            crate::test_meshes::fine_cuboid(Vec3::new(-25.0, -18.0, -6.0), Vec3::new(85.0, 62.0, 0.0), 12),
        );
        // Turned over onto a broad side and moved off, as a scan comes.
        let moved = turned(&positions, Vec3::new(1.0, 0.2, 0.1).normalized().unwrap(), 1.3, Vec3::new(40.0, -20.0, 15.0));
        let scan = Scan::new(&moved, &triangles);
        let lay = quick_align(&scan).unwrap();
        let placed: Vec<Vec3> = moved.iter().map(|p| lay.apply(*p)).collect();
        // The foot's underside (the part's z = -6) is on the grid, the top (z = 50) 56 above it.
        let foot: Vec<f64> = positions.iter().zip(&placed).filter(|(p, _)| p.z < -5.9).map(|(_, q)| q.z).collect();
        let top: Vec<f64> = positions.iter().zip(&placed).filter(|(p, _)| p.z > 49.9).map(|(_, q)| q.z).collect();
        assert!(foot.iter().all(|z| z.abs() < 0.05) && top.iter().all(|z| (z - 56.0).abs() < 0.05), "{:?} {:?}", &foot[..2], &top[..2]);
        // A plate 100 × 60 × 8 with a foot along one long edge lies flat all the same.
        let (positions, triangles) = both(
            crate::test_meshes::fine_cuboid(Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 8.0, 60.0), 12),
            crate::test_meshes::fine_cuboid(Vec3::new(0.0, -6.0, -3.0), Vec3::new(100.0, 14.0, 0.0), 12),
        );
        let lay = quick_align(&Scan::new(&positions, &triangles)).unwrap();
        let heights: Vec<f64> = positions.iter().map(|p| lay.apply(*p).z).collect();
        let tall = heights.iter().copied().fold(0.0, f64::max);
        assert!(tall < 21.0, "it lies on its broad side: {tall} tall");
    }

    fn close(a: Vec3, b: Vec3, tol: f64) -> bool {
        (a - b).len() <= tol
    }

    #[test]
    fn axis_angle_gives_back_the_turn_it_came_from() {
        for (axis, angle) in [(Vec3::Z, 0.3), (Vec3::new(1.0, 2.0, -0.5), 2.9), (Vec3::X, std::f64::consts::PI), (Vec3::new(0.0, 1.0, 1.0), 1.0)] {
            let axis = axis.normalized().unwrap();
            let r = Rigid::turn(axis, angle);
            let (a, t) = r.axis_angle().unwrap();
            let again = Rigid::turn(a, t);
            for v in [Vec3::X, Vec3::Y, Vec3::Z] {
                assert!(close(r.turned(v), again.turned(v), 1e-12), "{axis:?} {angle}");
            }
        }
        assert!(Rigid::shift(Vec3::new(1.0, 2.0, 3.0)).axis_angle().is_none());
    }

    #[test]
    fn standing_on_a_side_puts_that_side_face_down_on_the_grid() {
        let anchor = Vec3::new(10.0, 3.0, 7.0);
        for normal in [Vec3::X, -Vec3::Y, Vec3::Z, -Vec3::Z, Vec3::new(1.0, 1.0, 1.0)] {
            let stand = stand_on(normal, anchor).unwrap();
            let n = normal.normalized().unwrap();
            assert!(close(stand.turned(n), -Vec3::Z, 1e-12), "{normal:?} faces down");
            assert!(stand.apply(anchor).z.abs() < 1e-12, "{normal:?} on the grid");
            let a = stand.apply(anchor);
            assert!((a.x - anchor.x).abs() < 1e-9 && (a.y - anchor.y).abs() < 1e-9, "the smallest turn about the anchor");
        }
        assert!(stand_on(Vec3::ZERO, anchor).is_none());
    }

    #[test]
    fn rest_centre_and_quick_align_place_a_box() {
        let (positions, triangles) = cuboid(Vec3::new(5.0, 6.0, 7.0), Vec3::new(65.0, 26.0, 12.0));
        let scan = Scan::new(&positions, &triangles);
        assert_eq!(rest_on_grid(&scan).unwrap().translation, Vec3::new(0.0, 0.0, -7.0));
        assert_eq!(center_on_grid(&scan).unwrap().translation, Vec3::new(-35.0, -16.0, 0.0));

        // Turned and moved anywhere, quick align lays it 60 along X, 20 along Y, 5 along Z, centred
        // over the origin, resting on the grid.
        let axis = Vec3::new(0.3, -0.5, 0.8).normalized().unwrap();
        let moved = turned(&positions, axis, 0.7, Vec3::new(100.0, -40.0, 15.0));
        let scan = Scan::new(&moved, &triangles);
        let align = quick_align(&scan).unwrap();
        let placed: Vec<Vec3> = moved.iter().map(|p| align.apply(*p)).collect();
        let lo = placed.iter().fold(Vec3::new(f64::MAX, f64::MAX, f64::MAX), |m, p| m.min(*p));
        let hi = placed.iter().fold(Vec3::new(f64::MIN, f64::MIN, f64::MIN), |m, p| m.max(*p));
        assert!(close(hi - lo, Vec3::new(60.0, 20.0, 5.0), 1e-6), "{:?}", hi - lo);
        assert!(close(Vec3::new((hi.x + lo.x) / 2.0, (hi.y + lo.y) / 2.0, lo.z), Vec3::ZERO, 1e-6), "{lo:?} {hi:?}");
    }

    /// A plate 100 × 80 × 10 with a block 30 × 30 × 160 leaning 30° on it, turned anywhere: laid by
    /// its spread and box, the plate is left tilted (the leaning block sets the box), as a
    /// casting's gasket face was left 7.6° off (a water pump, 2026-11-29). Square to its largest
    /// flat face, the plate lies flat to within 0.1°, face down on the grid.
    #[test]
    fn quick_align_lays_a_part_square_to_its_largest_flat_face() {
        let (mut positions, mut triangles) = crate::test_meshes::fine_cuboid(Vec3::ZERO, Vec3::new(100.0, 80.0, 10.0), 8);
        let (block, block_triangles) = crate::test_meshes::fine_cuboid(Vec3::new(-15.0, -15.0, 0.0), Vec3::new(15.0, 15.0, 160.0), 4);
        let leaning = turned(&block, Vec3::X, 30f64.to_radians(), Vec3::new(50.0, 60.0, 10.0));
        let base = positions.len() as u32;
        positions.extend(leaning);
        triangles.extend(block_triangles.into_iter().map(|t| t.map(|i| i + base)));
        let axis = Vec3::new(0.3, -0.5, 0.8).normalized().unwrap();
        let (angle, shift) = (0.7, Vec3::new(100.0, -40.0, 15.0));
        let moved = turned(&positions, axis, angle, shift);
        let plate_normal = turned(&[Vec3::Z], axis, angle, Vec3::ZERO)[0];
        let scan = Scan::new(&moved, &triangles);
        let off = |by: &Rigid| (by.turned(plate_normal).dot(Vec3::Z).abs().min(1.0)).det_acos().to_degrees();
        let boxed = quick_align(&scan).unwrap();
        assert!(off(&boxed) > 1.0, "laid by its box, the plate is {}° off", off(&boxed));
        let face = crate::base::planes_anywhere(&scan, scan.extent())[0];
        let squared = square_to_face(&scan, face.normal).unwrap();
        assert!(off(&squared) < 0.1, "the plate {}° off", off(&squared));
        let lowest = moved.iter().map(|p| squared.apply(*p).z).fold(f64::INFINITY, f64::min);
        assert!(lowest.abs() < 1e-6, "resting on the grid: {lowest}");
        // Unasked, Align to Own Axes takes that face too; a part with no flat face is laid as its box
        // lays it, not on a facet.
        let unasked = quick_align_to_face(&scan).unwrap();
        assert!(off(&unasked) < 0.1, "unasked, the plate {}° off", off(&unasked));
        // A slab alone, turned anywhere: its box comes out its own sizes, not a fiftieth of a
        // degree's worth wider (80.007 × 50.011 before the turn about Z was taken further).
        let (slab, slab_triangles) = cuboid(Vec3::ZERO, Vec3::new(80.0, 50.0, 10.0));
        let slab = turned(&slab, axis, 1.2, shift);
        let lay = quick_align_to_face(&Scan::new(&slab, &slab_triangles)).unwrap();
        let first = lay.apply(slab[0]);
        let (lo, hi) = slab.iter().map(|p| lay.apply(*p)).fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
        assert!(((hi - lo) - Vec3::new(80.0, 50.0, 10.0)).len() < 1e-5, "the slab's box: {:?}", hi - lo);
        // An egg (a ball's box has no longest way to lay along X), turned anywhere.
        let egg: Vec<[f64; 2]> =
            (0..=32).map(|i| f64::from(i) * std::f64::consts::PI / 32.0).map(|a| [-45.0 * a.det_cos(), 30.0 * a.det_sin()]).collect();
        let (egg, ball_triangles) = crate::test_meshes::revolved(&egg, 48, false);
        let egg = turned(&egg, axis, angle, shift);
        let ball = Scan::new(&egg, &ball_triangles);
        assert!(crate::base::planes_anywhere(&ball, ball.extent()).iter().all(|f| f.share < DATUM_FACE_SHARE), "an egg has no datum face");
        let (by_face, by_box) = (quick_align_to_face(&ball).unwrap(), quick_align(&ball).unwrap());
        assert!(by_face.rotation == by_box.rotation && by_face.translation == by_box.translation, "an egg is laid by its box");
    }

    /// A block whose sides are near alike (60 x 40 x 36) turned anywhere: its spread alone left it
    /// turned; squared to its faces, it lies 60 x 40 x 36, on the grid.
    #[test]
    fn quick_align_squares_a_block_whose_sides_are_near_alike() {
        let (positions, triangles) = cuboid(Vec3::ZERO, Vec3::new(60.0, 40.0, 36.0));
        let axis = Vec3::new(0.3, 1.0, 0.2).normalized().unwrap();
        let moved = turned(&positions, axis, 0.61, Vec3::new(20.0, 10.0, 25.0));
        let align = quick_align(&Scan::new(&moved, &triangles)).unwrap();
        let placed: Vec<Vec3> = moved.iter().map(|p| align.apply(*p)).collect();
        let lo = placed.iter().fold(Vec3::new(f64::MAX, f64::MAX, f64::MAX), |m, p| m.min(*p));
        let hi = placed.iter().fold(Vec3::new(f64::MIN, f64::MIN, f64::MIN), |m, p| m.max(*p));
        assert!(close(hi - lo, Vec3::new(60.0, 40.0, 36.0), 1e-3), "{:?}", hi - lo);
        assert!(lo.z.abs() < 1e-6);
    }

    /// A cube has no longest side, but it is still squared to its faces and set on the grid.
    #[test]
    fn a_cube_is_squared_to_its_faces() {
        let (positions, triangles) = cuboid(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0));
        let moved = turned(&positions, Vec3::new(1.0, 1.0, 0.0).normalized().unwrap(), 0.4, Vec3::ZERO);
        let align = quick_align(&Scan::new(&moved, &triangles)).unwrap();
        let placed: Vec<Vec3> = moved.iter().map(|p| align.apply(*p)).collect();
        let lo = placed.iter().fold(Vec3::new(f64::MAX, f64::MAX, f64::MAX), |m, p| m.min(*p));
        let hi = placed.iter().fold(Vec3::new(f64::MIN, f64::MIN, f64::MIN), |m, p| m.max(*p));
        assert!(close(hi - lo, Vec3::new(10.0, 10.0, 10.0), 0.01), "{:?}", hi - lo);
    }
}
