//! Cut Back from Scan: where the body Reconstruct built stands over a flat face of the scan (a slab the
//! scan does not have, a step in the part the body fills), the body is cut back to that face.
//! The piece of the scan selected (what `scan.select {unexplained}` selects of a piece that lies
//! inside the body) gives the face: the plane most of it lies on, as far over the scan as the
//! body stands over it ([`solidcraft_scan::cut_back`]). Its outline is sketched on the face and
//! cut away from the body as far as the body stands over it. One undo step.
//!
//! Reconstruct the Rest proposes it for a piece inside the body that reads as no prism, hole or
//! plug: one flat face has no walls to read a plug from, so the rounds built nothing there and a
//! body 2 mm taller than its scan kept the 2 mm (scan audit, rank 6).

use cad_geom::det::DetMath as _;
use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_kernel::PointClass;

use super::{at, built_name, reply, run};
use crate::params::{bad, str_};
use crate::schema::scan_reconstruct::ScanBuildResult;
use crate::{EngineError, Result, Session};

/// The cut's outline is grown this many tolerances past an edge of the face nothing rises from,
/// so that it leaves the body's own wall there with no sliver along it ...
const MARGIN_TOLERANCES: f64 = 3.0;
/// ... and at least this far, mm.
const LEAST_MARGIN: f64 = 0.3;
/// A face is cut back to when it is at least this many tolerances square ...
const LEAST_FACE_TOLERANCES: f64 = 10.0;
/// ... and at least this share of the scan's area: smaller, it is a patch of noise, not a face.
const LEAST_FACE_SHARE: f64 = 0.001;

pub(super) fn cut_back_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.cut_back_it";
    let scan = super::super::mesh_body_name(s, str_(p, "body").filter(|b| !b.trim().is_empty()), cmd)?;
    let solid = str_(p, "into").filter(|b| !b.trim().is_empty()).map_or_else(|| built_name(&scan), str::to_owned);
    let body = {
        let state = s.model.state();
        let found = state.body(&solid).ok_or_else(|| bad(cmd, format!("there is no `{solid}` to cut back: build the part first")))?;
        if found.body.is_mesh() {
            return Err(bad(cmd, format!("`{solid}` is a mesh: cut a solid body")));
        }
        if found.is_surface() {
            return Err(bad(cmd, format!("`{solid}` is a surface body: cut a solid body")));
        }
        found.body.clone()
    };
    let selection = super::super::select::selected(s).filter(|k| k.scan == scan && k.count > 0).ok_or_else(|| {
        bad(cmd, "select the piece of the scan to cut back to first: scan.select with `unexplained` selects a piece the body does not explain")
    })?;
    let tolerance = super::super::tolerance::of(s, &scan);
    let topology = super::super::select::topology(s, &scan, cmd)?;
    let piece: Vec<usize> = selection.selected.iter().enumerate().filter(|(_, on)| **on).map(|(t, _)| t).collect();
    let margin = (MARGIN_TOLERANCES * tolerance).max(LEAST_MARGIN);
    // Whether the body's material is at each point: the kernel's own classification, not a mesh.
    let over = |points: &[Vec3]| -> Vec<bool> {
        body.classify_points(points).map(|classes| classes.into_iter().map(|class| class == PointClass::Inside).collect()).unwrap_or_default()
    };
    let face = solidcraft_scan::cut_back::face(&topology, &piece, tolerance, margin, &over).map_err(|e| bad(cmd, e))?;
    let whole: f64 = (0..topology.triangle_count()).map(|t| topology.area(t)).sum();
    let least = (LEAST_FACE_TOLERANCES * tolerance).det_powi(2).max(LEAST_FACE_SHARE * whole);
    if face.area < least {
        return Err(bad(
            cmd,
            format!(
                "the flat face the body stands over is {:.1} mm², too small to cut back to (under {least:.1} mm²: a patch of noise, not a face)",
                face.area
            ),
        ));
    }
    // How far the body stands over the face: from places spread over it, out along the way it
    // faces a quarter of a tolerance at a time (the budget's probe: a tolerance at a time read a
    // slab 0.3 mm over at 0.2 mm as 0.2 and refused it), until the last of them has left the body.
    let step = solidcraft_scan::budget::Budget::new(tolerance).probe().max(1e-3);
    let reach = 0.25 * body.size();
    let (mut inside, mut stands, mut by) = (face.samples.clone(), 0.0, step);
    while by <= reach && !inside.is_empty() {
        let points: Vec<Vec3> = inside.iter().map(|q| *q + face.normal * by).collect();
        let classes = body.classify_points(&points).map_err(|e| EngineError::Other(e.to_string()))?;
        inside = inside.into_iter().zip(classes).filter(|(_, class)| *class != PointClass::Outside).map(|(q, _)| q).collect();
        if !inside.is_empty() {
            stands = by;
        }
        by += step;
    }
    if !inside.is_empty() {
        return Err(bad(
            cmd,
            format!(
                "the body stands over the face by more than a quarter of its size ({reach:.1} mm): that is not a slab to cut back, the face is inside the part"
            ),
        ));
    }
    if !(stands > tolerance) {
        return Err(bad(cmd, format!("the body stands over the face by no more than the tolerance ({tolerance} mm): nothing to cut back")));
    }
    let depth = stands + tolerance.max(step);
    let plane = &face.plane;
    let made = super::super::new_sketch(
        s,
        json!({"plane": {"origin": at(plane.origin), "x_dir": at(plane.x), "y_dir": at(plane.y)}, "name": "Cut Back Outline"}),
    )?;
    let sketch = made.get("sketch").and_then(Value::as_u64).ok_or_else(|| EngineError::Other("the sketch was not made".into()))?;
    let mut lines = 0;
    for ring in &face.rings {
        let points: Vec<[f64; 2]> = ring.iter().map(|q| [q.x, q.y]).collect();
        lines += points.len();
        if let Err(e) = run(s, "sketch.line", json!({"points": points, "closed": true})) {
            let _ = run(s, "sketch.cancel", json!({}));
            return Err(e);
        }
    }
    run(s, "sketch.finish", json!({}))?;
    // What lies between the outline and the rings inside it is cut; what a ring inside holds (a
    // boss standing on the face) is not: its profile is left out of the cut.
    let material = super::shapes::material_in_section(s, sketch, &face.rings, 0.0);
    if material.is_empty() {
        let _ = run(s, "timeline.delete", json!({"feature": sketch}));
        return Err(bad(cmd, "the face's outline makes no profile to cut"));
    }
    let cut = json!({"sketch": sketch, "distance": depth, "direction": "positive", "operation": "cut", "targets": [solid], "name": "Cut Back from Scan", "profiles": material});
    let feature = run(s, "solid.extrude", cut)
        .map_err(|e| super::super::refusal::refused(cmd, "the kernel could not cut the body back to the scan's face", &e.to_string()))?;
    let steps = if face.share < 0.95 {
        format!(" ({:.0} % of the piece selected is that face, the rest the steps that rise from it)", 100.0 * face.share)
    } else {
        String::new()
    };
    reply(ScanBuildResult {
        body: scan,
        sketch: Some(sketch),
        feature,
        solid,
        operation: "cut".into(),
        lines,
        arcs: 0,
        tangents: 0,
        depth: Some(depth),
        count: None,
        openings: None,
        skin: None,
        allowance: None,
        changed: None,
        note: Some(format!("cut back {depth:.2} mm to a flat face of the scan the body stood over, {:.0} mm² of it{steps}", face.area)),
        fit: None,
        wheel: None,
        fallbacks: Vec::new(),
        param_warnings: Vec::new(),
    })
}
