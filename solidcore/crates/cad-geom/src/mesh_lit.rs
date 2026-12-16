//! How a display mesh's corners are lit: each by its vertex's normal, or in a flat mesh
//! ([`Mesh::is_flat`]: a mesh body's, as a scan's millions of triangles are kept) each by its
//! triangle's own. `cad-mesh` holds the mesh and computes no geometry, so the triangle's normal is
//! worked out here.
use cad_mesh::Mesh;
use cad_values::Vec3;

use crate::vec_geom::Vec3Geom;

/// The normal a flat triangle with corners `a`, `b`, `c` is lit with: its plane's, of unit
/// length, facing where the corners turn counter-clockwise; +Z for one with no area.
#[must_use]
pub fn flat_normal(a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    (b - a)
        .cross(c - a)
        .normalized()
        .unwrap_or(Vec3::new(0.0, 0.0, 1.0))
}

/// How a mesh's corners are lit, whether it holds a normal for each vertex or none
/// ([`Mesh::is_flat`]).
pub trait MeshLit {
    /// The normals triangle `t`'s corners are lit with: the vertices' own, or in a flat mesh
    /// ([`Mesh::is_flat`]) each the triangle's ([`flat_normal`]). `None` when a corner is out
    /// of range.
    #[must_use]
    fn corner_normals(&self, t: &[u32; 3]) -> Option<[Vec3; 3]>;

    /// Each triangle's corners with the normals they are lit with ([`MeshLit::corner_normals`]),
    /// in order; a triangle with a corner out of range is left out.
    fn lit_corners(&self) -> impl Iterator<Item = [(Vec3, Vec3); 3]> + '_;

    /// This mesh with a normal for every vertex: itself, or a flat one ([`Mesh::is_flat`]) with
    /// each triangle given three corners of its own lit with its normal, in the triangles' order
    /// (a triangle with a corner out of range left out). For a reader that takes normals by
    /// vertex; it costs a large mesh several times its memory, so a viewport reads
    /// [`MeshLit::corner_normals`] instead.
    #[must_use]
    fn with_normals(&self) -> std::borrow::Cow<'_, Mesh>;

    /// How many vertices [`MeshLit::with_normals`] gives, without making it: a reader sizes its
    /// buffers by it. A flat mesh's triangles with a corner out of range are counted too.
    #[must_use]
    fn lit_vertex_count(&self) -> usize;
}

impl MeshLit for Mesh {
    fn corner_normals(&self, t: &[u32; 3]) -> Option<[Vec3; 3]> {
        if self.normals.is_empty() {
            let [a, b, c] = self.tri(t)?;
            return Some([flat_normal(a, b, c); 3]);
        }
        Some([
            *self.normals.get(t[0] as usize)?,
            *self.normals.get(t[1] as usize)?,
            *self.normals.get(t[2] as usize)?,
        ])
    }

    fn lit_corners(&self) -> impl Iterator<Item = [(Vec3, Vec3); 3]> + '_ {
        self.triangles.iter().filter_map(|t| {
            let ([a, b, c], [na, nb, nc]) = (self.tri(t)?, self.corner_normals(t)?);
            Some([(a, na), (b, nb), (c, nc)])
        })
    }

    fn with_normals(&self) -> std::borrow::Cow<'_, Mesh> {
        if !self.is_flat() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut out = Mesh {
            edges: self.edges.clone(),
            display_only_edges: self.display_only_edges,
            ..Mesh::default()
        };
        out.seams.clone_from(&self.seams);
        out.smooth_edges.clone_from(&self.smooth_edges);
        out.sharp_edges.clone_from(&self.sharp_edges);
        out.edge_faces.clone_from(&self.edge_faces);
        out.positions.reserve_exact(self.triangles.len() * 3);
        out.normals.reserve_exact(self.triangles.len() * 3);
        out.triangles.reserve_exact(self.triangles.len());
        for (i, t) in self.triangles.iter().enumerate() {
            let Some([a, b, c]) = self.tri(t) else {
                continue;
            };
            let base = u32::try_from(out.positions.len()).unwrap_or(u32::MAX);
            out.positions.extend([a, b, c]);
            out.normals.extend([flat_normal(a, b, c); 3]);
            out.triangles
                .push([base, base.saturating_add(1), base.saturating_add(2)]);
            out.tri_face.extend(self.tri_face.get(i));
        }
        std::borrow::Cow::Owned(out)
    }

    fn lit_vertex_count(&self) -> usize {
        if self.is_flat() {
            self.triangles.len() * 3
        } else {
            self.positions.len()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two triangles of a square standing on X, sharing two corners, and a fifth point neither uses.
    fn square() -> Mesh {
        Mesh {
            positions: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 1.0),
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::new(9.0, 9.0, 9.0),
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            tri_face: vec![4, 7],
            ..Mesh::default()
        }
    }

    #[test]
    fn a_flat_mesh_is_lit_by_its_triangles_and_counts_a_corner_for_each() {
        let flat = square();
        let front = Vec3::new(0.0, -1.0, 0.0);
        assert_eq!(flat.corner_normals(&[0, 1, 2]), Some([front; 3]));
        assert_eq!(flat.corner_normals(&[0, 1, 5]), None);
        assert_eq!(flat.lit_vertex_count(), 6);
        let lit = flat.with_normals();
        assert_eq!(
            (lit.positions.len(), lit.normals.len()),
            (6, 6),
            "as many as were counted"
        );
        assert_eq!(lit.tri_face, [4, 7]);
        assert!(flat.lit_corners().flatten().all(|(_, n)| n == front));
    }

    #[test]
    fn a_mesh_with_normals_is_lit_by_them_and_is_its_own_lit_copy() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        let smooth = Mesh {
            normals: vec![up; 5],
            ..square()
        };
        assert_eq!(smooth.corner_normals(&[0, 1, 2]), Some([up; 3]));
        assert_eq!(smooth.lit_vertex_count(), 5);
        assert!(matches!(
            smooth.with_normals(),
            std::borrow::Cow::Borrowed(_)
        ));
        assert_eq!(
            Mesh::default().lit_vertex_count(),
            0,
            "a mesh with nothing in it"
        );
    }

    #[test]
    fn a_triangle_with_no_area_is_lit_from_above() {
        let p = Vec3::new(1.0, 2.0, 3.0);
        assert_eq!(flat_normal(p, p, p), Vec3::new(0.0, 0.0, 1.0));
    }
}
