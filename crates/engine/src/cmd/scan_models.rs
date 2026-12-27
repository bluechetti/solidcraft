//! Shared world-placed model-geometry assembly for scan deviation, verdict, unexplained-region
//! selection, step-fit judging, and Reconstruct the Rest.
//!
//! Partitions modeled bodies into closed solids (`!is_mesh() && !is_surface()`, which carry an
//! interior volume and therefore signed "extra" distance) and open surface bodies (fitted faces
//! and sheets, which contribute unsigned coverage only).

use std::sync::Arc;

use solidcraft_geom::Mesh;
use solidcraft_kernel::MeshedOff;

use crate::params::bad;
use crate::{Result, Session};

/// World-placed tessellation of one or more model bodies partitioned by topology kind.
pub(crate) struct ModeledMesh {
    /// Combined mesh of every model body (closed solids + open surfaces + optional CAD meshes).
    pub all: Arc<Mesh>,
    /// Combined mesh of closed solid bodies only (`None` when only open surfaces are present).
    pub solids: Option<Arc<Mesh>>,
    /// Combined mesh of open surface / fitted-face bodies only (`None` when only closed solids are present).
    pub fitted: Option<Arc<Mesh>>,
    /// Per-face tessellation sag across `all`, with offset face indices matching `all.tri_face`.
    pub meshed_off: Vec<MeshedOff>,
    /// Closed solid body names (in the order provided).
    pub solid_names: Vec<String>,
}

/// Tessellate `names` in world space at `chord`, partitioning closed solids from open surface
/// bodies. Rejects `scan` itself, missing bodies, and (when `allow_meshes` is false) mesh bodies.
pub(crate) fn build(s: &Session, scan: &str, names: &[String], chord: f64, allow_meshes: bool, cmd: &str) -> Result<ModeledMesh> {
    if names.is_empty() {
        return Err(bad(cmd, "name at least one model body"));
    }
    let world = s.world_state()?;
    let mut all = Mesh::default();
    let mut solids_mesh = Mesh::default();
    let mut fitted_mesh = Mesh::default();
    let mut meshed_off = Vec::new();
    let mut solid_names = Vec::new();
    let mut surface_count = 0usize;
    let mut face_offset = 0u32;
    let mut solid_face_offset = 0u32;
    let mut fitted_face_offset = 0u32;
    let mut single_solid: Option<Arc<Mesh>> = None;
    let mut single_fitted: Option<Arc<Mesh>> = None;

    for name in names {
        if name == scan {
            return Err(bad(cmd, "measure the scan against another body, not itself"));
        }
        let body = world.body(name).ok_or_else(|| bad(cmd, format!("there is no body `{name}`")))?;
        if !allow_meshes && body.body.is_mesh() {
            return Err(bad(
                cmd,
                format!("`{name}` is a mesh: give the solid or fitted face built from the scan (Reconstruct builds `{scan} Reconstructed`)"),
            ));
        }
        let (surface, sag) = super::deviation_mesh(body, chord, cmd)?;
        let next_offset = cad_geom::deviation::append_surface(&mut all, &surface, face_offset);
        meshed_off.extend(sag.into_iter().map(|mut face| {
            face.face = face.face.saturating_add(face_offset);
            face
        }));
        face_offset = next_offset;

        if body.is_surface() {
            surface_count += 1;
            if surface_count == 1 {
                single_fitted = Some(surface);
            } else {
                if let Some(first) = single_fitted.take() {
                    fitted_face_offset = cad_geom::deviation::append_surface(&mut fitted_mesh, &first, fitted_face_offset);
                }
                fitted_face_offset = cad_geom::deviation::append_surface(&mut fitted_mesh, &surface, fitted_face_offset);
            }
        } else {
            solid_names.push(name.clone());
            if solid_names.len() == 1 {
                single_solid = Some(surface);
            } else {
                if let Some(first) = single_solid.take() {
                    solid_face_offset = cad_geom::deviation::append_surface(&mut solids_mesh, &first, solid_face_offset);
                }
                solid_face_offset = cad_geom::deviation::append_surface(&mut solids_mesh, &surface, solid_face_offset);
            }
        }
    }

    let solids = match (solid_names.len(), single_solid) {
        (0, _) => None,
        (1, Some(one)) => Some(one),
        _ => Some(Arc::new(solids_mesh)),
    };
    let fitted = match (surface_count, single_fitted) {
        (0, _) => None,
        (1, Some(one)) => Some(one),
        _ => Some(Arc::new(fitted_mesh)),
    };
    let all = match (names.len(), &solids, &fitted) {
        (1, Some(one), None) => one.clone(),
        (1, None, Some(one)) => one.clone(),
        _ => Arc::new(all),
    };

    Ok(ModeledMesh { all, solids, fitted, meshed_off, solid_names })
}

/// Content fingerprint of an optional mesh for cache keying without copying vertex buffers.
pub(crate) fn fingerprint(mesh: Option<&Mesh>) -> Option<(usize, usize, u64)> {
    mesh.map(cad_geom::deviation::mesh_fingerprint)
}

/// Selected non-mesh B-Rep bodies (solids and fitted surface bodies) other than `scan`.
pub(crate) fn selected_brep_models(s: &Session, scan: &str) -> Vec<String> {
    let state = s.model.state();
    super::plan::selected_models(s, scan).into_iter().filter(|name| state.body(name).is_some_and(|b| !b.body.is_mesh())).collect()
}
