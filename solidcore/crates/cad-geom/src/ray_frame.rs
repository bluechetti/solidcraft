//! A ray in the frame of a watertight ray-triangle test, for picking on a display mesh.
//!
//! Moved from solidcore's `eval::forms_view_queries` (and `solidcore-ops`' wrapper of it), which
//! re-export it, so the kernel and an application that picks a mesh without a kernel run one
//! implementation. The arithmetic is the kernel's, operation for operation, after one test of its
//! own: a triangle all to one side of the ray is missed ([`RayFrame::hit`]).

/// A ray in the frame of a watertight triangle test: its dominant axis becomes z; x and
/// y follow it cyclically, swapped to keep the frame right-handed when the ray runs towards −z.
pub struct RayFrame {
    o: [f64; 3],
    kx: usize,
    ky: usize,
    kz: usize,
    s: [f64; 3],
}

fn comp(v: [f64; 3], k: usize) -> f64 {
    match k {
        0 => v[0],
        1 => v[1],
        _ => v[2],
    }
}

impl RayFrame {
    /// Prepare a ray with a finite nonzero dominant direction; `None` for a direction that is
    /// zero or not finite.
    pub fn new(origin: impl Into<[f64; 3]>, direction: impl Into<[f64; 3]>) -> Option<Self> {
        let (o, dir) = (origin.into(), direction.into());
        let a = [dir[0].abs(), dir[1].abs(), dir[2].abs()];
        let kz = if a[0] >= a[1] && a[0] >= a[2] {
            0
        } else if a[1] >= a[2] {
            1
        } else {
            2
        };
        let dz = comp(dir, kz);
        if !(dz.is_finite() && dz != 0.0) {
            return None;
        }
        let (mut kx, mut ky) = ((kz + 1) % 3, (kz + 2) % 3);
        if dz < 0.0 {
            std::mem::swap(&mut kx, &mut ky);
        }
        Some(Self {
            o,
            kx,
            ky,
            kz,
            s: [comp(dir, kx) / dz, comp(dir, ky) / dz, 1.0 / dz],
        })
    }

    /// A vertex in the ray's frame: (x, y) across the ray, z scaled along it.
    fn frame(&self, p: [f64; 3]) -> (f64, f64, f64) {
        let q = crate::vector::sub(p, self.o);
        let z = comp(q, self.kz);
        (
            comp(q, self.kx) - self.s[0] * z,
            comp(q, self.ky) - self.s[1] * z,
            self.s[2] * z,
        )
    }

    /// The distance along the ray to triangle `[pa, pb, pc]` (`None`: missed, or not in front).
    ///
    /// Rounding keeps order, so the side of an edge the ray runs on (`u`, `v`, `w`) is never told
    /// the wrong way round, only as 0 where it is not quite. So the ray never slips through
    /// between triangles; but seen edge-on, the ray in its plane, a triangle was also hit by a ray
    /// that passes beside it, where a 0 stood for the one side that told so (on a flat wall turned
    /// out of the axes, by rays 12 mm from the triangle). One with all its corners to one side of
    /// the ray is therefore missed first.
    pub fn hit<P: Into<[f64; 3]>>(&self, [pa, pb, pc]: [P; 3]) -> Option<f64> {
        let ((ax, ay, az), (bx, by, bz), (cx, cy, cz)) = (
            self.frame(pa.into()),
            self.frame(pb.into()),
            self.frame(pc.into()),
        );
        let beside = |a: f64, b: f64, c: f64| {
            (a > 0.0 && b > 0.0 && c > 0.0) || (a < 0.0 && b < 0.0 && c < 0.0)
        };
        if beside(ax, bx, cx) || beside(ay, by, cy) {
            return None;
        }
        let u = cx * by - cy * bx;
        let v = ax * cy - ay * cx;
        let w = bx * ay - by * ax;
        if (u < 0.0 || v < 0.0 || w < 0.0) && (u > 0.0 || v > 0.0 || w > 0.0) {
            return None;
        }
        let det = u + v + w;
        if det == 0.0 {
            return None;
        }
        let t = (u * az + v * bz + w * cz) / det;
        (t.is_finite() && t > 1e-9).then_some(t)
    }

    /// The least distance along the ray at which [`RayFrame::hit`] can answer for a triangle with
    /// its corners in the box from `lo` to `hi`; `None` when it answers for none, so a search
    /// leaves the box out and finds what trying every triangle finds.
    ///
    /// No tolerance is needed. A corner's place in the ray's frame is made by differences with and
    /// products by the ray's own numbers, and rounding keeps order, so the same steps on the box's
    /// sides bound it to the bit, and `hit` misses a triangle all to one side of the ray. Its
    /// distance is a mean of the corners' weighted by `u`, `v` and `w`, so no less than the least
    /// of them but for a few roundings (7 parts in 10^16), which the distance given allows for.
    /// A box with a side that is not a number is never left out.
    pub fn reach(&self, lo: [f64; 3], hi: [f64; 3]) -> Option<f64> {
        let side = |k: usize| {
            let o = comp(self.o, k);
            (comp(lo, k) - o, comp(hi, k) - o)
        };
        let z = side(self.kz);
        let times = |s: f64| {
            if s < 0.0 {
                (s * z.1, s * z.0)
            } else {
                (s * z.0, s * z.1)
            }
        };
        let across = |(least, most): (f64, f64), s: f64| {
            let shift = times(s);
            (least - shift.1, most - shift.0)
        };
        let (x, y) = (
            across(side(self.kx), self.s[0]),
            across(side(self.ky), self.s[1]),
        );
        let (near, far) = times(self.s[2]);
        if x.0 > 0.0 || x.1 < 0.0 || y.0 > 0.0 || y.1 < 0.0 || far <= 0.0 {
            return None;
        }
        Some(if near > 0.0 {
            near * (1.0 - 1e-12)
        } else {
            0.0
        })
    }

    /// The foremost hit in buffer order, ignoring absent triangles. The first wins a tie.
    pub fn nearest<P: Into<[f64; 3]>>(
        &self,
        triangles: impl Iterator<Item = Option<[P; 3]>>,
    ) -> Option<(f64, usize)> {
        triangles
            .enumerate()
            .filter_map(|(i, triangle)| Some((self.hit(triangle?)?, i)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }
}

#[cfg(test)]
mod tests {
    use super::RayFrame;

    #[test]
    fn a_ray_down_z_hits_the_triangle_under_it_at_its_height_and_misses_beside_it() {
        let frame = RayFrame::new([0.2, 0.2, 5.0], [0.0, 0.0, -1.0]).unwrap();
        let triangle = [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]];
        assert_eq!(frame.hit(triangle), Some(4.0));
        let beside = triangle.map(|[x, y, z]| [x + 2.0, y, z]);
        assert_eq!(frame.hit(beside), None);
        assert_eq!(
            frame.nearest([None, Some(beside), Some(triangle)].into_iter()),
            Some((4.0, 2))
        );
    }

    /// xorshift64*, in [-1, 1).
    fn random(seed: &mut u64) -> f64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    /// Two unit vectors square to each other, turned out of the axes.
    fn turned(seed: &mut u64) -> [[f64; 3]; 2] {
        use crate::vector::{cross, unit};
        loop {
            let mut v = || [random(seed), random(seed), random(seed)];
            if let Some(a) = unit(v())
                && let Some(b) = unit(cross(a, v()))
            {
                return [a, b];
            }
        }
    }

    #[test]
    fn a_ray_in_a_walls_plane_hits_no_triangle_it_passes_beside() {
        let mut seed = 0x9e37_79b9_7f4a_7c15;
        let mut passed_in_plane = 0;
        for _ in 0..400 {
            let [along, up] = turned(&mut seed);
            let corner = [0.0; 3].map(|_| random(&mut seed) * 50.0);
            let at = |i: usize, j: usize| {
                [0, 1, 2].map(|k| corner[k] + i as f64 * along[k] + j as f64 * up[k])
            };
            // From one corner of the wall's squares towards another, so in the wall's plane.
            let mut pick = || ((random(&mut seed) + 1.0) * 5.0) as usize;
            let (from, to) = (at(pick(), pick()), at(pick(), pick()));
            let Some(dir) = crate::vector::unit(crate::vector::sub(to, from)) else {
                continue;
            };
            let o = [0, 1, 2].map(|k| from[k] - dir[k] * 7.0);
            let frame = RayFrame::new(o, dir).unwrap();
            for (i, j) in (0..10).flat_map(|i| (0..10).map(move |j| (i, j))) {
                let middle = [0, 1, 2].map(|k| (at(i, j)[k] + at(i + 1, j + 1)[k]) / 2.0);
                let off =
                    crate::vector::length(crate::vector::cross(crate::vector::sub(middle, o), dir));
                // The square's triangles reach no farther than half its diagonal from its middle.
                if off > 0.75 {
                    passed_in_plane += 1;
                    for triangle in [
                        [at(i, j), at(i + 1, j), at(i + 1, j + 1)],
                        [at(i, j), at(i + 1, j + 1), at(i, j + 1)],
                    ] {
                        assert_eq!(
                            frame.hit(triangle),
                            None,
                            "{triangle:?} {off} mm off the ray"
                        );
                    }
                }
            }
        }
        assert!(passed_in_plane > 10_000, "{passed_in_plane}");
    }

    #[test]
    fn a_box_is_left_out_only_when_nothing_in_it_is_hit() {
        let mut seed = 0x2545_f491_4f6c_dd1d;
        let (mut hits, mut left_out) = (0, 0);
        for case in 0..200_000 {
            let far = [0.0, 1e3, 1e8][case % 3];
            let mut v = |by: f64| [0.0; 3].map(|_| far + random(&mut seed) * by);
            let mut triangle = [v(1.0), v(1.0), v(1.0)];
            if case % 5 == 0 {
                // A needle, all but without area.
                triangle[2] =
                    [0, 1, 2].map(|k| triangle[0][k] + (triangle[1][k] - triangle[0][k]) * 0.3);
            }
            let o = v(4.0);
            let target = if case % 4 == 0 { triangle[1] } else { v(1.0) };
            let mut dir = crate::vector::sub(target, o);
            if case % 7 == 0 {
                dir[case % 3] = 0.0;
            }
            let Some(frame) = RayFrame::new(o, dir) else {
                continue;
            };
            let side = |pick: fn(f64, f64) -> f64| {
                [0, 1, 2].map(|k| pick(pick(triangle[0][k], triangle[1][k]), triangle[2][k]))
            };
            let from = frame.reach(side(f64::min), side(f64::max));
            left_out += usize::from(from.is_none());
            if let Some(t) = frame.hit(triangle) {
                hits += 1;
                assert!(
                    from.is_some_and(|from| from <= t),
                    "case {case}: hit at {t}, the box from {from:?}"
                );
            }
        }
        assert!(hits > 10_000 && left_out > 10_000, "{hits} {left_out}");
        // A box with a side that is not a number is kept.
        let frame = RayFrame::new([0.0; 3], [0.0, 0.0, 1.0]).unwrap();
        assert_eq!(
            frame.reach([f64::NAN, -1.0, 2.0], [f64::NAN, 1.0, 3.0]),
            Some(2.0 * (1.0 - 1e-12))
        );
        assert_eq!(
            frame.reach([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]),
            None
        );
    }

    #[test]
    fn a_zero_or_non_finite_direction_has_no_frame() {
        assert!(RayFrame::new([0.0; 3], [0.0; 3]).is_none());
        assert!(RayFrame::new([0.0; 3], [f64::NAN, 0.0, 0.0]).is_none());
    }
}
