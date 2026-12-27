//! Points of a Free Form turned, scaled or lined up together: where each goes, from where it is.
//! Edit Surface's turn ring, scale handle and Line Up, and `scan.edit_surface`'s `arrange`.
//!
//! Total: a direction of no length, or a number that is not finite, gives `None`.

use cad_geom::det::DetMath as _;

use cad_values::Vec3;
use solidcraft_geom::Vec3Geom;

/// A change to points as a group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arrange {
    /// Turned about the line through `centre` along `axis`, by an angle in radians, the way a right
    /// hand's fingers curl round it.
    Turn { centre: Vec3, axis: Vec3, angle: f64 },
    /// Drawn toward `centre`, or away from it: each `factor` times as far as it was.
    Scale { centre: Vec3, factor: f64 },
    /// Given the same X (`axis` 0), Y (1) or Z (2), `at`; the other two stay.
    LineUp { axis: usize, at: f64 },
}

impl Arrange {
    /// Where each of `points` goes, in order.
    pub fn places(&self, points: &[Vec3]) -> Option<Vec<Vec3>> {
        let out: Vec<Vec3> = match *self {
            Arrange::Turn { centre, axis, angle } => {
                let n = axis.normalized().filter(|_| angle.is_finite())?;
                let (sin, cos) = (angle.det_sin(), angle.det_cos());
                points
                    .iter()
                    .map(|p| {
                        let d = *p - centre;
                        centre + d * cos + n.cross(d) * sin + n * (n.dot(d) * (1.0 - cos))
                    })
                    .collect()
            }
            // Not to a point or inside out: the faces would fold.
            Arrange::Scale { centre, factor } if factor > 0.0 => points.iter().map(|p| centre + (*p - centre) * factor).collect(),
            Arrange::Scale { .. } => return None,
            Arrange::LineUp { axis, at } => points
                .iter()
                .map(|p| match axis {
                    0 => Some(Vec3::new(at, p.y, p.z)),
                    1 => Some(Vec3::new(p.x, at, p.z)),
                    2 => Some(Vec3::new(p.x, p.y, at)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        };
        out.iter().all(|p| p.is_finite()).then_some(out)
    }
}

/// The middle of `points`: the mean of them.
pub fn middle(points: &[Vec3]) -> Option<Vec3> {
    let n = points.len();
    (n > 0).then(|| points.iter().fold(Vec3::ZERO, |sum, p| sum + *p) * (1.0 / n as f64)).filter(|c| c.is_finite())
}

/// The way a surface faces over several places, from its normals there: their mean, each turned to
/// agree with the first (the faces of a Free Form need not all run the same way round). `None`
/// when they cancel out.
pub fn facing(normals: &[Vec3]) -> Option<Vec3> {
    let first = normals.first()?;
    let sum = normals.iter().fold(Vec3::ZERO, |sum, n| if n.dot(*first) < 0.0 { sum - *n } else { sum + *n });
    sum.normalized().filter(|_| sum.len() > 1e-6 * normals.len() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_turn_scale_and_line_up_about_their_middle() {
        let square = [Vec3::new(0.0, 0.0, 1.0), Vec3::new(4.0, 0.0, 1.0), Vec3::new(4.0, 2.0, 1.0), Vec3::new(0.0, 2.0, 1.0)];
        let centre = middle(&square).unwrap();
        assert!(centre.dist(Vec3::new(2.0, 1.0, 1.0)) < 1e-12);
        // A quarter turn about Z, by a right hand: +X goes to +Y.
        let turned = Arrange::Turn { centre, axis: Vec3::new(0.0, 0.0, 5.0), angle: std::f64::consts::FRAC_PI_2 }.places(&square).unwrap();
        assert!(turned[1].dist(Vec3::new(3.0, 3.0, 1.0)) < 1e-12, "{:?}", turned[1]);
        let twice = Arrange::Scale { centre, factor: 2.0 }.places(&square).unwrap();
        assert!(twice[0].dist(Vec3::new(-2.0, -1.0, 1.0)) < 1e-12);
        let level = Arrange::LineUp { axis: 1, at: 1.0 }.places(&square).unwrap();
        assert!(level.iter().zip(&square).all(|(a, b)| a.y == 1.0 && a.x == b.x && a.z == b.z));
    }

    #[test]
    fn what_cannot_be_done_is_none() {
        let p = [Vec3::X];
        assert!(Arrange::Turn { centre: Vec3::ZERO, axis: Vec3::ZERO, angle: 1.0 }.places(&p).is_none());
        assert!(Arrange::Turn { centre: Vec3::ZERO, axis: Vec3::Z, angle: f64::NAN }.places(&p).is_none());
        assert!(Arrange::Scale { centre: Vec3::ZERO, factor: 0.0 }.places(&p).is_none());
        assert!(Arrange::Scale { centre: Vec3::ZERO, factor: f64::INFINITY }.places(&p).is_none());
        assert!(Arrange::LineUp { axis: 3, at: 0.0 }.places(&p).is_none());
        assert!(middle(&[]).is_none() && facing(&[]).is_none());
        // Faces that run opposite ways round still face one way together.
        assert!(facing(&[Vec3::Z, -Vec3::Z, Vec3::Z]).unwrap().dist(Vec3::Z) < 1e-12);
    }
}
