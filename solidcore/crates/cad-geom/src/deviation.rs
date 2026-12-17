//! Combining scan-to-model distances across closed solids and open surface bodies (fitted faces).
//!
//! Coverage ("is this scan point already modeled?") is unsigned against the union of closed solids
//! and open surfaces. Interior sign ("extra" material inside a solid) exists only relative to
//! closed solids: an open surface has no interior volume, so scan points lying behind its normal
//! must never be classified as interior/extra material.

use std::hash::Hasher;

use cad_mesh::Mesh;

use crate::hash::BitsHasher;

/// Append only the positions, triangles, and offset `tri_face` labels of `part` onto `combined`,
/// returning the next `face_offset`. Keeps flat-mesh representation (`normals` left empty) for
/// deviation and coverage measurement.
#[must_use]
pub fn append_surface(combined: &mut Mesh, part: &Mesh, face_offset: u32) -> u32 {
    let base = u32::try_from(combined.positions.len()).unwrap_or(u32::MAX);
    combined.positions.extend_from_slice(&part.positions);
    combined.triangles.extend(part.triangles.iter().map(|t| {
        [
            t[0].saturating_add(base),
            t[1].saturating_add(base),
            t[2].saturating_add(base),
        ]
    }));
    let tri_count = part.triangles.len();
    let mut max_face = 0u32;
    for i in 0..tri_count {
        let f = part.tri_face.get(i).copied().unwrap_or(0);
        if f > max_face {
            max_face = f;
        }
        combined.tri_face.push(f.saturating_add(face_offset));
    }
    let face_count = if tri_count == 0 {
        0
    } else {
        max_face.saturating_add(1)
    };
    face_offset.saturating_add(face_count)
}

/// Deterministic content fingerprint `(positions.len(), triangles.len(), hash)` of a mesh's
/// geometry (bit-for-bit vertex coordinates and triangle index triples) for cache keying without
/// cloning full vertex/triangle buffers.
#[must_use]
pub fn mesh_fingerprint(mesh: &Mesh) -> (usize, usize, u64) {
    let mut h = BitsHasher::default();
    h.write_usize(mesh.positions.len());
    h.write_usize(mesh.triangles.len());
    for p in &mesh.positions {
        h.write_u64(p.x.to_bits());
        h.write_u64(p.y.to_bits());
        h.write_u64(p.z.to_bits());
    }
    for t in &mesh.triangles {
        h.write_u32(t[0]);
        h.write_u32(t[1]);
        h.write_u32(t[2]);
    }
    (mesh.positions.len(), mesh.triangles.len(), h.finish())
}

/// Combine a signed distance to closed solids (`solid_signed`, negative inside a closed solid)
/// and an unsigned distance to open surface bodies (`fitted_unsigned >= 0`) at `tolerance`.
///
/// - When `fitted_unsigned` is non-finite (`NaN` / `INFINITY`, e.g. no fitted faces present or
///   outside reach), returns `solid_signed` (or `f32::NAN` when both are absent).
/// - Otherwise takes the minimum unsigned distance `d_all = min(|solid_signed|, fitted_unsigned)`,
///   and assigns negative sign *only* when a closed solid strictly contains the point
///   (`solid_signed < 0.0`) and no fitted face explains it within `tolerance` (`d_all > tolerance`).
#[must_use]
pub fn hybrid_distance(solid_signed: Option<f32>, fitted_unsigned: f32, tolerance: f32) -> f32 {
    let solid = solid_signed.filter(|d| d.is_finite());
    let fitted = fitted_unsigned.is_finite().then_some(fitted_unsigned.abs());
    let d_all = match (solid, fitted) {
        (Some(ds), Some(df)) => ds.abs().min(df),
        (Some(ds), None) => return ds,
        (None, Some(df)) => return df,
        (None, None) => return f32::NAN,
    };
    let inside_solid = solid.is_some_and(|ds| ds < 0.0) && d_all > tolerance;
    if inside_solid { -d_all } else { d_all }
}

/// Combine two independent `borne_out` area totals `(within_area, checked_area, beyond_area, all_area)`
/// into exact area-weighted `(model_on, added)` shares (`None` when the corresponding denominator is
/// non-positive).
#[must_use]
pub fn combine_borne_totals(
    within_a: f64,
    checked_a: f64,
    beyond_a: f64,
    all_a: f64,
    within_b: f64,
    checked_b: f64,
    beyond_b: f64,
    all_b: f64,
) -> (Option<f64>, Option<f64>) {
    let checked = checked_a + checked_b;
    let all = all_a + all_b;
    let model_on = (checked > 0.0).then_some((within_a + within_b) / checked);
    let added = (all > 0.0).then_some((beyond_a + beyond_b) / all);
    (model_on, added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_keeps_solid_sign_only_when_uncovered() {
        // Pure solid matches bit-for-bit.
        assert_eq!(hybrid_distance(Some(-2.5), f32::NAN, 0.2), -2.5);
        assert_eq!(hybrid_distance(Some(1.25), f32::NAN, 0.2), 1.25);

        // Open fitted face alone is always non-negative.
        assert_eq!(hybrid_distance(None, 3.0, 0.2), 3.0);
        assert_eq!(hybrid_distance(None, -3.0, 0.2), 3.0);

        // Point covered by fitted face within tolerance is positive/explained even if inside solid.
        assert_eq!(hybrid_distance(Some(-2.0), 0.05, 0.2), 0.05);

        // Point inside solid and uncovered by fitted face stays negative (extra).
        assert_eq!(hybrid_distance(Some(-1.5), 4.0, 0.2), -1.5);
        // Point inside solid closer to fitted face (still > tolerance) keeps negative solid sign.
        assert_eq!(hybrid_distance(Some(-3.0), 1.0, 0.2), -1.0);

        // Point outside solid and uncovered by fitted face stays positive (missing).
        assert_eq!(hybrid_distance(Some(3.0), 1.0, 0.2), 1.0);

        // Neither finite -> NaN.
        assert!(hybrid_distance(None, f32::NAN, 0.2).is_nan());
    }

    #[test]
    fn borne_totals_combine_by_area() {
        let (on, added) = combine_borne_totals(8.0, 10.0, 1.0, 10.0, 18.0, 20.0, 2.0, 20.0);
        assert!((on.unwrap() - 26.0 / 30.0).abs() < 1e-12);
        assert!((added.unwrap() - 3.0 / 30.0).abs() < 1e-12);
        assert_eq!(combine_borne_totals(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0), (None, None));
    }
}
