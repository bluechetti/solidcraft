//! The indexed triangle mesh a plan evaluates to, with its edge polylines and how each edge is
//! drawn. Data and presentation only: what a mesh measures (volume, a ray's hits, inside) is the
//! kernel's, never decided from a display mesh.

use serde::{Deserialize, Serialize};
use solidcore_record::Vec3;

use crate::vec::VecExt as _;

/// The normal a flat triangle with corners `a`, `b`, `c` is lit with: its plane's, of unit
/// length, facing where the corners turn counter-clockwise; +Z for one with no area.
#[must_use]
pub fn flat_normal(a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    (b - a)
        .cross(c - a)
        .normalized()
        .unwrap_or(Vec3::new(0.0, 0.0, 1.0))
}

/// Counts accepted by a consumer of display buffers and their face labels.
#[derive(Clone, Copy, Debug)]
pub struct MeshBufferLimits {
    /// Maximum vertex positions and normals.
    pub positions: usize,
    /// Maximum indexed triangles.
    pub triangles: usize,
    /// Maximum edge polylines.
    pub edges: usize,
    /// Maximum total points across all edge polylines.
    pub stations: usize,
    /// Exclusive upper bound on face labels.
    pub faces: usize,
    /// An explicit label for unowned whole-surface display, allowed by the
    /// consumer's authoritative source rather than inferred from the buffers.
    pub unowned_face: Option<u32>,
}

/// An indexed triangle mesh with per-vertex normals, a face id per triangle (the B-rep face it
/// came from) and edge polylines (B-rep edges for display and picking, or mesh outlines).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Mesh {
    /// Vertex positions.
    pub positions: Vec<Vec3>,
    /// Vertex normals, one per position, or none: every triangle lit flat with its own normal
    /// ([`Mesh::is_flat`]).
    pub normals: Vec<Vec3>,
    /// Triangles as vertex index triples (counter-clockwise seen from outside).
    pub triangles: Vec<[u32; 3]>,
    /// B-rep face index per triangle.
    pub tri_face: Vec<u32>,
    /// Edge polylines; mesh outlines have `display_only_edges` set.
    pub edges: Vec<Vec<Vec3>>,
    /// These polylines belong to a triangle mesh, not selectable B-rep edges. Rebuilt with
    /// the display mesh; never part of the saved design's geometry.
    #[serde(skip)]
    pub display_only_edges: bool,
    /// Per edge: a seam between two pieces of the same smooth surface (not drawn).
    #[serde(default)]
    pub seams: Vec<bool>,
    /// Display-only tangent joins. Edge identities, picking and face groups stay intact.
    #[serde(skip)]
    pub smooth_edges: Vec<bool>,
    /// Display-protected boundaries: certified current creases or authored splits.
    /// Overrides coarse seam fits; not a geometric/topological authority.
    #[serde(skip)]
    pub sharp_edges: Vec<bool>,
    /// Per edge: the B-rep faces it bounds (one or two).
    #[serde(default)]
    pub edge_faces: Vec<Vec<u32>>,
}

impl Mesh {
    /// Validate only buffer sizes, finite coordinates, indices and metadata
    /// shape. This performs no geometric measurement or construction.
    #[must_use]
    pub fn buffers_within(&self, limits: MeshBufferLimits) -> bool {
        let finite =
            |point: &Vec3| point.x.is_finite() && point.y.is_finite() && point.z.is_finite();
        let valid_face =
            |face: u32| (face as usize) < limits.faces || limits.unowned_face == Some(face);
        self.positions.len() <= limits.positions
            && self.normals.len() == self.positions.len()
            && self.triangles.len() <= limits.triangles
            && self.tri_face.len() == self.triangles.len()
            && self.edges.len() <= limits.edges
            && [
                self.seams.len(),
                self.smooth_edges.len(),
                self.sharp_edges.len(),
                self.edge_faces.len(),
            ]
            .into_iter()
            .all(|count| count <= self.edges.len())
            && self
                .edges
                .iter()
                .try_fold(0usize, |sum, edge| {
                    sum.checked_add(edge.len())
                        .filter(|&sum| sum <= limits.stations)
                })
                .is_some()
            && self.positions.iter().all(finite)
            && self.normals.iter().all(finite)
            && self
                .triangles
                .iter()
                .flatten()
                .all(|&vertex| (vertex as usize) < self.positions.len())
            && self.tri_face.iter().copied().all(valid_face)
            && self.edges.iter().flatten().all(finite)
            && self
                .edge_faces
                .iter()
                .all(|faces| faces.len() <= 2 && faces.iter().copied().all(valid_face))
    }

    /// Indexed corners in drawing order.
    #[must_use]
    pub fn triangle_indices(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// Append one display triangle together with its source face label.
    pub fn push_triangle(&mut self, corners: [u32; 3], face: u32) {
        self.triangles.push(corners);
        self.tri_face.push(face);
    }

    /// Keep and relabel triangles by source face. On error both buffers stay intact.
    pub fn remap_faces<E>(
        &mut self,
        mut map: impl FnMut(u32) -> Result<Option<u32>, E>,
    ) -> Result<(), E> {
        let mut triangles = Vec::new();
        let mut faces = Vec::new();
        for (&triangle, &source) in self.triangles.iter().zip(&self.tri_face) {
            if let Some(face) = map(source)? {
                triangles.push(triangle);
                faces.push(face);
            }
        }
        self.triangles = triangles;
        self.tri_face = faces;
        Ok(())
    }

    /// The number of triangles stored in the mesh.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    /// Visibility in shaded edge presentation, independent of selection/topology.
    #[must_use]
    pub fn shaded_edge_visible(&self, index: usize) -> bool {
        self.edge_visible(index) && !self.smooth_edges.get(index).copied().unwrap_or(false)
    }

    /// Visibility in wireframe, including triangle-mesh outlines without B-rep identities.
    #[must_use]
    pub fn edge_visible(&self, index: usize) -> bool {
        !self.seams.get(index).copied().unwrap_or(false)
            || self.sharp_edges.get(index).copied().unwrap_or(false)
    }

    /// Whether edge `index` can be picked: a visible B-rep edge, not a mesh outline.
    #[must_use]
    pub fn edge_pickable(&self, index: usize) -> bool {
        !self.display_only_edges && self.edge_visible(index)
    }

    /// Edges bounding face `f`.
    #[must_use]
    pub fn face_edges(&self, f: u32) -> Vec<usize> {
        self.edge_faces
            .iter()
            .enumerate()
            .filter(|(_, fs)| fs.contains(&f))
            .map(|(i, _)| i)
            .collect()
    }

    /// The corners of triangle `t`, `None` where an index is out of range.
    #[must_use]
    pub fn tri(&self, t: &[u32; 3]) -> Option<[Vec3; 3]> {
        Some([
            *self.positions.get(t[0] as usize)?,
            *self.positions.get(t[1] as usize)?,
            *self.positions.get(t[2] as usize)?,
        ])
    }

    /// Every triangle is lit flat, with its own normal: the mesh has no normals, and its
    /// triangles share their corners (a mesh body's, as a scan's millions of triangles are
    /// kept), so a corner has no normal of its own. [`Mesh::corner_normals`] reads either kind.
    #[must_use]
    pub fn is_flat(&self) -> bool {
        self.normals.is_empty() && !self.triangles.is_empty()
    }

    /// The normals triangle `t`'s corners are lit with: the vertices' own, or in a flat mesh
    /// ([`Mesh::is_flat`]) each the triangle's ([`flat_normal`]). `None` when a corner is out
    /// of range.
    #[must_use]
    pub fn corner_normals(&self, t: &[u32; 3]) -> Option<[Vec3; 3]> {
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

    /// Each triangle's corners with the normals they are lit with ([`Mesh::corner_normals`]),
    /// in order; a triangle with a corner out of range is left out.
    pub fn lit_corners(&self) -> impl Iterator<Item = [(Vec3, Vec3); 3]> + '_ {
        self.triangles.iter().filter_map(|t| {
            let ([a, b, c], [na, nb, nc]) = (self.tri(t)?, self.corner_normals(t)?);
            Some([(a, na), (b, nb), (c, nc)])
        })
    }

    /// This mesh with a normal for every vertex: itself, or a flat one ([`Mesh::is_flat`]) with
    /// each triangle given three corners of its own lit with its normal, in the triangles' order
    /// (a triangle with a corner out of range left out). For a reader that takes normals by
    /// vertex; it costs a large mesh several times its memory, so a viewport reads
    /// [`Mesh::corner_normals`] instead.
    #[must_use]
    pub fn with_normals(&self) -> std::borrow::Cow<'_, Mesh> {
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

    /// The triangles as the indexed mesh exchange formats carry: positions and triangles, no
    /// normals, edges or face ids.
    #[must_use]
    pub fn faceted(&self) -> solidcore::faceted_exchange::mesh::Mesh {
        solidcore::faceted_exchange::mesh::Mesh::new(
            self.positions.iter().map(|p| [p.x, p.y, p.z]).collect(),
            self.triangles.clone(),
        )
    }

    /// How many B-rep faces have triangles: fewer than the body's faces when one could not
    /// be meshed.
    #[must_use]
    pub fn faces_with_triangles(&self) -> usize {
        self.tri_face
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: MeshBufferLimits = MeshBufferLimits {
        positions: 3,
        triangles: 1,
        edges: 2,
        stations: 3,
        faces: 8,
        unowned_face: None,
    };

    fn fixture() -> Mesh {
        Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            normals: vec![Vec3::Z; 3],
            triangles: vec![[0, 1, 2]],
            tri_face: vec![7],
            edges: vec![vec![Vec3::ZERO, Vec3::X], vec![Vec3::Y]],
            seams: vec![true],
            smooth_edges: vec![false, true],
            sharp_edges: vec![true],
            edge_faces: vec![vec![6, 7], vec![7]],
            ..Mesh::default()
        }
    }

    #[test]
    fn display_buffer_limits_check_each_count_and_preserve_optional_metadata() {
        let mesh = fixture();
        assert!(mesh.buffers_within(LIMITS));
        for limits in [
            MeshBufferLimits {
                positions: 2,
                ..LIMITS
            },
            MeshBufferLimits {
                triangles: 0,
                ..LIMITS
            },
            MeshBufferLimits { edges: 1, ..LIMITS },
            MeshBufferLimits {
                stations: 2,
                ..LIMITS
            },
            MeshBufferLimits { faces: 7, ..LIMITS },
        ] {
            assert!(!mesh.buffers_within(limits));
        }
        let mut optional = mesh.clone();
        optional.seams.clear();
        optional.smooth_edges.clear();
        optional.sharp_edges.clear();
        optional.edge_faces.clear();
        assert!(optional.buffers_within(LIMITS));
        assert!(Mesh::default().buffers_within(MeshBufferLimits {
            positions: 0,
            triangles: 0,
            edges: 0,
            stations: 0,
            faces: 0,
            unowned_face: None
        }));
        optional.triangles[0] = [0, 0, 0];
        assert!(
            optional.buffers_within(LIMITS),
            "geometric regularity is not a buffer property"
        );
    }

    #[test]
    fn display_buffer_limits_refuse_nonfinite_indices_and_malformed_metadata() {
        for defect in 0..13 {
            let mut mesh = fixture();
            match defect {
                0 => mesh.positions[1].x = f64::NAN,
                1 => mesh.normals[1].y = f64::INFINITY,
                2 => mesh.edges[0][1].z = f64::NEG_INFINITY,
                3 => {
                    mesh.normals.pop();
                }
                4 => mesh.triangles[0][2] = 3,
                5 => {
                    mesh.tri_face.clear();
                }
                6 => mesh.tri_face[0] = 8,
                7 => mesh.seams.extend([false, false]),
                8 => mesh.smooth_edges.push(false),
                9 => mesh.sharp_edges.extend([false, false]),
                10 => mesh.edge_faces.push(vec![]),
                11 => mesh.edge_faces[0].push(6),
                _ => mesh.edge_faces[0][1] = 8,
            }
            assert!(!mesh.buffers_within(LIMITS), "defect {defect}");
        }
    }

    #[test]
    fn display_buffer_limits_require_explicit_whole_surface_label_permission() {
        let mut mesh = fixture();
        mesh.tri_face[0] = u32::MAX;
        mesh.edge_faces[0][1] = u32::MAX;
        assert!(!mesh.buffers_within(LIMITS));
        let permitted = MeshBufferLimits {
            unowned_face: Some(u32::MAX),
            ..LIMITS
        };
        assert!(mesh.buffers_within(permitted));
        mesh.tri_face[0] = 8;
        assert!(!mesh.buffers_within(permitted));
        mesh.tri_face[0] = u32::MAX;
        mesh.edge_faces[0][1] = 8;
        assert!(!mesh.buffers_within(permitted));
    }
}
