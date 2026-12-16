//! The direction a hole is drilled in, from the faces at the spot where it starts.
use cad_values::Vec3;

use crate::vec_geom::Vec3Geom;

/// The direction to drill along the unit `dir` from a spot where faces with the unit outward
/// `normals` meet (none: `dir` as given).
///
/// Within `square_cos` (the cosine of the angle) of square into a face there, it is drilled square
/// to that face: a drill aimed a hair off leaves a countersink's rim a few millionths of a
/// millimetre off the face, which a boolean can neither join nor tell apart. A direction kept as
/// given (not `mirror`) snaps only where it leaves no face there, so one aimed out of the part
/// stays out.
///
/// With `mirror`, a direction that enters no face there is mirrored in the face it leaves most
/// squarely, so the hole goes in at the same angle.
#[must_use]
pub fn drill_direction(normals: &[Vec3], dir: Vec3, mirror: bool, square_cos: f64) -> Vec3 {
    if let Some(n) = normals
        .iter()
        .copied()
        .min_by(|a, b| a.dot(dir).total_cmp(&b.dot(dir)))
        && n.dot(dir) < -square_cos
        && (mirror || normals.iter().all(|m| m.dot(dir) <= 1e-9))
    {
        return -n;
    }
    if !mirror || normals.iter().any(|n| n.dot(dir) < -1e-9) {
        return dir;
    }
    match normals
        .iter()
        .copied()
        .max_by(|a, b| a.dot(dir).total_cmp(&b.dot(dir)))
    {
        Some(n) if n.dot(dir) > 1e-9 => (dir - n * (2.0 * n.dot(dir))).normalized().unwrap_or(dir),
        _ => dir,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// About a ten-thousandth of a radian.
    const SQUARE_COS: f64 = 0.999_999_995;
    const UP: Vec3 = Vec3::new(0.0, 0.0, 1.0);
    const DOWN: Vec3 = Vec3::new(0.0, 0.0, -1.0);

    fn off_square(by: f64, z: f64) -> Vec3 {
        Vec3::new(by.sin(), 0.0, z * by.cos())
    }

    #[test]
    fn a_hair_off_square_into_a_face_is_drilled_square_to_it() {
        for mirror in [false, true] {
            assert_eq!(
                drill_direction(&[UP], off_square(1e-6, -1.0), mirror, SQUARE_COS),
                DOWN,
                "mirror {mirror}"
            );
            let aimed = off_square(1e-3, -1.0);
            assert_eq!(
                drill_direction(&[UP], aimed, mirror, SQUARE_COS),
                aimed,
                "mirror {mirror}: an angle given on purpose stays"
            );
        }
    }

    #[test]
    fn a_direction_out_of_the_part_is_mirrored_in_only_when_asked() {
        let out = off_square(0.5, 1.0);
        assert_eq!(drill_direction(&[UP], out, false, SQUARE_COS), out);
        let into = drill_direction(&[UP], out, true, SQUARE_COS);
        assert!((into - off_square(0.5, -1.0)).len() < 1e-15, "{into:?}");
    }

    #[test]
    fn a_direction_that_enters_one_face_and_leaves_another_is_kept() {
        // At an edge of a box, down the side face: square into the top, along the side.
        let side = Vec3::new(1.0, 0.0, 0.0);
        let aimed = off_square(1e-6, -1.0);
        assert_eq!(
            drill_direction(&[UP, side], aimed, false, SQUARE_COS),
            aimed,
            "it leaves the side face, so a direction kept as given does not snap"
        );
        assert_eq!(
            drill_direction(&[UP, side], aimed, true, SQUARE_COS),
            DOWN,
            "mirrored ones do"
        );
        let slanted = off_square(0.5, -1.0);
        assert_eq!(
            drill_direction(&[UP, side], slanted, true, SQUARE_COS),
            slanted
        );
    }

    #[test]
    fn no_face_or_one_the_direction_runs_along_keeps_the_direction() {
        let along = Vec3::new(1.0, 0.0, 0.0);
        for mirror in [false, true] {
            assert_eq!(drill_direction(&[], DOWN, mirror, SQUARE_COS), DOWN);
            assert_eq!(drill_direction(&[UP], along, mirror, SQUARE_COS), along);
        }
    }
}
