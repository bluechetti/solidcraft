//! The geometry of the plane handle the scan tools share (`ui-egui`'s `plane_handle`): a square
//! drawn on a plane and an arrow on its normal that moves it. The app draws and drags; the points
//! it draws are worked out here.

use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;

/// A plane through `origin`, facing `normal` (any length but zero).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub origin: Vec3,
    pub normal: Vec3,
}

impl Plane {
    /// The plane moved `shift` along its normal, the normal made unit length; `None` for a zero normal.
    pub fn shifted(self, shift: f64) -> Option<Plane> {
        let n = self.normal.normalized()?;
        Some(Plane { origin: self.origin + n * shift, normal: n })
    }

    /// The plane moved to pass through the foot of `middle` on it: where a square drawn round
    /// what was found on the plane is centred.
    pub fn centred_on(self, middle: Vec3) -> Option<Plane> {
        let n = self.normal.normalized()?;
        Some(Plane { origin: middle - n * (middle - self.origin).dot(n), normal: n })
    }

    /// Two directions in the plane, square to its normal and to each other.
    pub fn axes(self) -> Option<(Vec3, Vec3)> {
        let n = self.normal.normalized()?;
        let x = n.cross(Vec3::Z).normalized().or_else(|| n.cross(Vec3::X).normalized())?;
        Some((x, n.cross(x)))
    }

    /// The closed outline of a square `half` each way about the origin: five corners, the first again last.
    pub fn square(self, half: f64) -> Option<[Vec3; 5]> {
        let (x, y) = self.axes()?;
        let c = |a: f64, b: f64| self.origin + x * (a * half) + y * (b * half);
        Some([c(-1.0, -1.0), c(1.0, -1.0), c(1.0, 1.0), c(-1.0, 1.0), c(-1.0, -1.0)])
    }

    /// The plane with its origin moved `along` its first axis ([`Plane::axes`]): where a second,
    /// smaller handle on the same plane sits, off the first one's arrow.
    pub fn beside(self, along: f64) -> Option<Plane> {
        let (x, _) = self.axes()?;
        Some(Plane { origin: self.origin + x * along, normal: self.normal })
    }

    /// The arrow's foot (the origin) and tip, `length` along the normal.
    pub fn arrow(self, length: f64) -> Option<(Vec3, Vec3)> {
        let n = self.normal.normalized()?;
        Some((self.origin, self.origin + n * length))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plane_moves_along_its_unit_normal_and_its_square_lies_on_it() {
        let p = Plane { origin: Vec3::new(1.0, 2.0, 3.0), normal: Vec3::new(0.0, 0.0, 5.0) };
        let moved = p.shifted(2.0).unwrap();
        assert_eq!(moved.origin, Vec3::new(1.0, 2.0, 5.0));
        assert!((moved.normal.len() - 1.0).abs() < 1e-12);
        let square = moved.square(3.0).unwrap();
        assert_eq!(square[0], square[4]);
        for c in square {
            assert!((c.z - 5.0).abs() < 1e-12 && ((c.x - 1.0).abs() - 3.0).abs() < 1e-12);
        }
        let (foot, tip) = moved.arrow(4.0).unwrap();
        assert_eq!((foot, tip), (Vec3::new(1.0, 2.0, 5.0), Vec3::new(1.0, 2.0, 9.0)));
        let beside = moved.beside(2.0).unwrap();
        assert!((beside.origin.z - 5.0).abs() < 1e-12 && (beside.origin.dist(moved.origin) - 2.0).abs() < 1e-12, "on the plane, 2 off");
    }

    #[test]
    fn a_plane_facing_z_still_has_axes_and_centring_keeps_it_on_the_plane() {
        let p = Plane { origin: Vec3::ZERO, normal: Vec3::Z };
        let (x, y) = p.axes().unwrap();
        assert!(x.dot(Vec3::Z).abs() < 1e-12 && y.dot(Vec3::Z).abs() < 1e-12 && x.dot(y).abs() < 1e-12);
        let c = p.centred_on(Vec3::new(4.0, 5.0, 6.0)).unwrap();
        assert_eq!(c.origin, Vec3::new(4.0, 5.0, 0.0));
        assert!(Plane { origin: Vec3::ZERO, normal: Vec3::ZERO }.shifted(1.0).is_none());
    }
}
