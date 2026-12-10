//! The indexed triangle mesh a plan evaluates to. The type is the neutral display mesh
//! (`cad-mesh`, docs/design/kernel-layer.md §3), re-exported here so solidcore's paths keep
//! naming it; what turning it into another form needs of the kernel stays here.

pub use cad_mesh::{Mesh, MeshBufferLimits};

/// The triangles of `mesh` as the indexed mesh exchange formats carry: positions and
/// triangles, no normals, edges or face ids.
#[must_use]
pub fn faceted(mesh: &Mesh) -> solidcore::faceted_exchange::mesh::Mesh {
    solidcore::faceted_exchange::mesh::Mesh::new(
        mesh.positions.iter().map(|p| [p.x, p.y, p.z]).collect(),
        mesh.triangles.clone(),
    )
}

use crate::vec::VecExt as _;
use solidcore_record::Vec3;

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
/// ([`Mesh::is_flat`]: a mesh body's, as a scan's millions of triangles are kept). The mesh type
/// is `cad-mesh`'s, which computes no geometry, so a flat triangle's normal is worked out here.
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
}
