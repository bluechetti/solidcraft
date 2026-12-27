//! Mesh bodies: triangles without a B-rep (imported 3MF/STL). They render, measure, move and
//! export; B-rep features refuse them.

use cad_geom::det::DetMath as _;
use solidcraft_geom::prelude::*;
use std::collections::HashMap;

use solidcore_record::Vec3;
use solidcraft_geom::Mesh;

use crate::body::{Body, FaceInfo};
use crate::{KernelError, Result};

// The fork's own parts of this file, kept apart so that upstream's changes here merge.
mod outline;
mod sides;
mod weld;
pub(crate) use outline::outlines;
#[cfg(test)]
use outline::*;
pub(crate) use sides::edge_count;
use sides::*;
use weld::*;
pub use weld::{weld_exact, weld_exact_with};

/// Most triangles in one mesh body, and most vertices a mesh file may give one: kernel-api's, so
/// every build names them.
pub use solidcraft_kernel_api::op_values::{MAX_TRIANGLES, MAX_VERTICES};

/// Indexed triangles with shared vertices, wound counter-clockwise seen from outside.
#[derive(Clone, Debug, Default)]
pub struct TriMesh {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// Shading normals per triangle corner, in the triangles' order, or none (each triangle lit
    /// flat). The body keeps them beside its mesh ([`Body::triangle_corner_normals`]); they never
    /// change which triangles share a side.
    pub corner_normals: Vec<[Vec3; 3]>,
}

impl TriMesh {
    /// The mesh a body keeps ([`Body::display_mesh`]): these triangles in order, sharing their
    /// corners, each lit flat ([`Mesh::is_flat`]: no normals), with the body's outlines
    /// ([`outlines`]). One copy serves the kernel, the viewport and picking: a scan's
    /// triangles are not held twice.
    pub(crate) fn into_kept(self) -> Mesh {
        let edges = outlines(&self.positions, &self.triangles);
        Mesh {
            tri_face: vec![0; self.triangles.len()],
            positions: self.positions,
            triangles: self.triangles,
            edges,
            display_only_edges: true,
            ..Mesh::default()
        }
    }

    /// Signed volume ×6.
    fn volume6(&self) -> f64 {
        self.triangles
            .iter()
            .filter_map(|t| Some((self.positions.get(t[0] as usize)?, self.positions.get(t[1] as usize)?, self.positions.get(t[2] as usize)?)))
            .map(|(a, b, c)| a.dot(b.cross(*c)))
            .sum()
    }
}

/// The one face that a mesh body reports, measured on its oriented facets.
pub(crate) fn face_info(points: &[Vec3], triangles: &[[u32; 3]]) -> Result<FaceInfo> {
    let measures = cad_geom::mass::faceted_area_properties(points, triangles, crate::watch::stopped);
    let (area, centroid, plane_normal) = measures.ok_or_else(|| {
        if crate::watch::stopped() {
            KernelError::Stopped("mesh face measurement cancelled".into())
        } else {
            KernelError::Invalid("mesh face area or centroid unavailable".into())
        }
    })?;
    Ok(FaceInfo { index: 0, area, centroid, plane_normal })
}

/// A mesh body from triangles (`positions` in mm). Coincident vertices are merged, degenerate
/// triangles dropped, and a closed mesh with inward winding is turned outward.
pub fn mesh_body(positions: &[Vec3], triangles: &[[u32; 3]]) -> Result<Body> {
    mesh_body_with_normals(positions, triangles, &[])
}

/// Create a reduced copy using SolidCore's checked connectivity, without import-time welding.
/// Exact duplicates and proven zero-area facets are removed before simplification.
/// Returns the mesh and its achieved triangle count.
pub fn reduce_mesh(body: &Body, target: usize) -> Result<(Body, usize)> {
    reduce_mesh_with_cleanup(body, target).map(|(mesh, achieved, _)| (mesh, achieved))
}

/// Like `reduce_mesh`, also returning how many exact zero-area facets were dropped.
pub fn reduce_mesh_with_cleanup(body: &Body, target: usize) -> Result<(Body, usize, usize)> {
    let (positions, triangles) = body.triangle_mesh().ok_or_else(|| KernelError::Invalid("select a mesh body".into()))?;
    let points: Vec<[f64; 3]> = positions.iter().map(|p| [p.x, p.y, p.z]).collect();
    let normals: Vec<[f64; 3]> = body.triangle_corner_normals().unwrap_or_default().iter().flatten().map(|n| [n.x, n.y, n.z]).collect();
    let run = || solidcore_ops::reduce_mesh(&points, triangles.as_flattened(), (!normals.is_empty()).then_some(normals.as_slice()), target);
    let reduction = match solidcraft_smlib::stop::token() {
        Some(token) => solidcore_ops::cancel::within(&token, run),
        None => run(),
    }
    .map_err(|e| match e {
        e @ (solidcore_ops::Error::Refused { .. }
        | solidcore_ops::Error::MeshReductionTriangleUncertain { .. }
        | solidcore_ops::Error::MeshReductionBoundarySeal { .. }) => KernelError::Invalid(format!("mesh reduction failed: {e}")),
        solidcore_ops::Error::Internal(m) => KernelError::Internal(format!("mesh reduction: {m}")),
        e => KernelError::Failed(format!("mesh reduction failed: {e}")),
    })?;
    let mesh = TriMesh {
        positions: reduction.positions.into_iter().map(Vec3::from).collect(),
        triangles: reduction.indices.as_chunks::<3>().0.to_vec(),
        corner_normals: reduction.corner_normals.as_deref().unwrap_or_default().as_chunks::<3>().0.iter().map(|n| n.map(Vec3::from)).collect(),
    };
    Ok((Body::of_mesh(mesh, reduction.closed).with_color(body.color()), reduction.reduced_triangles, reduction.removed_degenerate_triangles))
}

/// A mesh with optional independent, finite nonzero shading normals per triangle corner.
/// Welding and winding repair affect geometric indices; seams never affect connectivity.
pub fn mesh_body_with_normals(positions: &[Vec3], triangles: &[[u32; 3]], normals: &[[Vec3; 3]]) -> Result<Body> {
    body_from(|i| positions.get(i).copied().unwrap_or(Vec3::ZERO), positions.len(), triangles, normals)
}

/// A mesh whose reader marked fan diagonals (vertex index pairs of the sides a polygon fan
/// split added inside a face), built as [`mesh_body_with_normals`]; the diagonals follow their
/// vertices through the weld ([`Body::fan_diagonals`]).
pub fn mesh_body_with_fan_diagonals(positions: &[Vec3], triangles: &[[u32; 3]], normals: &[[Vec3; 3]], fan_diagonals: &[[u32; 2]]) -> Result<Body> {
    body_with_fan_diagonals(|i| positions.get(i).copied().unwrap_or(Vec3::ZERO), positions.len(), triangles, normals, fan_diagonals)
}

/// [`body_from`] with the reader's fan diagonals carried onto the welded vertices: a pair that
/// welded onto one vertex marks no side and is left out. A fan split adds fewer diagonals than
/// triangles, so the triangle limit bounds their count too.
fn body_with_fan_diagonals(
    point: impl Fn(usize) -> Vec3 + Sync,
    count: usize,
    triangles: &[[u32; 3]],
    normals: &[[Vec3; 3]],
    fan_diagonals: &[[u32; 2]],
) -> Result<Body> {
    if fan_diagonals.is_empty() {
        return body_from(point, count, triangles, normals);
    }
    if fan_diagonals.len() > MAX_TRIANGLES {
        return Err(KernelError::Invalid(format!("mesh with {} fan diagonals (limit {MAX_TRIANGLES})", fan_diagonals.len())));
    }
    if fan_diagonals.iter().flatten().any(|&i| i as usize >= count) {
        return Err(KernelError::Invalid("mesh fan diagonal refers to a missing vertex".into()));
    }
    // The weld as body_from will do it, for where each vertex goes: the second weld, of the
    // welded points, finds nothing more to merge.
    let (points, welded, remap) = weld_mapped(&point, count, triangles)?;
    let mut body = body_from(|i| points.get(i).copied().unwrap_or(Vec3::ZERO), points.len(), &welded, normals)?;
    let place = |i: u32| remap.as_ref().map_or(Some(i), |r| r.get(i as usize).copied());
    let kept: Vec<[u32; 2]> = fan_diagonals.iter().filter_map(|&[a, b]| Some([place(a)?, place(b)?])).filter(|[a, b]| a != b).collect();
    body.mesh_fan_diagonals = Some(std::sync::Arc::new(kept));
    Ok(body)
}

/// [`mesh_body_with_normals`] from positions held flat, x, y, z for each (as a design keeps a
/// mesh import), without a copy of them or of the triangles.
pub fn mesh_body_flat(positions: &[f64], triangles: &[[u32; 3]], normals: &[[Vec3; 3]]) -> Result<Body> {
    let (points, rest) = positions.as_chunks::<3>();
    if !rest.is_empty() {
        return Err(KernelError::Invalid("mesh positions are not whole points".into()));
    }
    body_from(|i| points.get(i).map_or(Vec3::ZERO, |c| Vec3::new(c[0], c[1], c[2])), points.len(), triangles, normals)
}

/// What [`mesh_body`] refuses, checked without building the body: too many triangles, a
/// coordinate that is not finite or is huge, a corner that names no vertex, or no triangle with
/// three different corners. An import checks a file with it; the body is built once, when the
/// design is worked out.
pub fn check_mesh(positions: &[Vec3], triangles: &[[u32; 3]]) -> Result<()> {
    check_counts_and_points(positions.iter().copied(), triangles)?;
    let mut any = false;
    for t in triangles {
        let (Some(a), Some(b), Some(c)) = (positions.get(t[0] as usize), positions.get(t[1] as usize), positions.get(t[2] as usize)) else {
            return Err(missing_vertex());
        };
        // Different corners after the exact merge: different coordinates, bit for bit.
        let (a, b, c) = (bits(*a), bits(*b), bits(*c));
        any |= a != b && b != c && c != a;
    }
    if !any {
        return Err(no_triangles());
    }
    Ok(())
}

/// The body of `count` points (`point(i)` the `i`th), `triangles` and, when there are any, each
/// triangle's corner `normals`.
fn body_from(point: impl Fn(usize) -> Vec3 + Sync, count: usize, triangles: &[[u32; 3]], normals: &[[Vec3; 3]]) -> Result<Body> {
    let _span = solidcraft_profile::span("kernel", "mesh_body");
    check_counts_and_points((0..count).map(&point), triangles)?;
    if !normals.is_empty() && (normals.len() != triangles.len() || normals.iter().flatten().any(|n| !n.is_finite() || n.normalized().is_none())) {
        return Err(KernelError::Invalid("mesh shading normals must contain three finite nonzero vectors per triangle".into()));
    }
    let (positions, mut triangles) = weld(point, count, triangles)?;
    let proper = |t: &[u32; 3]| t[0] != t[1] && t[1] != t[2] && t[2] != t[0];
    let mut corner_normals = Vec::new();
    if normals.is_empty() {
        triangles.retain(proper);
    } else {
        (triangles, corner_normals) = triangles.iter().zip(normals).filter(|(t, _)| proper(t)).map(|(t, n)| (*t, *n)).unzip();
    }
    if triangles.is_empty() {
        return Err(no_triangles());
    }
    let mut out = TriMesh { positions, triangles, corner_normals };
    let closed = unify_winding(&mut out);
    if closed && out.volume6() < 0.0 {
        for (i, t) in out.triangles.iter_mut().enumerate() {
            t.swap(1, 2);
            if let Some(n) = out.corner_normals.get_mut(i) {
                n.swap(1, 2);
            }
        }
    }
    Ok(Body::of_mesh(out, closed))
}

fn check_counts_and_points(mut positions: impl Iterator<Item = Vec3>, triangles: &[[u32; 3]]) -> Result<()> {
    if triangles.len() > MAX_TRIANGLES {
        return Err(KernelError::Invalid(format!("mesh with {} triangles (limit {MAX_TRIANGLES})", triangles.len())));
    }
    if positions.any(|p| !(p.is_finite() && p.x.abs() < 1e9 && p.y.abs() < 1e9 && p.z.abs() < 1e9)) {
        return Err(KernelError::Invalid("mesh with non-finite or huge coordinates".into()));
    }
    Ok(())
}

fn missing_vertex() -> KernelError {
    KernelError::Invalid("mesh triangle refers to a missing vertex".into())
}

fn no_triangles() -> KernelError {
    KernelError::Invalid("mesh has no triangles".into())
}

/// The mesh a body keeps as it is shown: itself when every vertex is a triangle's corner, else a
/// copy without the others ([`Body::display_mesh`]).
fn shown(kept: &std::sync::Arc<Mesh>) -> std::sync::Arc<Mesh> {
    let n = kept.positions.len();
    let mut used = vec![false; n];
    let mut valid = true;
    for &i in kept.triangles.iter().flatten() {
        match used.get_mut(i as usize) {
            Some(u) => *u = true,
            None => valid = false,
        }
    }
    if valid && used.iter().all(|u| *u) {
        return kept.clone();
    }
    let mut at = vec![u32::MAX; n];
    let mut positions = Vec::new();
    for ((p, u), a) in kept.positions.iter().zip(&used).zip(&mut at) {
        if *u {
            *a = u32::try_from(positions.len()).unwrap_or(u32::MAX);
            positions.push(*p);
        }
    }
    let corner = |i: u32| at.get(i as usize).copied().filter(|a| *a != u32::MAX);
    let triangles: Vec<[u32; 3]> = kept.triangles.iter().filter_map(|t| Some([corner(t[0])?, corner(t[1])?, corner(t[2])?])).collect();
    std::sync::Arc::new(Mesh {
        tri_face: vec![0; triangles.len()],
        positions,
        triangles,
        edges: kept.edges.clone(),
        display_only_edges: kept.display_only_edges,
        ..Mesh::default()
    })
}

/// The kept mesh `kept` with its corners split per triangle, each lit with its normal in
/// `normals` (turned to the triangle's side; the triangle's own where one has no direction), and
/// its outlines: how a mesh with authored shading normals is shown.
fn with_corner_normals(kept: &Mesh, normals: &[[Vec3; 3]]) -> Mesh {
    let mut out = Mesh { edges: kept.edges.clone(), display_only_edges: kept.display_only_edges, ..Mesh::default() };
    out.positions.reserve(kept.triangles.len() * 3);
    out.normals.reserve(kept.triangles.len() * 3);
    for (index, t) in kept.triangles.iter().enumerate() {
        let Some([a, b, c]) = kept.tri(t) else { continue };
        let n = solidcraft_geom::flat_normal(a, b, c);
        let base = u32::try_from(out.positions.len()).unwrap_or(u32::MAX);
        out.positions.extend([a, b, c]);
        out.normals.extend(normals.get(index).copied().unwrap_or([n; 3]).map(|v| {
            let v = v.normalized().unwrap_or(n);
            match v.dot(n).partial_cmp(&0.0) {
                Some(std::cmp::Ordering::Greater) => v,
                Some(std::cmp::Ordering::Less) => -v,
                _ => n,
            }
        }));
        out.triangles.push([base, base.saturating_add(1), base.saturating_add(2)]);
        out.tri_face.push(0);
    }
    out
}

/// Where the ray from `o` along unit `d` first meets the mesh body `body`'s kept mesh `mesh` (its
/// triangles are its exact shape): the distance along the ray and the hit triangle's own unit
/// normal. A closed mesh is wound outward, so its normal is the outward one, also where a ray
/// from inside leaves it; an open mesh has no outside, so its normal is turned against the ray.
/// `None` where it meets nothing. The triangles are searched through an index the first ray
/// builds and the body keeps ([`solidcraft_geom::RayIndex`]), shared by its clones.
pub(crate) fn mesh_ray(body: &Body, mesh: &std::sync::Arc<Mesh>, o: Vec3, d: Vec3) -> Option<(f64, Vec3)> {
    let rays = body.ray_kept.mesh.get_or_init(|| solidcraft_geom::RayIndex::new(mesh.clone()));
    let (t, ti) = rays.raycast(o, d)?;
    let [a, b, c] = mesh.tri(mesh.triangles.get(ti)?)?;
    let n = (b - a).cross(c - a).normalized()?;
    Some((t, if !body.mesh_closed && n.dot(d) > 0.0 { n * -1.0 } else { n }))
}

impl Body {
    /// Build from the packed coordinates and corner normals stored in a design.
    pub fn from_packed_mesh(positions: &[[f64; 3]], triangles: &[[u32; 3]], normals: &[[f64; 9]]) -> Result<Self> {
        // The fork's builder (threaded weld, no copy of the points) under upstream's entry point.
        let normals: Vec<[Vec3; 3]> =
            normals.iter().map(|&[ax, ay, az, bx, by, bz, cx, cy, cz]| [[ax, ay, az], [bx, by, bz], [cx, cy, cz]].map(Vec3::from)).collect();
        body_from(|i| positions.get(i).copied().map_or(Vec3::ZERO, Vec3::from), positions.len(), triangles, &normals)
    }

    /// A design's packed mesh with its fan diagonals (two vertex indices each), built as
    /// [`Body::from_packed_mesh`], the diagonals following their vertices through the weld
    /// ([`Body::fan_diagonals`]).
    pub fn from_packed_mesh_with_fan_diagonals(
        positions: &[[f64; 3]],
        triangles: &[[u32; 3]],
        normals: &[[f64; 9]],
        fan_diagonals: &[u32],
    ) -> Result<Self> {
        let normals: Vec<[Vec3; 3]> =
            normals.iter().map(|&[ax, ay, az, bx, by, bz, cx, cy, cz]| [[ax, ay, az], [bx, by, bz], [cx, cy, cz]].map(Vec3::from)).collect();
        body_with_fan_diagonals(
            |i| positions.get(i).copied().map_or(Vec3::ZERO, Vec3::from),
            positions.len(),
            triangles,
            &normals,
            fan_diagonals.as_chunks::<2>().0,
        )
    }

    /// Make a flat imported body and the same source with shared vertex indices. The source
    /// retains its facet order and winding, so it can be rebuilt or shaded the usual way.
    pub fn from_packed_flat_mesh_indexed(positions: std::sync::Arc<[f64]>, triangles: std::sync::Arc<[u32]>) -> Result<(Self, Vec<f64>, Vec<u32>)> {
        // Upstream's entry point on the fork's builder: the threaded weld first (the indexed
        // source keeps the file's facet order and winding), then the body from the welded points,
        // whose second weld finds nothing to merge.
        let corners = positions.as_chunks::<3>().0;
        let (points, facets) = weld(|i| corners.get(i).copied().map_or(Vec3::ZERO, Vec3::from), corners.len(), triangles.as_chunks::<3>().0)?;
        drop(positions);
        drop(triangles);
        let body = body_from(|i| points.get(i).copied().unwrap_or(Vec3::ZERO), points.len(), &facets, &[])?;
        Ok((body, points.iter().flat_map(|p| [p.x, p.y, p.z]).collect(), facets.iter().flatten().copied().collect()))
    }

    /// Shared-vertex triangles of a mesh body.
    pub fn triangle_mesh(&self) -> Option<(&[Vec3], &[[u32; 3]])> {
        self.mesh.as_ref().map(|m| (m.positions.as_slice(), m.triangles.as_slice()))
    }

    /// The mesh a mesh body keeps, shared, not copied: [`Body::triangle_mesh`]'s points and
    /// triangles, for what holds on to them (a scan tool's prebuilt structures).
    pub fn kept_mesh(&self) -> Option<std::sync::Arc<Mesh>> {
        self.mesh.clone()
    }
    /// Shading metadata independent of the mesh body's certified geometric triangles: a normal
    /// for each corner of each of [`Body::triangle_mesh`]'s triangles, or none (lit flat).
    pub fn triangle_corner_normals(&self) -> Option<&[[Vec3; 3]]> {
        self.mesh.as_ref().map(|_| self.mesh_normals.as_deref().map(Vec::as_slice).unwrap_or_default())
    }
    /// The reader's fan diagonals (vertex index pairs) of a mesh body, empty when its source
    /// had no polygons whose fan split added sides inside a face.
    pub fn fan_diagonals(&self) -> Option<&[[u32; 2]]> {
        self.mesh.as_ref().map(|_| self.mesh_fan_diagonals.as_deref().map(Vec::as_slice).unwrap_or_default())
    }
    /// Does a mesh body enclose a volume (every side shared by two triangles, running opposite
    /// ways)? Told when the body was made.
    pub fn is_closed_mesh(&self) -> bool {
        self.mesh_closed
    }

    /// A mesh body's triangles as the viewport draws and picks them: the mesh the body keeps
    /// ([`TriMesh::into_kept`]), shared, not copied. A vertex no triangle uses (one only a
    /// dropped degenerate triangle had) stays in the body, so its vertices match the file's;
    /// when there is one, the mesh shown is a copy without it, so its box is its triangles'.
    /// A mesh with corner normals ([`Body::triangle_corner_normals`]) is shown with its corners
    /// split, each lit with its own normal, so authored seams stay independent.
    pub fn display_mesh(&self) -> Option<std::sync::Arc<Mesh>> {
        let kept = self.mesh.as_ref()?;
        Some(match self.mesh_normals.as_deref() {
            Some(normals) if !normals.is_empty() => std::sync::Arc::new(with_corner_normals(kept, normals)),
            _ => shown(kept),
        })
    }

    /// A mesh body moved by a column-major affine matrix (reflections keep outward winding).
    pub(crate) fn mesh_transformed(&self, m: &[[f64; 4]; 4]) -> Option<Body> {
        let tm = self.mesh.as_ref()?;
        let corner_normals = self.mesh_normals.as_deref().map(Vec::as_slice).unwrap_or_default();
        let f = |p: Vec3| {
            Vec3::new(
                m[0][0] * p.x + m[1][0] * p.y + m[2][0] * p.z + m[3][0],
                m[0][1] * p.x + m[1][1] * p.y + m[2][1] * p.z + m[3][1],
                m[0][2] * p.x + m[1][2] * p.y + m[2][2] * p.z + m[3][2],
            )
        };
        let det = m[0][0] * (m[1][1] * m[2][2] - m[2][1] * m[1][2]) - m[1][0] * (m[0][1] * m[2][2] - m[2][1] * m[0][2])
            + m[2][0] * (m[0][1] * m[1][2] - m[1][1] * m[0][2]);
        // Cofactors have the inverse-transpose direction after the determinant's
        // sign is removed. Avoid division by a tiny/zero determinant; display
        // conversion normalizes and falls back to geometry for a collapsed vector.
        let a = Vec3::new(m[0][0], m[0][1], m[0][2]);
        let b = Vec3::new(m[1][0], m[1][1], m[1][2]);
        let c = Vec3::new(m[2][0], m[2][1], m[2][2]);
        let normal = |n: Vec3| {
            let n = (b.cross(c) * n.x + c.cross(a) * n.y + a.cross(b) * n.z) * if det < 0.0 { -1.0 } else { 1.0 };
            let scale = n.x.abs().max(n.y.abs()).max(n.z.abs());
            // Normal directions are independent of the scale's magnitude. Rescale
            // before normalization so a small valid mesh keeps its authored normals.
            if scale > 0.0 && scale.is_finite() { (n / scale).normalized().unwrap_or(n) } else { n }
        };
        let mut out = TriMesh {
            positions: tm.positions.iter().map(|p| f(*p)).collect(),
            triangles: tm.triangles.clone(),
            corner_normals: corner_normals.iter().map(|n| n.map(normal)).collect(),
        };
        if det < 0.0 {
            for (i, t) in out.triangles.iter_mut().enumerate() {
                t.swap(1, 2);
                if let Some(n) = out.corner_normals.get_mut(i) {
                    n.swap(1, 2);
                }
            }
        }
        // It moves the vertices alone (a mirror turns every triangle), so it stays closed or open.
        let mut placed = Body::of_mesh(out, self.mesh_closed);
        // A move keeps each vertex where it was in the list, so the diagonals still name theirs.
        placed.mesh_fan_diagonals = self.mesh_fan_diagonals.clone();
        placed.color = self.color;
        placed.paint = self.paint.clone();
        placed.splits = self.splits.clone();
        placed.regularization_protected = self.regularization_protected;
        Some(placed)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// The walk [`unify_winding`] replaced (a map from each side to its triangles), kept to check
    /// that the sorted sides turn the same triangles.
    fn unify_winding_by_map(m: &mut TriMesh) {
        let mut sides: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for (i, t) in m.triangles.iter().enumerate() {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                sides.entry((a.min(b), a.max(b))).or_default().push(i);
            }
        }
        let runs = |t: &[u32; 3], a: u32, b: u32| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])].contains(&(a, b));
        let mut done = vec![false; m.triangles.len()];
        for start in 0..m.triangles.len() {
            if done[start] {
                continue;
            }
            done[start] = true;
            let mut stack = vec![start];
            while let Some(i) = stack.pop() {
                let t = m.triangles[i];
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    let list = &sides[&(a.min(b), a.max(b))];
                    if list.len() != 2 {
                        continue;
                    }
                    for &j in list {
                        if j == i || done[j] {
                            continue;
                        }
                        done[j] = true;
                        if runs(&m.triangles[j], a, b) {
                            m.triangles[j].swap(1, 2);
                        }
                        stack.push(j);
                    }
                }
            }
        }
    }

    /// The weld [`weld`] replaced (one table, every point in turn), kept to check that the
    /// shared-out one keeps the same points and gives the same corners.
    fn weld_in_one_table(positions: &[Vec3], triangles: &[[u32; 3]]) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut map: HashMap<[u64; 3], u32> = HashMap::new();
        let (mut remap, mut kept) = (Vec::new(), Vec::new());
        for p in positions {
            let next = kept.len() as u32;
            let i = *map.entry(bits(*p)).or_insert_with(|| {
                kept.push(*p);
                next
            });
            remap.push(i);
        }
        (kept, triangles.iter().map(|t| t.map(|i| remap[i as usize])).collect())
    }

    /// Points with many copies (-0 and 0 among them), and none: the shared-out weld keeps the
    /// first copy of each in order and gives each triangle the corners one table gives it.
    #[test]
    fn the_weld_shared_among_threads_is_the_weld_in_one_table() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let distinct: Vec<Vec3> =
            (0..5000).map(|i| Vec3::new(f64::from(i % 17) - 8.0, f64::from(i / 17 % 13) * 0.5, f64::from(i / 221) * -0.25)).collect();
        let mut positions: Vec<Vec3> = (0..60_000).map(|_| distinct[next(5000) as usize]).collect();
        positions.extend([Vec3::new(0.0, 0.0, 0.0), Vec3::new(-0.0, 0.0, -0.0)]);
        let triangles: Vec<[u32; 3]> = (0..40_000).map(|_| [0, 0, 0].map(|_| next(positions.len() as u64) as u32)).collect();
        let shared = weld(|i| positions[i], positions.len(), &triangles).unwrap();
        assert_eq!(shared, weld_in_one_table(&positions, &triangles));
        assert!(shared.0.len() <= 5001);
        // Welded already: kept as they are.
        let (kept, corners) = (shared.0.clone(), shared.1.clone());
        assert_eq!(weld(|i| kept[i], kept.len(), &corners).unwrap(), (kept.clone(), corners.clone()));
        assert!(weld(|i| kept[i], kept.len(), &[[0, 1, kept.len() as u32]]).is_err(), "a corner past the points");
    }

    /// A band of `n` squares round and `rows` along, two triangles each; closed round into a tube,
    /// or with a half twist into a Möbius strip. Triangles picked by `flip` are turned over.
    fn band(n: u32, rows: u32, twist: bool, flip: impl Fn(usize) -> bool) -> TriMesh {
        let positions = (0..=rows).flat_map(|j| (0..n).map(move |i| Vec3::new(f64::from(i), f64::from(j), f64::from(i * j % 7)))).collect();
        let at = |i: u32, j: u32| if i == n { if twist { (rows - j) * n } else { j * n } } else { j * n + i };
        let mut triangles: Vec<[u32; 3]> = (0..rows)
            .flat_map(|j| (0..n).flat_map(move |i| [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]]))
            .collect();
        for (k, t) in triangles.iter_mut().enumerate() {
            if flip(k) {
                t.swap(1, 2);
            }
        }
        TriMesh { positions, triangles, corner_normals: Vec::new() }
    }

    fn mesh_source(m: &TriMesh) -> Vec<[u32; 3]> {
        m.triangles.clone()
    }

    #[test]
    fn sorted_sides_turn_the_triangles_the_map_did() {
        let stray = |k: usize| k % 7 == 3 || k.is_multiple_of(11);
        let mut fin = band(12, 6, false, stray);
        // A fin on one side: shared by three triangles, it is left alone.
        let extra = u32::try_from(fin.positions.len()).unwrap();
        fin.positions.push(Vec3::new(0.5, 0.5, 9.0));
        let [a, b, _] = fin.triangles[0];
        fin.triangles.push([a, b, extra]);
        for mesh in [band(12, 6, false, stray), band(9, 4, true, stray), band(9, 5, true, |_| false), fin] {
            let (mut sorted, mut mapped) = (mesh.clone(), mesh);
            let source = mesh_source(&sorted);
            unify_winding(&mut sorted);
            unify_winding_by_map(&mut mapped);
            // The map's walk keeps each piece's first triangle; the sorted one then keeps the
            // winding most of the file's triangles on the piece have (upstream v0.58.0). So each
            // triangle is the map's or that turned over, the map's walk finds nothing left to
            // turn in the sorted mesh, and at least half keep the file's winding.
            for (a, b) in sorted.triangles.iter().zip(&mapped.triangles) {
                assert!(a == b || *a == [b[0], b[2], b[1]], "{a:?} {b:?}");
            }
            let mut again = sorted.clone();
            unify_winding_by_map(&mut again);
            assert_eq!(again.triangles, sorted.triangles);
            let kept = sorted.triangles.iter().zip(&source).filter(|(a, b)| a == b).count();
            assert!(2 * kept + 4 >= source.len(), "{kept} of {} keep the file's winding", source.len());
        }
        // A tube is open at its ends, however it is wound; its sides are counted once each: 12
        // round each of its 7 rings, and 12 along and 12 across each of its 6 rows.
        let mut tube = band(12, 6, false, stray);
        unify_winding(&mut tube);
        assert!(!is_closed(&tube.triangles));
        assert_eq!(edge_count(&tube.triangles), 12 * 7 + 2 * 12 * 6);
    }

    /// A ball of `rings` by `around` squares, its poles each one vertex, wound outward.
    fn ball(rings: u32, around: u32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut positions = vec![Vec3::Z * 10.0];
        for j in 1..rings {
            let down = f64::from(j) * std::f64::consts::PI / f64::from(rings);
            positions.extend((0..around).map(|i| {
                let a = f64::from(i) * std::f64::consts::TAU / f64::from(around);
                Vec3::new(down.det_sin() * a.det_cos(), down.det_sin() * a.det_sin(), down.det_cos()) * 10.0
            }));
        }
        let last = positions.len() as u32;
        positions.push(Vec3::Z * -10.0);
        let at = |j: u32, i: u32| 1 + (j - 1) * around + i % around;
        let mut triangles: Vec<[u32; 3]> = (0..around).map(|i| [0, at(1, i), at(1, i + 1)]).collect();
        for (j, i) in (1..rings - 1).flat_map(|j| (0..around).map(move |i| (j, i))) {
            triangles.extend([[at(j, i), at(j + 1, i), at(j + 1, i + 1)], [at(j, i), at(j + 1, i + 1), at(j, i + 1)]]);
        }
        triangles.extend((0..around).map(|i| [last, at(rings - 1, i + 1), at(rings - 1, i)]));
        (positions, triangles)
    }

    /// Whether a mesh body is closed, told once as it is made, is what its triangles say counted
    /// afresh: open, closed, wound inward or every which way, a side shared by three, a surface
    /// with one side, two pieces; and each of them reduced, moved, turned, scaled and mirrored.
    #[test]
    fn a_mesh_body_is_told_closed_exactly_when_its_triangles_are() {
        let stray = |k: usize| k % 7 == 3 || k.is_multiple_of(11);
        let parts = |m: TriMesh| (m.positions, m.triangles);
        let whole = ball(12, 24);
        let turned = |pick: &dyn Fn(usize) -> bool| {
            let (p, mut t) = whole.clone();
            t.iter_mut().enumerate().filter(|(k, _)| pick(*k)).for_each(|(_, t)| t.swap(1, 2));
            (p, t)
        };
        let mut holed = whole.clone();
        holed.1.remove(100);
        // A fin on one side of the ball, which three triangles then share.
        let mut finned = whole.clone();
        finned.0.push(Vec3::new(20.0, 20.0, 20.0));
        let [a, b, _] = finned.1[50];
        finned.1.push([a, b, finned.0.len() as u32 - 1]);
        let mut twice = whole.clone();
        twice.1.push(twice.1[7]);
        // Two balls, one inside the other and wound the other way; and the ball with an open sheet.
        let beside = |(p, t): &(Vec<Vec3>, Vec<[u32; 3]>), f: &dyn Fn(Vec3) -> Vec3, flip: bool| {
            let (mut positions, mut triangles) = whole.clone();
            let base = positions.len() as u32;
            positions.extend(p.iter().map(|&p| f(p)));
            triangles.extend(t.iter().map(|&[a, b, c]| if flip { [a, c, b] } else { [a, b, c] }.map(|i| i + base)));
            (positions, triangles)
        };
        let hollow = beside(&whole, &|p| p * 0.5, true);
        let with_sheet = beside(&grid(4, |_, _| 30.0), &|p| p, false);
        // Six-vertex projective plane: each side in two triangles, and no winding that closes it.
        let one_sided = (
            vec![Vec3::X, Vec3::Y, Vec3::Z, -Vec3::X, -Vec3::Y, -Vec3::Z],
            vec![[0, 1, 2], [0, 1, 3], [0, 2, 4], [0, 3, 5], [0, 4, 5], [1, 2, 5], [1, 3, 4], [1, 4, 5], [2, 3, 4], [2, 3, 5]],
        );
        let cases = [
            ("a ball", whole.clone(), true),
            ("a ball wound inward", turned(&|_| true), true),
            ("a ball wound every which way", turned(&stray), true),
            ("a hollow ball", hollow, true),
            ("a ball with a hole", holed, false),
            ("a ball with a fin", finned, false),
            ("a ball with a triangle twice", twice, false),
            ("a ball and a sheet", with_sheet, false),
            ("a sheet", grid(9, |i, j| f64::from(i * j % 5)), false),
            ("a tube", parts(band(12, 6, false, stray)), false),
            ("a Moebius strip", parts(band(9, 5, true, stray)), false),
            ("a projective plane", one_sided, false),
        ];
        let check = |body: &Body, what: &str| {
            let (_, triangles) = body.triangle_mesh().unwrap();
            assert_eq!(body.is_closed_mesh(), is_closed(triangles), "{what}");
            body.is_closed_mesh()
        };
        let mut reduced_closed = 0;
        for (what, (positions, triangles), closed) in cases {
            let body = mesh_body(&positions, &triangles).unwrap();
            assert_eq!(check(&body, what), closed, "{what}");
            let mut made = vec![(format!("{what}, as made"), body.clone())];
            for target in [triangles.len() * 3 / 4, triangles.len() / 3] {
                if let Ok((reduced, count)) = reduce_mesh(&body, target) {
                    reduced_closed += usize::from(check(&reduced, &format!("{what}, reduced to {count}")));
                    made.push((format!("{what}, reduced to {count}"), reduced));
                }
            }
            for (what, body) in made {
                let moved = crate::transform(&body, Vec3::new(5.0, -3.0, 2.0), Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0), 0.7).unwrap();
                let matrix = |x: f64, s: f64| [[x * s, 0.0, 0.0, 1.0], [0.0, s, 0.0, 0.0], [0.0, 0.0, s, 0.0], [0.0, 0.0, 0.0, 1.0]];
                let mirrored = crate::transform_matrix(&body, matrix(-1.0, 1.0)).unwrap();
                let scaled = crate::transform_matrix(&body, matrix(1.0, 2.5)).unwrap();
                let back = crate::transform_matrix(&mirrored, matrix(-1.0, 1.0)).unwrap();
                for (how, placed) in [("moved", moved), ("mirrored", mirrored), ("scaled", scaled), ("mirrored twice", back)] {
                    assert_eq!(check(&placed, &format!("{what}, {how}")), body.is_closed_mesh(), "{what}, {how}");
                }
            }
        }
        assert!(reduced_closed >= 4, "{reduced_closed} reduced meshes stayed closed");
        // A solid is no mesh body.
        assert!(!crate::box_solid(Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0)).unwrap().is_closed_mesh());
    }

    /// A mesh body's rays, through the index its first ray builds, answer what trying every one of
    /// its triangles does, by each way to ask: the hit and its normal (outward on a closed mesh,
    /// against the ray on an open one), the meeting alone, and a line's nearest meeting. The index
    /// is built once, shared by the body's clones, and a moved body has its own.
    #[test]
    fn rays_at_a_mesh_body_answer_as_trying_every_triangle_does() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = |by: f64| {
            let mut next = || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                ((seed >> 11) as f64 / (1u64 << 52) as f64 - 1.0) * by
            };
            Vec3::new(next(), next(), next())
        };
        let (points, triangles) = ball(20, 40);
        let closed = mesh_body(&points, &triangles).unwrap();
        let open = mesh_body(&points, &triangles[..triangles.len() * 2 / 3]).unwrap();
        assert!(closed.is_closed_mesh() && !open.is_closed_mesh());
        let placed = crate::transform(&open, Vec3::new(100.0, 50.0, -20.0), Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0), 0.7).unwrap();
        for (body, centre) in [(&closed, Vec3::ZERO), (&open, Vec3::ZERO), (&placed, Vec3::new(100.0, 50.0, -20.0))] {
            let mesh = body.kept_mesh().unwrap();
            let closed = body.is_closed_mesh();
            // What `mesh_ray` was before the index: every triangle tried, and the normal turned.
            let scan = |o: Vec3, d: Vec3| {
                let (t, i) = mesh.raycast(o, d)?;
                let [a, b, c] = mesh.tri(&mesh.triangles[i])?;
                let n = (b - a).cross(c - a).normalized()?;
                Some((t, if !closed && n.dot(d) > 0.0 { n * -1.0 } else { n }))
            };
            assert!(body.ray_kept.mesh.get().is_none(), "no ray yet, no index");
            let twin = body.clone();
            let mut met = 0;
            for k in 0..600 {
                // From outside and from inside, at random and through vertices.
                let o = centre + random(if k % 3 == 0 { 4.0 } else { 25.0 });
                let to = if k % 2 == 0 { mesh.positions[k * 7 % mesh.positions.len()] } else { centre + random(9.0) };
                let d = to - o;
                let Some(fired) = d.normalized() else { continue };
                let want = scan(o, fired);
                let hit = body.fire_ray(o, d).unwrap();
                assert_eq!(hit.as_ref().map(|h| (h.depth, h.normal)), want, "{o:?} along {d:?}");
                let unit = solidcore_ops::unit_direction([d.x, d.y, d.z]).map(Vec3::from).unwrap();
                assert_eq!(twin.ray_meeting(o, d).unwrap().map(|(_, t)| t), scan(o, unit).map(|(t, _)| t), "{o:?} along {d:?}");
                let (ahead, behind) = (scan(o, unit).map(|(t, _)| t), scan(o, unit * -1.0).map(|(t, _)| t));
                let line = solidcore_ops::nearer_line_meeting(ahead, behind)
                    .and_then(|t| solidcore_ops::point_along_line([o.x, o.y, o.z], [unit.x, unit.y, unit.z], t));
                assert_eq!(body.face_line_hit(0, o, d).unwrap(), line.map(Vec3::from), "{o:?} along {d:?}");
                met += usize::from(want.is_some());
            }
            assert!(met > 250, "{met}");
            let kept = body.ray_kept.mesh.get().unwrap();
            assert!(std::ptr::eq(kept, twin.ray_kept.mesh.get().unwrap()), "one index for the body and its clone");
            let moved = crate::transform(body, Vec3::X, Vec3::ZERO, Vec3::Z, 0.0).unwrap();
            assert!(moved.ray_kept.mesh.get().is_none() && body.ray_kept.mesh.get().is_some_and(|now| std::ptr::eq(now, kept)));
        }
    }

    /// `check_mesh` refuses what building the body refuses, with the same words, without
    /// building it; positions held flat, or welded first, make the same body.
    #[test]
    fn a_mesh_is_checked_as_it_is_built_and_built_the_same_from_any_form() {
        let square = [Vec3::ZERO, Vec3::X, Vec3::new(1.0, 1.0, 0.0), Vec3::Y];
        let twin = [Vec3::ZERO, Vec3::new(-0.0, 0.0, 0.0), Vec3::X];
        let cases: [(&[Vec3], &[[u32; 3]]); 6] = [
            (&square, &[[0, 1, 2], [0, 2, 3]]),
            (&square, &[[0, 1, 9]]),
            (&[Vec3::new(f64::NAN, 0.0, 0.0), Vec3::X, Vec3::Y], &[[0, 1, 2]]),
            (&[Vec3::new(2e9, 0.0, 0.0), Vec3::X, Vec3::Y], &[[0, 1, 2]]),
            (&square, &[[0, 0, 1]]),
            // -0 and 0 are one vertex: the triangle has two corners alike.
            (&twin, &[[0, 1, 2]]),
        ];
        for (positions, triangles) in cases {
            let built = mesh_body(positions, triangles).map(|_| ()).map_err(|e| e.to_string());
            let checked = check_mesh(positions, triangles).map_err(|e| e.to_string());
            assert_eq!(checked, built, "{positions:?} {triangles:?}");
        }
        // Every triangle with its own corners, as an STL gives them.
        let corners: Vec<Vec3> = [[0, 1, 2], [0, 2, 3]].iter().flat_map(|t: &[usize; 3]| t.map(|i| square[i])).collect();
        let separate = [[0, 1, 2], [3, 4, 5]];
        let (welded, triangles) = weld_exact(&corners, &separate).unwrap();
        assert_eq!((welded.len(), triangles.as_slice()), (4, [[0, 1, 2], [0, 2, 3]].as_slice()));
        let flat: Vec<f64> = corners.iter().flat_map(|p| [p.x, p.y, p.z]).collect();
        let body = |b: Body| b.triangle_mesh().map(|(p, t)| (p.to_vec(), t.to_vec()));
        let want = body(mesh_body(&corners, &separate).unwrap());
        assert_eq!(body(mesh_body(&welded, &triangles).unwrap()), want);
        assert_eq!(body(mesh_body_flat(&flat, &separate, &[]).unwrap()), want);
        assert!(mesh_body_flat(&flat[1..], &separate, &[]).is_err(), "not whole points");
    }

    #[test]
    fn mesh_outlines_keep_boundaries_and_creases_without_smooth_facet_lines() {
        // Flat (0 degrees), the sides from Y through the origin to -Y run straight on: one line.
        for (degrees, expected) in [(0.0f64, 3), (15.0, 4), (30.0, 5), (45.0, 5), (90.0, 5)] {
            let angle = degrees.to_radians();
            let p = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::new(0., -angle.det_cos(), angle.det_sin())];
            let triangles = [[0, 1, 2], [1, 0, 3]];
            let edges = outlines(&p, &triangles);
            assert_eq!(edges.len(), expected, "hinge angle {degrees}");
            assert_eq!(edges.iter().any(|e| e == &[Vec3::ZERO, Vec3::X]), degrees >= 30.);
            assert_eq!(edges, outlines(&p, &triangles), "deterministic order");
        }
        // A third triangle makes the common side non-manifold: keep it once, even if coplanar.
        let p = [Vec3::ZERO, Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Y * 2.];
        let edges = outlines(&p, &[[0, 1, 2], [1, 0, 3], [0, 1, 4]]);
        assert_eq!(edges.len(), 7);
        assert_eq!(edges.iter().filter(|e| **e == [Vec3::ZERO, Vec3::X]).count(), 1);
        // The rings of an open faceted cylinder stay visible, but its smooth wall has no
        // diagonals or longitudinal facet lines.
        let n = 36u32;
        let mut p = Vec::new();
        for z in [0., 10.] {
            p.extend((0..n).map(|i| {
                let a = f64::from(i) * std::f64::consts::TAU / f64::from(n);
                Vec3::new(a.det_cos(), a.det_sin(), z)
            }));
        }
        let triangles: Vec<_> = (0..n)
            .flat_map(|i| {
                let j = (i + 1) % n;
                [[i, j, j + n], [i, j + n, i + n]]
            })
            .collect();
        let edges = outlines(&p, &triangles);
        assert_eq!(edges.len(), 2 * n as usize);
        assert!(edges.iter().all(|e| e[0].z == e[1].z));
        // A straight edge in pieces (a node at its middle, where the facets of the face meet)
        // is one outline; its corners stay corners.
        let p = [Vec3::ZERO, Vec3::X * 2., Vec3::new(2., 1., 0.), Vec3::Y, Vec3::X];
        let edges = outlines(&p, &[[0, 4, 3], [4, 1, 2], [4, 2, 3]]);
        assert_eq!(edges.len(), 4, "{edges:?}");
        assert!(edges.iter().any(|e| e == &[Vec3::ZERO, Vec3::X, Vec3::X * 2.] || e == &[Vec3::X * 2., Vec3::X, Vec3::ZERO]), "{edges:?}");
        // Bad indices and zero-area facets do not invent outlines or panic.
        assert!(outlines(&[Vec3::ZERO, Vec3::X, Vec3::X * 2.], &[[0, 1, 99], [0, 1, 2]]).is_empty());
    }

    /// Outlines worked out in pieces are those worked out at once, whatever the pieces: a folded
    /// sheet's creases and open edge, cut into pieces of a few sides.
    #[test]
    fn outlines_in_pieces_are_the_outlines_at_once() {
        let zigzag = |i: u32, j: u32| f64::from(if (i / 5).is_multiple_of(2) { i % 5 } else { 5 - i % 5 }) + f64::from(j % 3) * 0.01;
        let (p, t) = grid(40, zigzag);
        let whole = outlines_in(&p, &t, usize::MAX);
        assert!(whole.len() > 4, "{}", whole.len());
        for piece in [1, 2, 7, 64, 1000] {
            assert_eq!(outlines_in(&p, &t, piece), whole, "pieces of {piece}");
        }
    }

    /// A grid of `n` × `n` unit squares, its height at each node `z(i, j)`.
    fn grid(n: u32, z: impl Fn(u32, u32) -> f64) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let positions = (0..=n).flat_map(|j| (0..=n).map(move |i| (i, j))).map(|(i, j)| Vec3::new(f64::from(i), f64::from(j), z(i, j))).collect();
        let at = |i: u32, j: u32| j * (n + 1) + i;
        let triangles = (0..n)
            .flat_map(|j| (0..n).flat_map(move |i| [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]]))
            .collect();
        (positions, triangles)
    }

    /// A scan's noise, short creases scattered over it, draws no lines (a speckle that hides its
    /// shape): only its open boundary. A part's creases, folds that run right across it, all stay.
    #[test]
    fn a_scans_noise_creases_are_not_outlines() {
        let n = 40;
        // Heights within ±0.25 of a unit grid: 418 short creases, three in four ending loose.
        let bumpy = |i: u32, j: u32| 0.5 * (f64::from((i.wrapping_mul(73_856_093) ^ j.wrapping_mul(19_349_663)) % 1000) / 1000.0 - 0.5);
        let (p, t) = grid(n, bumpy);
        let edges = outlines(&p, &t);
        let border = |q: &Vec3| q.x == 0.0 || q.y == 0.0 || q.x == f64::from(n) || q.y == f64::from(n);
        assert!(
            !edges.is_empty() && edges.iter().flatten().all(border),
            "only the open boundary: {:?}",
            edges.iter().find(|e| !e.iter().all(border))
        );
        // Folded up and down every 8 squares: four folds right across, 160 crease sides.
        let zigzag = |i: u32, _: u32| f64::from(if (i / 8).is_multiple_of(2) { i % 8 } else { 8 - i % 8 });
        let (p, t) = grid(n, zigzag);
        let edges = outlines(&p, &t);
        for x in [8.0, 16.0, 24.0, 32.0] {
            let across =
                |e: &Vec<Vec3>| e.iter().all(|q| q.x == x) && e.first().zip(e.last()).is_some_and(|(a, b)| (a.y - b.y).abs() == f64::from(n));
            assert!(edges.iter().any(across), "the fold at x = {x}");
        }
    }

    /// A mesh body's display mesh keeps its triangles' shared corners and no normals, each
    /// triangle lit flat: a scan's mesh is not six times the size of its vertices. Given a
    /// corner of its own per triangle, it is the mesh it was when every corner was split, and
    /// a vertex only a dropped triangle had is not in it.
    #[test]
    fn a_mesh_bodys_display_mesh_shares_its_corners_and_lights_each_triangle_flat() {
        // A tetrahedron, as an STL gives it (every triangle its own corners), with a needle
        // triangle whose third corner no other triangle has.
        let v = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z, Vec3::new(5.0, 5.0, 5.0)];
        let faces = [[0usize, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2], [0, 0, 4]];
        let corners: Vec<Vec3> = faces.iter().flat_map(|t| t.map(|i| v[i])).collect();
        let separate: Vec<[u32; 3]> = (0..faces.len() as u32).map(|k| [3 * k, 3 * k + 1, 3 * k + 2]).collect();
        let body = mesh_body(&corners, &separate).unwrap();
        let mesh = body.mesh(&crate::MeshTolerance::chord(0.1)).unwrap();
        assert!(mesh.is_flat());
        assert_eq!((mesh.positions.len(), mesh.triangles.len(), mesh.tri_face.len()), (4, 4, 4), "the needle's far corner is gone");
        assert!(mesh.bounds().max.x <= 1.0);
        let (positions, triangles) = body.triangle_mesh().unwrap();
        let split = mesh.with_normals();
        assert_eq!((split.positions.len(), split.normals.len(), split.triangles.len()), (12, 12, 4));
        for (k, t) in triangles.iter().enumerate() {
            let [a, b, c] = t.map(|i| positions[i as usize]);
            let n = (b - a).cross(c - a).normalized().unwrap();
            assert_eq!(split.tri(&split.triangles[k]).unwrap(), [a, b, c]);
            assert_eq!(mesh.tri(&mesh.triangles[k]).unwrap(), [a, b, c]);
            assert_eq!(split.corner_normals(&split.triangles[k]).unwrap(), [n; 3]);
            assert_eq!(mesh.corner_normals(&mesh.triangles[k]).unwrap(), [n; 3]);
            assert!(n.dot((a + b + c) / 3.0 - Vec3::new(0.25, 0.25, 0.25)) > 0.0, "lit from outside");
        }
        assert!((mesh.measure().volume - 1.0 / 6.0).abs() < 1e-12);
        assert!(body.classify_point(Vec3::new(0.1, 0.1, 0.1)).is_ok_and(|c| c == crate::PointClass::Inside));
        // The body keeps the needle's far corner (its vertices are the file's, welded), so the
        // mesh shown is a copy without it, with the body's outlines: the tetrahedron's six sides.
        assert_eq!(positions.len(), 5);
        let shown = body.display_mesh().unwrap();
        assert_eq!((shown.positions.len(), shown.triangles.len(), shown.edges.len()), (4, 4, 6));
        assert!(shown.is_flat() && shown.display_only_edges && mesh.edges.is_empty());
        // Without one, what is shown is the very mesh the body keeps, not a copy.
        let tetra = mesh_body(&corners[..12], &separate[..4]).unwrap();
        let (a, b) = (tetra.display_mesh().unwrap(), tetra.display_mesh().unwrap());
        assert!(std::sync::Arc::ptr_eq(&a, &b) && std::ptr::eq(a.positions.as_ptr(), tetra.triangle_mesh().unwrap().0.as_ptr()));
        assert_eq!((a.positions.len(), a.edges.len()), (4, 6));
        assert_eq!(crate::measure(&tetra).unwrap().edges, 6);
    }
}

#[cfg(test)]
mod reduction_tests {
    use super::*;

    #[test]
    fn stopped_reduction_is_refused_and_scope_is_restored() {
        let points =
            [Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.0, 2.0, 0.0), Vec3::new(0.0, 2.0, 0.0), Vec3::new(1.0, 1.0, 0.0)];
        let body = mesh_body(&points, &[[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]]).unwrap();
        let stop = crate::Stop::new();
        stop.stop();
        let typed = stop.within(|| {
            let token = solidcraft_smlib::stop::token().unwrap();
            solidcore_ops::cancel::within(&token, || {
                solidcore_ops::reduce_mesh(
                    &[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0], [0.0, 2.0, 0.0], [1.0, 1.0, 0.0]],
                    &[0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4],
                    None,
                    2,
                )
            })
        });
        assert!(matches!(typed, Err(solidcore_ops::Error::Cancelled)));
        let error = stop.within(|| reduce_mesh(&body, 2)).unwrap_err();
        assert!(matches!(&error, KernelError::Failed(_)) && error.to_string().to_lowercase().contains("cancel"));
        assert!(reduce_mesh(&body, 2).is_ok_and(|(reduced, count)| count < 4 && !reduced.is_closed_mesh()));
    }

    #[test]
    fn duplicate_cleanup_repairs_mesh_closure_and_keeps_source_and_corner_attributes() {
        let points = [Vec3::new(0., 0., 0.), Vec3::new(2., 0., 0.), Vec3::new(0., 2., 0.), Vec3::new(0., 0., 2.)];
        let outward = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
        let per_vertex = [Vec3::new(0., 0., 1.), Vec3::new(1., 0., 1.), Vec3::new(0., 1., 1.), Vec3::new(1., 1., 1.)];
        for reverse in [false, true] {
            let mut facets = outward.to_vec();
            if reverse {
                for facet in &mut facets {
                    facet.swap(1, 2);
                }
            }
            facets.push(facets[0]);
            let normals: Vec<_> = facets.iter().map(|facet| facet.map(|i| per_vertex[i as usize])).collect();
            let source = mesh_body_with_normals(&points, &facets, &normals).unwrap();
            assert!(!source.is_closed_mesh(), "the repeated facet has three uses at its edges");
            let original_positions = source.triangle_mesh().unwrap().0.to_vec();
            let original_facets = source.triangle_mesh().unwrap().1.to_vec();
            let original_normals = source.triangle_corner_normals().unwrap().to_vec();
            let (reduced, count) = reduce_mesh(&source, 1).unwrap();
            assert_eq!(count, 4);
            assert!(reduced.is_closed_mesh());
            assert_eq!(reduced.triangle_mesh().unwrap().0, points);
            assert_eq!(reduced.triangle_mesh().unwrap().1, outward);
            let expected_normals = outward.map(|facet| facet.map(|i| per_vertex[i as usize]));
            assert_eq!(reduced.triangle_corner_normals().unwrap(), expected_normals);
            assert_eq!(source.triangle_mesh().unwrap().0, original_positions);
            assert_eq!(source.triangle_mesh().unwrap().1, original_facets);
            assert_eq!(source.triangle_corner_normals().unwrap(), original_normals);
            assert!(!source.is_closed_mesh());
        }
    }
}

#[cfg(test)]
mod point_inside_tests {
    use super::*;

    /// A mesh body's face is a facet of its display mesh: the point inside it is the centroid of
    /// its largest triangle, in the body's own frame, so a placed (moved) copy answers placed.
    #[test]
    fn a_mesh_facets_inside_point_is_its_largest_triangles_centroid_where_the_body_is_placed() {
        // One flat square facet fanned from (1, 2): the triangle (4,0) (4,4) (1,2) is the largest.
        let points =
            [Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0), Vec3::new(4.0, 4.0, 0.0), Vec3::new(0.0, 4.0, 0.0), Vec3::new(1.0, 2.0, 0.0)];
        let body = mesh_body(&points, &[[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]]).unwrap();
        let near = |p: Vec3, q: Vec3| (p - q).len() < 1e-12;
        let inside = body.point_inside_face(0).unwrap();
        assert!(near(inside, Vec3::new(3.0, 2.0, 0.0)), "{inside:?}");
        let shift = Vec3::new(10.0, 0.0, 5.0);
        let placed = crate::ops::transform(&body, shift, Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let moved = placed.point_inside_face(0).unwrap();
        assert!(near(moved, Vec3::new(13.0, 2.0, 5.0)), "the placed copy's point is placed: {moved:?}");
        assert!(body.point_inside_face(7).is_err(), "a facet with no triangle has no inside point");
    }
}

impl Body {
    /// An authored vertex on a mesh facet group, avoiding a rounded area centroid
    /// when choosing the group's attachment plane origin.
    pub fn mesh_facet_point(&self, face: usize, tol: f64) -> Result<Option<Vec3>> {
        if !self.is_mesh() {
            return Err(KernelError::Invalid("facet point requires a mesh body".into()));
        }
        let mesh = self.mesh(&crate::MeshTolerance::chord(tol))?;
        Ok(cad_geom::mesh_facet::point(&mesh, face))
    }

    /// Distance to a flat facet group of a mesh body, whose triangles are its model geometry.
    /// B-rep callers must use the exact face queries instead.
    pub fn mesh_facet_distance(&self, face: usize, at: Vec3, tol: f64) -> Result<f64> {
        if !self.is_mesh() {
            return Err(KernelError::Invalid("facet distance requires a mesh body".into()));
        }
        let mesh = self.mesh(&crate::MeshTolerance::chord(tol))?;
        Ok(cad_geom::mesh_facet::distance(&mesh, face, at))
    }
}
