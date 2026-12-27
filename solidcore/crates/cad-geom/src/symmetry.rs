//! The symmetries a shape can have: a mirror about a plane, and equal turns about an axis.
use std::f64::consts::TAU;

use cad_values::Vec3;

use crate::det;
use crate::path::rotate_about;
use crate::vec_geom::Vec3Geom;

/// Largest number of sectors of a [`CircularAxis`].
pub const MAX_SECTORS: usize = 64;

/// Result of computing a base-preserving (yaw-only about `up`) alignment from a mirror normal
/// onto a horizontal target axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeepUpYaw {
    /// Right-handed rotation angle around `up` (in radians) taking the horizontal projection of
    /// the mirror normal onto `±axis` (whichever is nearer).
    pub yaw_rad: f64,
    /// Tilt of the original mirror plane from vertical (`arcsin(|n · up|)`), in degrees.
    pub tilt_deg: f64,
}

/// Refusal reason when aligning a mirror plane while keeping `up` level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeepUpError {
    /// Non-finite or zero-length input vector.
    InvalidInput,
    /// The mirror plane tilts farther from vertical than allowed (or is horizontal).
    TiltedFromBase {
        /// Angle of the mirror plane from vertical, in degrees.
        tilt_deg: f64,
    },
}

/// Project `v` onto the plane orthogonal to unit `up` and normalize. Returns `None` when `v` is
/// parallel to `up` or non-finite.
#[must_use]
pub fn project_horizontal(v: Vec3, up: Vec3) -> Option<Vec3> {
    let up = up.normalized()?;
    (v - up * v.dot(up)).normalized()
}

/// Two orthonormal unit directions spanning the plane perpendicular to `up`.
#[must_use]
pub fn horizontal_basis(up: Vec3) -> Option<(Vec3, Vec3)> {
    let up = up.normalized()?;
    let u = up.any_perp().normalized()?;
    let v = up.cross(u).normalized()?;
    Some((u, v))
}

/// Unit direction in the plane perpendicular to `up` at angle `angle_rad` from `horizontal_basis(up).0`.
#[must_use]
pub fn horizontal_dir(up: Vec3, angle_rad: f64) -> Option<Vec3> {
    if !angle_rad.is_finite() {
        return None;
    }
    let (u, v) = horizontal_basis(up)?;
    (u * det::cos(angle_rad) + v * det::sin(angle_rad)).normalized()
}

/// The horizontal normal of the plane seen edge-on along a guide.
pub fn vertical_guide_normal(from: Vec3, to: Vec3, toward: Vec3, up: Vec3) -> Option<Vec3> {
    project_horizontal((to - from).cross(toward), up)
}

/// True when a unit base normal points down within the angular tolerance.
pub fn base_points_down(normal: Vec3, up: Vec3, tolerance_rad: f64) -> bool {
    normal.dot(-up) >= det::cos(tolerance_rad)
}

/// The plane through a point with the given unit normal, in normal-offset form.
pub fn plane_offset(point: Vec3, normal: Vec3) -> f64 {
    point.dot(normal)
}

/// The projection of a point onto a plane in unit normal-offset form.
pub fn onto_offset_plane(point: Vec3, normal: Vec3, offset: f64) -> Vec3 {
    point - normal * (plane_offset(point, normal) - offset)
}

/// Reflect a point across a plane, ignoring the strip near the plane.
pub fn reflect_outside_strip(
    point: Vec3,
    normal: Vec3,
    offset: f64,
    half_width: f64,
) -> Option<Vec3> {
    let signed = plane_offset(point, normal) - offset;
    (signed.abs() > half_width).then_some(point - normal * (2.0 * signed))
}

/// Compute the pure yaw rotation about `up` that aligns the horizontal projection of `normal`
/// onto `±axis` (whichever is nearer), refusing if the mirror plane tilts farther than
/// `max_tilt_rad` from vertical (including horizontal planes `normal ∥ up`).
pub fn keep_up_yaw(
    normal: Vec3,
    axis: Vec3,
    up: Vec3,
    max_tilt_rad: f64,
) -> Result<KeepUpYaw, KeepUpError> {
    let Some(n) = normal.normalized() else {
        return Err(KeepUpError::InvalidInput);
    };
    let Some(up) = up.normalized() else {
        return Err(KeepUpError::InvalidInput);
    };
    let Some(axis) = project_horizontal(axis, up) else {
        return Err(KeepUpError::InvalidInput);
    };
    if !max_tilt_rad.is_finite() || max_tilt_rad < 0.0 {
        return Err(KeepUpError::InvalidInput);
    }
    let sin_tilt = n.dot(up).abs().clamp(0.0, 1.0);
    let tilt_rad = det::asin(sin_tilt);
    let tilt_deg = tilt_rad.to_degrees();
    let Some(nh) = project_horizontal(n, up) else {
        return Err(KeepUpError::TiltedFromBase { tilt_deg });
    };
    if tilt_rad > max_tilt_rad {
        return Err(KeepUpError::TiltedFromBase { tilt_deg });
    }
    let target = if nh.dot(axis) >= 0.0 { axis } else { -axis };
    let yaw_rad = det::atan2(nh.cross(target).dot(up), nh.dot(target));
    Ok(KeepUpYaw { yaw_rad, tilt_deg })
}

/// One Tukey-weighted 2-DOF Gauss–Newton polish step on a vertical mirror plane (`n · up == 0`),
/// adjusting only yaw about `up` (`e1 = up × n`) and plane offset `d`.
/// Each entry in `pairs` is `(sample_x, nearest_q, nearest_normal_nu)`.
/// Returns `Some((next_n, next_d, step_yaw_abs, step_d_abs))` or `None` when underconstrained.
#[must_use]
pub fn polish_2dof_step(
    n: Vec3,
    up: Vec3,
    d: f64,
    pairs: &[(Vec3, Vec3, Vec3)],
    size: f64,
) -> Option<(Vec3, f64, f64, f64)> {
    let up = up.normalized()?;
    let n = project_horizontal(n, up)?;
    let e1 = up.cross(n).normalized()?;
    let mut rows: Vec<(f64, [f64; 2])> = Vec::with_capacity(pairs.len());
    for &(x, q, nu) in pairs {
        let s = x.dot(n) - d;
        let reflected = x - n * (2.0 * s);
        let r = nu.dot(reflected - q);
        let j1 = nu.dot(n * (-2.0 * e1.dot(x)) - e1 * (2.0 * s));
        let jd = 2.0 * nu.dot(n);
        if r.is_finite() && j1.is_finite() && jd.is_finite() {
            rows.push((r, [j1, jd]));
        }
    }
    if rows.len() < 30 {
        return None;
    }
    let mut mags: Vec<f64> = rows.iter().map(|(r, _)| r.abs()).collect();
    let mid = mags.len() / 2;
    mags.select_nth_unstable_by(mid, f64::total_cmp);
    let median = mags.get(mid).copied()?;
    let scale = (1.4826 * median).max(1e-9 * size.max(1.0));
    let (mut a00, mut a01, mut a11, mut b0, mut b1) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(r, j) in &rows {
        let u = r / (4.685 * scale);
        if !(u.abs() < 1.0) {
            continue;
        }
        let w = (1.0 - u * u) * (1.0 - u * u);
        a00 += w * j[0] * j[0];
        a01 += w * j[0] * j[1];
        a11 += w * j[1] * j[1];
        b0 -= w * j[0] * r;
        b1 -= w * j[1] * r;
    }
    let damp = 1e-6 * (a00 + a11) + 1e-12;
    a00 += damp;
    a11 += damp;
    let det_a = a00 * a11 - a01 * a01;
    if !(det_a.abs() > 1e-18) {
        return None;
    }
    let step_yaw = (b0 * a11 - b1 * a01) / det_a;
    let step_d = (a00 * b1 - a01 * b0) / det_a;
    if !(step_yaw.is_finite() && step_d.is_finite() && step_yaw.abs() < 0.1) {
        return None;
    }
    let next_n = project_horizontal(n + e1 * step_yaw, up)?;
    let next_d = d + step_d;
    Some((next_n, next_d, step_yaw.abs(), step_d.abs()))
}

/// The plane of the points `p` with `normal · p = offset`, `normal` of unit length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MirrorPlane {
    normal: Vec3,
    offset: f64,
}

impl MirrorPlane {
    /// The plane with the given normal, made unit here, `offset` along it from the origin. `None`
    /// for a normal of no length, as [`Vec3Geom::normalized`] measures it (not finite, or not above
    /// [`crate::vec_geom::EPS`]), or an offset that is not finite.
    #[must_use]
    pub fn new(normal: Vec3, offset: f64) -> Option<Self> {
        let normal = normal.normalized()?;
        offset.is_finite().then_some(Self { normal, offset })
    }
    /// The plane through `point` with the given normal, made unit as in [`Self::new`].
    #[must_use]
    pub fn through(point: Vec3, normal: Vec3) -> Option<Self> {
        let normal = normal.normalized()?;
        Self::new(normal, normal.dot(point))
    }
    /// The unit normal.
    #[must_use]
    pub fn normal(&self) -> Vec3 {
        self.normal
    }
    /// How far the plane lies from the origin along its normal.
    #[must_use]
    pub fn offset(&self) -> f64 {
        self.offset
    }
    /// The signed distance of `p` from the plane, positive on the normal's side.
    #[must_use]
    pub fn height(&self, p: Vec3) -> f64 {
        self.normal.dot(p) - self.offset
    }
    /// The mirror image of a point.
    #[must_use]
    pub fn reflect(&self, p: Vec3) -> Vec3 {
        p - self.normal * (2.0 * self.height(p))
    }
    /// The mirror image of a direction or displacement.
    #[must_use]
    pub fn reflect_vector(&self, v: Vec3) -> Vec3 {
        v - self.normal * (2.0 * self.normal.dot(v))
    }
    /// The foot of a point on the plane.
    #[must_use]
    pub fn project(&self, p: Vec3) -> Vec3 {
        p - self.normal * self.height(p)
    }
    /// The part of a displacement along the plane. `None` when nothing is left of it, or it is not
    /// finite.
    #[must_use]
    pub fn along(&self, v: Vec3) -> Option<Vec3> {
        nonzero(v - self.normal * self.normal.dot(v))
    }
    /// The plane carried by a linear `map` of the coordinates; its normal keeps to the side its own
    /// image points to. `None` when the map flattens it: the images of two unit directions along
    /// the plane then span no normal that [`Self::new`] takes.
    #[must_use]
    pub fn mapped(&self, map: impl Fn(Vec3) -> Vec3) -> Option<Self> {
        let along = self.normal.any_perp();
        let normal = map(along).cross(map(self.normal.cross(along)));
        let side = normal.dot(map(self.normal));
        Self::through(
            map(self.normal * self.offset),
            if side < 0.0 { -normal } else { normal },
        )
    }
}

fn nonzero(v: Vec3) -> Option<Vec3> {
    (v.is_finite() && v.len() >= 1e-9).then_some(v)
}

/// An axis divided into `sectors` equal turns, right-handed about its direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircularAxis {
    point: Vec3,
    direction: Vec3,
    sectors: usize,
}

impl CircularAxis {
    /// The axis through `point` along `direction`, made unit here, with 2 to [`MAX_SECTORS`]
    /// sectors. It keeps its point nearest the origin, so one axis has one description. `None` for
    /// another count, a direction of no length, as [`Vec3Geom::normalized`] measures it (not finite,
    /// or not above [`crate::vec_geom::EPS`]), or a point that is not finite.
    #[must_use]
    pub fn new(point: Vec3, direction: Vec3, sectors: usize) -> Option<Self> {
        let direction = direction.normalized()?;
        let point = point - direction * direction.dot(point);
        ((2..=MAX_SECTORS).contains(&sectors) && point.is_finite()).then_some(Self {
            point,
            direction,
            sectors,
        })
    }
    /// The parallel axis through `point`, with as many sectors.
    #[must_use]
    pub fn at(&self, point: Vec3) -> Self {
        Self {
            point: point - self.direction * self.direction.dot(point),
            ..*self
        }
    }
    /// The axis point nearest the origin.
    #[must_use]
    pub fn point(&self) -> Vec3 {
        self.point
    }
    /// The unit direction.
    #[must_use]
    pub fn direction(&self) -> Vec3 {
        self.direction
    }
    /// The number of sectors.
    #[must_use]
    pub fn sectors(&self) -> usize {
        self.sectors
    }
    /// The angle of `p` about the axis, from a direction that is the same for every point.
    #[must_use]
    pub fn angle(&self, p: Vec3) -> f64 {
        let (x, r) = (self.direction.any_perp(), p - self.point);
        det::atan2(r.dot(self.direction.cross(x)), r.dot(x))
    }
    /// `p` turned by `steps` sectors about the line through `about` along the direction.
    fn turned(&self, about: Vec3, p: Vec3, steps: usize) -> Vec3 {
        let angle = TAU * steps as f64 / self.sectors as f64;
        rotate_about(p, about, self.direction, angle)
    }
    /// The foot of a point on the axis.
    fn project(&self, p: Vec3) -> Vec3 {
        self.point + self.direction * self.direction.dot(p - self.point)
    }
}

/// A symmetry as the map that carries each part of a shape onto the next: `order` steps of it bring
/// everything back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SymmetryMap {
    /// The mirror about a plane, of order 2. It reverses the sense of turning.
    Mirror(MirrorPlane),
    /// The turn by one sector about an axis, of order `sectors`.
    Circular(CircularAxis),
}

impl SymmetryMap {
    /// How many steps bring everything back.
    #[must_use]
    pub fn order(&self) -> usize {
        match self {
            Self::Mirror(_) => 2,
            Self::Circular(axis) => axis.sectors,
        }
    }
    /// A point after `steps` steps; `order` steps return `p` itself.
    #[must_use]
    pub fn point(&self, p: Vec3, steps: usize) -> Vec3 {
        match (self, steps % self.order()) {
            (_, 0) => p,
            (Self::Mirror(plane), _) => plane.reflect(p),
            (Self::Circular(axis), k) => axis.turned(axis.point, p, k),
        }
    }
    /// A direction or displacement after `steps` steps.
    #[must_use]
    pub fn vector(&self, v: Vec3, steps: usize) -> Vec3 {
        match (self, steps % self.order()) {
            (_, 0) => v,
            (Self::Mirror(plane), _) => plane.reflect_vector(v),
            (Self::Circular(axis), k) => axis.turned(Vec3::ZERO, v, k),
        }
    }
    /// The point nearest `p` that the symmetry leaves where it is: its foot on the plane or the axis.
    #[must_use]
    pub fn project(&self, p: Vec3) -> Vec3 {
        match self {
            Self::Mirror(plane) => plane.project(p),
            Self::Circular(axis) => axis.project(p),
        }
    }
    /// The part of a displacement the symmetry leaves as it is: along the plane or the axis. `None`
    /// when nothing is left of it, or it is not finite.
    #[must_use]
    pub fn along(&self, v: Vec3) -> Option<Vec3> {
        match self {
            Self::Mirror(plane) => plane.along(v),
            Self::Circular(axis) => nonzero(axis.direction * axis.direction.dot(v)),
        }
    }
    /// The distance of `p` from the plane or the axis.
    #[must_use]
    pub fn distance(&self, p: Vec3) -> f64 {
        match self {
            Self::Mirror(plane) => plane.height(p).abs(),
            Self::Circular(axis) => p.dist(axis.project(p)),
        }
    }
    /// The mean of copies of one point, each given with the steps that lead to it. `None` without
    /// copies.
    #[must_use]
    pub fn mean(&self, copies: impl IntoIterator<Item = (usize, Vec3)>) -> Option<Vec3> {
        let (mut sum, mut count) = (Vec3::ZERO, 0_usize);
        for (steps, p) in copies {
            sum += self.point(p, self.order() - steps % self.order());
            count += 1;
        }
        (count > 0).then(|| sum / count as f64)
    }
    /// The plane or the axis carried by a linear `map` of the coordinates. `None` when the map
    /// flattens it: a plane as in [`MirrorPlane::mapped`], an axis when the image of its direction
    /// is none that [`CircularAxis::new`] takes.
    #[must_use]
    pub fn mapped(&self, map: impl Fn(Vec3) -> Vec3) -> Option<Self> {
        match self {
            Self::Mirror(plane) => plane.mapped(map).map(Self::Mirror),
            Self::Circular(axis) => {
                CircularAxis::new(map(axis.point), map(axis.direction), axis.sectors)
                    .map(Self::Circular)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// About z = 2, looked at from below: heights change sides, images do not.
    #[test]
    fn a_mirror_reflects_and_projects() {
        let plane =
            MirrorPlane::through(Vec3::new(7.0, 0.0, 2.0), Vec3::new(0.0, 0.0, -3.0)).unwrap();
        assert_eq!((plane.normal(), plane.offset()), (-Vec3::Z, -2.0));
        let p = Vec3::new(1.0, 2.0, 5.0);
        assert_eq!(
            (plane.height(p), plane.reflect(p), plane.project(p)),
            (-3.0, Vec3::new(1.0, 2.0, -1.0), Vec3::new(1.0, 2.0, 2.0))
        );
        assert_eq!(
            (plane.reflect_vector(p), plane.along(p)),
            (Vec3::new(1.0, 2.0, -5.0), Some(Vec3::new(1.0, 2.0, 0.0)))
        );
        for v in [Vec3::Z, Vec3::new(1e-10, 0.0, 4.0), Vec3::X * f64::NAN] {
            assert_eq!(plane.along(v), None);
        }
        assert_eq!(MirrorPlane::new(Vec3::ZERO, 0.0), None);
        assert_eq!(MirrorPlane::new(Vec3::X, f64::NAN), None);
        assert_eq!(
            MirrorPlane::through(Vec3::new(f64::INFINITY, 0.0, 0.0), Vec3::X),
            None
        );
    }

    /// x + y = 2 scaled by 3 is x + y = 6; x = 1 under (2x, y, -z) is x = 2, still facing +X.
    #[test]
    fn a_plane_follows_a_linear_map() {
        let mapped = |normal, offset, map: fn(Vec3) -> Vec3| {
            let plane = MirrorPlane::new(normal, offset)?.mapped(map)?;
            Some((plane.normal(), plane.offset()))
        };
        let diagonal = Vec3::new(1.0, 1.0, 0.0) / 2.0_f64.sqrt();
        let (normal, offset) = mapped(diagonal, 2.0_f64.sqrt(), |v| v * 3.0).unwrap();
        assert!(normal.dist(diagonal) < 1e-15 && (offset - 18.0_f64.sqrt()).abs() < 1e-12);
        assert_eq!(
            mapped(Vec3::X, 1.0, |v| Vec3::new(2.0 * v.x, v.y, -v.z)),
            Some((Vec3::X, 2.0))
        );
        assert_eq!(mapped(Vec3::X, 1.0, |v| Vec3::new(v.x, 0.0, v.z)), None);
    }

    #[test]
    fn keep_up_yaw_preserves_up_and_refuses_horizontal_or_steep_planes() {
        let max_tilt = 30.0_f64.to_radians();
        // Horizontal mirror plane (n = Z) must be refused instead of flipping 90 deg.
        let horiz = keep_up_yaw(Vec3::Z, Vec3::X, Vec3::Z, max_tilt);
        assert!(
            matches!(horiz, Err(KeepUpError::TiltedFromBase { tilt_deg }) if (tilt_deg - 90.0).abs() < 1e-9)
        );

        // 45 deg tilted plane exceeds 30 deg limit -> refused.
        let steep = keep_up_yaw(Vec3::new(1.0, 0.0, 1.0), Vec3::X, Vec3::Z, max_tilt);
        assert!(
            matches!(steep, Err(KeepUpError::TiltedFromBase { tilt_deg }) if (tilt_deg - 45.0).abs() < 1e-6)
        );

        // 30 deg yaw + 3 deg tilt -> pure yaw of -30 deg around Z, reporting 3 deg tilt.
        let yaw_in = 30.0_f64.to_radians();
        let tilt_in = 3.0_f64.to_radians();
        let n = Vec3::new(
            yaw_in.cos() * tilt_in.cos(),
            yaw_in.sin() * tilt_in.cos(),
            tilt_in.sin(),
        );
        let got = keep_up_yaw(n, Vec3::X, Vec3::Z, max_tilt).unwrap();
        assert!((got.tilt_deg - 3.0).abs() < 1e-6, "{got:?}");
        assert!((got.yaw_rad + yaw_in).abs() < 1e-9, "{got:?}");
    }

    /// Quarter turns about the line x = 5, y = 0.
    #[test]
    fn a_circular_axis_turns_and_projects() {
        let axis =
            CircularAxis::new(Vec3::new(5.0, 0.0, 7.0), Vec3::new(0.0, 0.0, 2.0), 4).unwrap();
        assert_eq!(
            (axis.point(), axis.direction(), axis.sectors()),
            (Vec3::new(5.0, 0.0, 0.0), Vec3::Z, 4)
        );
        let map = SymmetryMap::Circular(axis);
        let p = Vec3::new(6.0, 0.0, 1.0);
        for (steps, turned) in [
            (1, Vec3::new(5.0, 1.0, 1.0)),
            (2, Vec3::new(4.0, 0.0, 1.0)),
            (7, Vec3::new(5.0, -1.0, 1.0)),
        ] {
            assert!(map.point(p, steps).dist(turned) < 1e-14, "{steps}");
        }
        assert_eq!((map.order(), map.point(p, 4)), (4, p));
        // (5, 1, 1) is one step on from p, (4, 0, 4) is two steps on from (6, 0, 4).
        let mean = map
            .mean([(1, Vec3::new(5.0, 1.0, 1.0)), (2, Vec3::new(4.0, 0.0, 4.0))])
            .unwrap();
        assert!(mean.dist(Vec3::new(6.0, 0.0, 2.5)) < 1e-14);
        assert_eq!(map.mean([]), None);
        assert!(
            map.vector(Vec3::new(1.0, 0.0, 3.0), 3)
                .dist(Vec3::new(0.0, -1.0, 3.0))
                < 1e-14
        );
        let q = Vec3::new(8.0, 4.0, -2.0);
        assert_eq!(
            (map.project(q), map.distance(q)),
            (Vec3::new(5.0, 0.0, -2.0), 5.0)
        );
        assert_eq!(
            (map.along(q), map.along(Vec3::X)),
            (Some(Vec3::new(0.0, 0.0, -2.0)), None)
        );
        let beside = CircularAxis::new(q, Vec3::Z, 4).unwrap();
        assert_eq!(axis.at(q), beside);
        let quarter = (axis.angle(map.point(p, 1)) - axis.angle(p)).rem_euclid(TAU);
        assert!((quarter - TAU / 4.0).abs() < 1e-14);
        for (point, direction, sectors) in [
            (Vec3::ZERO, Vec3::Z, 1),
            (Vec3::ZERO, Vec3::Z, 65),
            (Vec3::ZERO, Vec3::ZERO, 4),
        ] {
            assert_eq!(CircularAxis::new(point, direction, sectors), None);
        }
        assert_eq!(
            CircularAxis::new(Vec3::new(f64::NAN, 0.0, 0.0), Vec3::Z, 4),
            None
        );
        let doubled = CircularAxis::new(Vec3::X * 10.0, Vec3::Z, 4).map(SymmetryMap::Circular);
        assert_eq!(
            (
                map.mapped(|v| v * 2.0),
                map.mapped(|v| Vec3::new(v.x, v.y, 0.0))
            ),
            (doubled, None)
        );
    }

    /// x = 2: a mirror returns after two steps, for points and displacements.
    #[test]
    fn a_mirror_is_a_map_of_order_two() {
        let plane = MirrorPlane::new(Vec3::X, 2.0).unwrap();
        let (map, p) = (SymmetryMap::Mirror(plane), Vec3::new(5.0, 1.0, 0.0));
        assert_eq!(
            (map.order(), map.distance(p), map.project(p)),
            (2, 3.0, Vec3::new(2.0, 1.0, 0.0))
        );
        assert_eq!(
            (map.point(p, 1), map.point(p, 2)),
            (Vec3::new(-1.0, 1.0, 0.0), p)
        );
        assert_eq!(
            (map.vector(p, 3), map.vector(p, 4)),
            (Vec3::new(-5.0, 1.0, 0.0), p)
        );
        assert_eq!(
            map.mapped(|v| v * 2.0),
            MirrorPlane::new(Vec3::X, 4.0).map(SymmetryMap::Mirror)
        );
    }
}
