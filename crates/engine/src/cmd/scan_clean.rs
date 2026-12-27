//! Cleaning a scan: the tools that change the scan's own triangles (Remove Floating Pieces, Fill
//! Holes, Reduce, Repair, and Denoise and Remesh in `scan_mesh`). Each adds a Scan Clean step to
//! the timeline that keeps only the tool's settings (`solidcraft_doc::scan_clean`): the scan stays
//! in its Mesh Import as it came in and is made again, step by step, when the design is evaluated,
//! so a step can be edited, suppressed or deleted later.
//!
//! With `in_place` (the Scan preference "Clean scans in place", the way before) the cleaned scan
//! is written back into the Mesh Import instead, in one undo step and with no step in the
//! timeline. A scan a later feature has moved (a Move, Stand on Base) is then written back moved
//! the other way, so the later features still put it where it is; one a later feature has
//! reshaped is refused.

use std::sync::Arc;

use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_doc::FeatureKind;
use solidcraft_doc::scan_clean::{self, CleanStep, Refused, Report};
use solidcraft_scan::Scan;
use solidcraft_scan::holes::{self, Survey};
use solidcraft_scan::pieces::{self, Pieces};
use solidcraft_scan::place::Rigid;

use super::{length, mesh_name};
use crate::params::bad;
use crate::schema::scan::{
    ScanCleanUpResult, ScanCleanUpStep, ScanFloatingResult, ScanHolesResult, ScanMarkersResult, ScanReduceResult, ScanRemoveFillResult,
    ScanRepairResult,
};
use crate::{EngineError, Result, Session};

/// The default share of the largest piece below which a piece floats.
pub const FLOATING_SHARE: f64 = 0.02;

/// Where a scan is kept: its Mesh Import feature and which of its meshes it is.
fn source(s: &Session, body: &str) -> Option<(u64, usize)> {
    let state = s.model.state();
    let made_by = state.body(body)?.feature;
    let named = |f: &solidcraft_doc::Feature, k: usize, m: &solidcraft_doc::MeshData| {
        f.body_names.get(k).filter(|n| !n.trim().is_empty()).unwrap_or(&m.name) == body
    };
    s.doc.features.iter().rev().find_map(|f| {
        let solidcraft_doc::FeatureKind::MeshImport { meshes, .. } = &f.kind else { return None };
        if f.id == made_by {
            // The k-th body the feature made.
            let k = state.bodies.iter().filter(|b| b.feature == f.id).position(|b| b.name == body)?;
            return (k < meshes.len()).then_some((f.id, k));
        }
        meshes.iter().enumerate().find(|(k, m)| named(f, *k, m)).map(|(k, _)| (f.id, k))
    })
}

/// Replaces the scan `body`'s triangles with `positions` and `triangles` (where the scan lies
/// now), in the Mesh Import feature that keeps it: one undo step.
pub fn replace_mesh(s: &mut Session, body: &str, positions: &[Vec3], triangles: &[[u32; 3]], cmd: &str) -> Result<u64> {
    let (feature, k) =
        source(s, body).ok_or_else(|| bad(cmd, format!("`{body}` is not a scan brought in by Insert Mesh, so it cannot be changed here")))?;
    // Where the scan lies now against where it was brought in: the same, or moved rigidly.
    let back = moved_since(s, body, feature, k)
        .ok_or_else(|| bad(cmd, format!("`{body}` has been reshaped by a later feature: clean it before that")))?
        .map(|moved| moved.inverse());
    let flat: Vec<f64> = positions.iter().map(|p| back.as_ref().map_or(*p, |b| b.apply(*p))).flat_map(|p| [p.x, p.y, p.z]).collect();
    let tris: Vec<u32> = triangles.iter().flatten().copied().collect();
    let f = s.doc_mut().feature_mut(feature).ok_or_else(|| bad(cmd, "the scan's feature is gone"))?;
    if let solidcraft_doc::FeatureKind::MeshImport { meshes, .. } = &mut f.kind
        && let Some(m) = meshes.get_mut(k)
    {
        m.positions = Arc::from(flat);
        m.triangles = Arc::from(tris);
    }
    s.refresh();
    match s.model.result(feature).and_then(|r| r.error.clone()) {
        Some(e) => Err(EngineError::Other(e)),
        None => Ok(feature),
    }
}

/// Where the scan `body` lies now against where the Mesh Import `feature` brought it in (its
/// `k`-th mesh): `Some(None)` where it was, `Some(Some(r))` moved rigidly by `r`, `None` reshaped
/// by a later feature (a clean step, a Split step).
fn moved_since(s: &Session, body: &str, feature: u64, k: usize) -> Option<Option<Rigid>> {
    let now: Vec<Vec3> = s.model.state().body(body).and_then(|b| b.body.triangle_mesh()).map(|(p, _)| p.to_vec()).unwrap_or_default();
    // The stored points as the kernel builds the body from them: equal points (to the bit) welded,
    // the first of each kept, in order.
    let kept: Vec<Vec3> = match s.doc.feature(feature).map(|f| &f.kind) {
        Some(solidcraft_doc::FeatureKind::MeshImport { meshes, .. }) => meshes.get(k).map(|m| welded_points(&m.positions)).unwrap_or_default(),
        _ => Vec::new(),
    };
    if kept == now { Some(None) } else { Rigid::between(&kept, &now).map(Some) }
}

/// Whether the scan `body`, brought in by Insert Mesh, has been reshaped by a later feature, so
/// [`replace_mesh`] would refuse it: a tool changes it by a step of its own instead.
pub fn reshaped(s: &Session, body: &str) -> bool {
    source(s, body).is_some_and(|(feature, k)| moved_since(s, body, feature, k).is_none())
}

/// Flat x, y, z coordinates as points, equal ones (to the bit) kept once, first first: the points
/// of the body the kernel builds from them (`kernel::mesh_body`), without building it.
fn welded_points(flat: &[f64]) -> Vec<Vec3> {
    let mut seen: std::collections::HashSet<[u64; 3]> = std::collections::HashSet::with_capacity(flat.len() / 3);
    flat.as_chunks::<3>()
        .0
        .iter()
        .filter(|c| seen.insert([(c[0] + 0.0).to_bits(), (c[1] + 0.0).to_bits(), (c[2] + 0.0).to_bits()]))
        .map(|c| Vec3::new(c[0], c[1], c[2]))
        .collect()
}

/// The pieces last found: for which scan (its name and where its points are held) and the pieces.
type CachedPieces = (String, usize, usize, Arc<Pieces>);
static PIECES: std::sync::Mutex<Option<CachedPieces>> = std::sync::Mutex::new(None);

/// The pieces of the scan `body` (or the selected or only one), largest first: found once per scan
/// and kept while the scan is unchanged.
pub fn pieces_of(s: &Session, body: Option<&str>, cmd: &str) -> Result<(String, Arc<Pieces>)> {
    let name = mesh_name(s, &json!({ "body": body }), cmd)?;
    let state = s.model.state();
    let (positions, triangles) =
        state.body(&name).and_then(|b| b.body.triangle_mesh()).ok_or_else(|| bad(cmd, format!("`{name}` is not a scan (a mesh body)")))?;
    let key = (positions.as_ptr() as usize, positions.len());
    if let Ok(cached) = PIECES.lock()
        && let Some((n, ptr, len, p)) = cached.as_ref()
        && *n == name
        && (*ptr, *len) == key
    {
        return Ok((name, p.clone()));
    }
    let found = Arc::new(pieces::pieces(&Scan::new(positions, triangles)));
    if let Ok(mut cached) = PIECES.lock() {
        *cached = Some((name.clone(), key.0, key.1, found.clone()));
    }
    Ok((name, found))
}

/// The piece of `found` (the pieces of the scan `body`) under `point`: the piece of the
/// triangle nearest it.
pub fn piece_at(s: &Session, body: &str, found: &Pieces, point: Vec3) -> Option<usize> {
    let shown = super::shown_mesh(s, body)?;
    let t = solidcraft_scan::base::nearest_triangle(&Scan::new(&shown.positions, &shown.triangles), point)?;
    found.of.get(t).copied().filter(|&k| k != u32::MAX).map(|k| k as usize)
}

/// The share parameter `below`, 0 to 0.5.
fn share(p: &Value, cmd: &str) -> Result<f64> {
    match p.get("below").filter(|v| !v.is_null()) {
        Some(v) => v.as_f64().filter(|x| (0.0..=0.5).contains(x)).ok_or_else(|| bad(cmd, "`below` must be a share of the largest piece, 0 to 0.5")),
        None => Ok(FLOATING_SHARE),
    }
}

/// The default largest hole Fill Holes closes, in edges round it.
pub const MAX_EDGES: usize = 300;

/// The rings last surveyed: for which scan (its name and where its points are held) and the survey.
type CachedSurvey = (String, usize, usize, Arc<Survey>);
static SURVEY: std::sync::Mutex<Option<CachedSurvey>> = std::sync::Mutex::new(None);

/// The holes and rims of the scan `body` (or the selected or only one): surveyed once per scan and
/// kept while the scan is unchanged.
pub fn holes_of(s: &Session, body: Option<&str>, cmd: &str) -> Result<(String, Arc<Survey>)> {
    let name = mesh_name(s, &json!({ "body": body }), cmd)?;
    // Where the scan shows: the holes are marked and clicked there.
    let shown = super::shown_mesh(s, &name).ok_or_else(|| bad(cmd, format!("`{name}` is not a scan (a mesh body)")))?;
    let (positions, triangles) = (shown.positions.as_slice(), shown.triangles.as_slice());
    let key = (positions.as_ptr() as usize, positions.len());
    if let Ok(cached) = SURVEY.lock()
        && let Some((n, ptr, len, found)) = cached.as_ref()
        && *n == name
        && (*ptr, *len) == key
    {
        return Ok((name, found.clone()));
    }
    let found = Arc::new(holes::survey(&Scan::new(positions, triangles)));
    if let Ok(mut cached) = SURVEY.lock() {
        *cached = Some((name.clone(), key.0, key.1, found.clone()));
    }
    Ok((name, found))
}

/// Whether a clean tool writes the scan back into its Mesh Import (`in_place`, the old way, kept
/// behind a preference) rather than adding a Scan Clean step to the timeline.
fn in_place(p: &Value) -> bool {
    crate::params::bool_(p, "in_place").unwrap_or(false)
}

/// What a clean step did on a scan.
pub(super) struct Applied {
    /// What the step did, or with nothing to do, what it found.
    pub report: Report,
    /// The scan's triangles and points after it.
    pub triangle_count: usize,
    pub vertices: usize,
    /// The feature that keeps the step; none when there was nothing to do.
    pub feature: Option<u64>,
    /// Why there was nothing to do: the scan is as it was and no step was added.
    pub nothing: Option<String>,
    /// What adding the step replied, as a feature command replies; none written back in place.
    pub added: Option<Value>,
}

impl Applied {
    /// `false` in the reply when there was nothing to do; left out when the step was done.
    pub fn changed(&self) -> Option<bool> {
        self.nothing.as_ref().map(|_| false)
    }
}

/// `step` done on the scan `body`: as a Scan Clean step added to the timeline (its settings only;
/// the scan is made again from the one before it each time the design is evaluated), or with
/// `in_place` written back into the scan's Mesh Import. What it did, and the feature that keeps
/// it. A scan that needs nothing of the step is no failure: the scan stays as it is, no step is
/// added, and what comes back says why (`nothing`), so a batch of steps goes on.
pub(super) fn apply(s: &mut Session, p: &Value, body: &str, step: CleanStep, cmd: &str) -> Result<Applied> {
    step.check().map_err(|e| bad(cmd, e.to_string()))?;
    // Run with its expressions worked out now; the timeline keeps them as written.
    let resolved = step.resolved(|e| s.doc.eval(e.as_str(), solidcraft_doc::expr::Kind::Length)).map_err(|e| bad(cmd, e.to_string()))?;
    let (done, component) = {
        let state = s.model.state();
        let scan = state.body(body).ok_or_else(|| bad(cmd, format!("no body `{body}`")))?;
        if scan.body.triangle_mesh().is_none() {
            return Err(bad(cmd, format!("`{body}` is not a scan (a mesh body)")));
        }
        let mut with = Vec::with_capacity(step.with().len());
        for name in step.with() {
            if name.0 == body {
                return Err(bad(cmd, "`with` names the scan itself"));
            }
            let other = state.body(name).ok_or_else(|| bad(cmd, format!("no body `{}`", name.0)))?;
            if other.body.triangle_mesh().is_none() {
                return Err(bad(cmd, format!("`{}` is not a scan (a mesh body)", name.0)));
            }
            with.push(&other.body);
        }
        let done = match scan_clean::clean(&resolved, &scan.body, &with) {
            Ok(done) => done,
            Err(Refused::Nothing(why, report)) => {
                let (vertices, triangles) = scan.body.triangle_mesh().map_or((0, 0), |(p, t)| (p.len(), t.len()));
                return Ok(Applied { report, triangle_count: triangles, vertices, feature: None, nothing: Some(why), added: None });
            }
            Err(e) => return Err(bad(cmd, e.why())),
        };
        (done, s.doc.model_body_component(scan))
    };
    let (vertices, count) = done.body.triangle_mesh().map_or((0, 0), |(p, t)| (p.len(), t.len()));
    let applied = |feature: u64, added: Option<Value>| Applied {
        report: done.report.clone(),
        triangle_count: count,
        vertices,
        feature: Some(feature),
        nothing: None,
        added,
    };
    let kept_before = if !s.doc.scan_selections.is_empty() { super::select::kept_scans(s) } else { Vec::new() };
    let live_before = super::select::live_scan(s);
    if in_place(p) {
        let (positions, triangles) = done.body.triangle_mesh().ok_or_else(|| bad(cmd, "the cleaned scan has no triangles"))?;
        let (positions, triangles) = (positions.to_vec(), triangles.to_vec());
        let feature = replace_mesh(s, body, &positions, &triangles, cmd)?;
        if !kept_before.is_empty() {
            super::select::carry_kept(s, &kept_before);
        }
        super::select::carry_live(s, live_before, false);
        return Ok(applied(feature, None));
    }
    let mut params = json!({});
    if let Some(name) = crate::params::str_(p, "name") {
        params["name"] = json!(name);
    }
    // The step belongs where the scan does: an inserted scan is in a component of its own.
    let active = std::mem::replace(&mut s.active_component, component);
    let added = super::super::features::add_feature_in(s, &params, FeatureKind::ScanClean { body: body.into(), step }, false);
    s.active_component = active;
    let added = added?;
    if !kept_before.is_empty() {
        super::select::carry_kept(s, &kept_before);
    }
    super::select::carry_live(s, live_before, false);
    let feature = added.get("feature").and_then(Value::as_u64).ok_or_else(|| bad(cmd, "the step was not added"))?;
    Ok(applied(feature, Some(added)))
}

/// Points clicked on the scan, `key` a list of [x, y, z]; none when not given.
fn points(p: &Value, key: &str, cmd: &str) -> Result<Vec<[f64; 3]>> {
    let Some(list) = p.get(key).filter(|v| !v.is_null()) else { return Ok(Vec::new()) };
    let why = || bad(cmd, format!("`{key}` must be a list of at most 10000 points [x, y, z]"));
    let list = list.as_array().filter(|l| l.len() <= 10_000).ok_or_else(why)?;
    list.iter().map(|v| crate::params::vec3(v).map(|q| [q.x, q.y, q.z]).ok_or_else(why)).collect()
}

/// Points given where the scan shows, as the step keeps them: in the scan's own frame (the step
/// is made again on the scan in its component, wherever the component is placed).
fn kept_points(s: &Session, body: &str, points: Vec<[f64; 3]>) -> Vec<[f64; 3]> {
    let Some(back) = super::scan_frame(s, body).and_then(|w| solidcraft_doc::mat_inverse(&w)) else { return points };
    points
        .into_iter()
        .map(|q| {
            let l = solidcraft_doc::apply_point(&back, Vec3::new(q[0], q[1], q[2]));
            [l.x, l.y, l.z]
        })
        .collect()
}

pub(super) fn remove_floating(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.remove_floating";
    let below = share(p, cmd)?;
    let name = mesh_name(s, p, cmd)?;
    let (keep, remove) = (kept_points(s, &name, points(p, "keep", cmd)?), kept_points(s, &name, points(p, "remove", cmd)?));
    let done = apply(s, p, &name, CleanStep::RemoveFloating { below, keep, remove }, cmd)?;
    let Report::Floating { pieces, removed, removed_triangles } = done.report else { return Err(bad(cmd, "the step did something else")) };
    let reply = ScanFloatingResult {
        body: name,
        pieces,
        removed,
        removed_triangles,
        triangles: done.triangle_count,
        feature: done.feature,
        changed: done.changed(),
        note: done.nothing,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

pub(super) fn fill_holes(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.fill_holes";
    let max_edges = match p.get("max_edges").filter(|v| !v.is_null()) {
        Some(v) => v.as_u64().filter(|n| (3..=5000).contains(n)).ok_or_else(|| bad(cmd, "`max_edges` must be a whole number from 3 to 5000"))? as u32,
        None => MAX_EDGES as u32,
    };
    let fair = crate::params::bool_(p, "fair").unwrap_or(true);
    let name = mesh_name(s, p, cmd)?;
    let at = kept_points(s, &name, points(p, "at", cmd)?);
    let done = apply(s, p, &name, CleanStep::FillHoles { max_edges, fair, at }, cmd)?;
    let Report::Holes { holes, filled, failed, larger, added_triangles, unfillable_edges, ref left } = done.report else {
        return Err(bad(cmd, "the step did something else"));
    };
    let reply = ScanHolesResult {
        body: name,
        holes,
        filled,
        failed,
        left: left
            .iter()
            .map(|u| crate::schema::scan::ScanHoleLeft { at: [u.at.x, u.at.y, u.at.z], edges: u.edges, why: u.why.to_owned() })
            .collect(),
        larger,
        added_triangles,
        unfillable_edges,
        feature: done.feature,
        changed: done.changed(),
        note: done.nothing,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

pub(super) fn remove_markers(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.remove_markers";
    let name = mesh_name(s, p, cmd)?;
    let fair = crate::params::bool_(p, "fair").unwrap_or(true);
    let at = p.get("at").filter(|v| !v.is_null());
    let given = points(p, "centres", cmd)?;
    let (radius, centres) = match (at, given.is_empty()) {
        (Some(_), false) => return Err(bad(cmd, "give `at` (a marker to find the others from) or `centres` with `radius`, not both")),
        (None, true) => return Err(bad(cmd, "click a marker (`at`), or give `centres` with `radius`")),
        (None, false) => {
            if crate::params::expr(p, "radius").is_none() {
                return Err(bad(cmd, "`centres` need the markers' `radius`"));
            }
            (length(s, p, "radius", 1.0, cmd)?, given)
        }
        (Some(v), true) => {
            let q = crate::params::vec3(v).filter(|q| q.is_finite()).ok_or_else(|| bad(cmd, "`at` is a place [x, y, z] of numbers"))?;
            let tolerance = match crate::params::expr(p, "tolerance") {
                Some(_) => Some(length(s, p, "tolerance", 0.1, cmd)?),
                None => None,
            };
            // Found where the scan shows, as the marker was clicked; kept in its own frame below.
            let found = {
                let shown = super::shown_mesh(s, &name).ok_or_else(|| bad(cmd, format!("`{name}` is not a scan (a mesh body)")))?;
                solidcraft_scan::markers::find(&Scan::new(&shown.positions, &shown.triangles), q, tolerance).map_err(|e| bad(cmd, e.to_string()))?
            };
            (found.radius, found.centres.iter().map(|c| [c.x, c.y, c.z]).collect())
        }
    };
    let mut reply = ScanMarkersResult {
        body: name.clone(),
        radius,
        centres: centres.clone(),
        removed_triangles: None,
        filled: None,
        failed: None,
        triangles: None,
        feature: None,
        changed: None,
        note: None,
        param_warnings: Vec::new(),
    };
    if crate::params::bool_(p, "preview") == Some(true) {
        return serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()));
    }
    let centres = kept_points(s, &name, centres);
    let done = apply(s, p, &name, CleanStep::RemoveMarkers { radius, centres, fair }, cmd)?;
    let Report::Markers { removed_triangles, filled, failed, .. } = done.report else { return Err(bad(cmd, "the step did something else")) };
    reply.removed_triangles = Some(removed_triangles);
    reply.filled = Some(filled);
    reply.failed = Some(failed);
    reply.triangles = Some(done.triangle_count);
    reply.feature = done.feature;
    reply.changed = done.changed();
    reply.note = done.nothing;
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

pub(super) fn remove_and_fill(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.remove_and_fill";
    let name = mesh_name(s, p, cmd)?;
    let fair = crate::params::bool_(p, "fair").unwrap_or(true);
    let area = super::flatten::step_area(s, p, &name, cmd)?
        .ok_or_else(|| bad(cmd, "choose the part to take off: `point` with `grow` or `radius`, `saved`, `selected: true` or `area`"))?;
    let done = apply(s, p, &name, CleanStep::RemoveAndFill { area, fair }, cmd)?;
    let triangles = done.triangle_count;
    // Taking a part off always changes the scan: there is no "nothing to do" for it.
    let feature = done.feature.ok_or_else(|| bad(cmd, "the step was not added"))?;
    let Report::RemoveAndFill { removed_triangles, filled, failed, added_triangles, open_to_edge } = done.report else {
        return Err(bad(cmd, "the step did something else"));
    };
    let reply = ScanRemoveFillResult {
        body: name,
        removed_triangles,
        filled,
        failed,
        added_triangles,
        open_to_edge,
        triangles,
        feature,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

pub(super) fn reduce(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.reduce";
    let ratio = match p.get("ratio").filter(|v| !v.is_null()) {
        Some(v) => Some(v.as_f64().filter(|x| *x > 0.0 && *x <= 1.0).ok_or_else(|| bad(cmd, "`ratio` must be a share above 0 and at most 1"))?),
        None => None,
    };
    let triangles = match p.get("triangles").filter(|v| !v.is_null()) {
        Some(v) => Some(v.as_u64().filter(|n| *n >= 1).ok_or_else(|| bad(cmd, "`triangles` must be a whole number from 1"))?),
        None => None,
    };
    if ratio.is_some() && triangles.is_some() {
        return Err(bad(cmd, "give `ratio` or `triangles`, not both"));
    }
    let max_error = match crate::params::expr(p, "max_error") {
        Some(_) => length(s, p, "max_error", 1.0, cmd)?,
        None => 0.0,
    };
    let within = match crate::params::expr(p, "within") {
        Some(_) => {
            let w = length(s, p, "within", 1.0, cmd)?;
            if !(w > 0.0) {
                return Err(bad(cmd, "`within` must be a length above 0"));
            }
            Some(w)
        }
        None => None,
    };
    let keep_rim = crate::params::bool_(p, "keep_rim").unwrap_or(true);
    let name = mesh_name(s, p, cmd)?;
    let area = super::flatten::step_area(s, p, &name, cmd)?;
    let done = apply(s, p, &name, CleanStep::Reduce { within, ratio, triangles, max_error, keep_rim, area }, cmd)?;
    let count = done.triangle_count;
    let Report::Reduce { before, collapses, stopped, largest_error, measured } = done.report else {
        return Err(bad(cmd, "the step did something else"));
    };
    let reply = ScanReduceResult {
        body: name,
        before,
        triangles: count,
        collapses,
        stopped: stopped.into(),
        largest_error,
        within,
        farthest: measured.map(|(farthest, _)| farthest),
        share_within: measured.map(|(_, share)| share),
        feature: done.feature,
        changed: done.changed(),
        note: done.nothing,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

pub(super) fn tidy_rim(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.tidy_rim";
    let ears = crate::params::bool_(p, "ears").unwrap_or(true);
    let holes = crate::params::bool_(p, "holes").unwrap_or(false);
    let rows = match p.get("rows").filter(|v| !v.is_null()) {
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n <= solidcraft_scan::rim::MOST_ROWS)
            .ok_or_else(|| bad(cmd, "`rows` must be a whole number from 0 to 20"))?,
        None => 0,
    };
    let even = match crate::params::expr(p, "even") {
        Some(_) => length(s, p, "even", 1.0, cmd)?,
        None => 0.0,
    };
    if !(even >= 0.0) {
        return Err(bad(cmd, "`even` must be a length of 0 or more"));
    }
    if !ears && rows == 0 && even == 0.0 {
        return Err(bad(cmd, "nothing to do: give `ears: true`, `rows` or `even`"));
    }
    let name = mesh_name(s, p, cmd)?;
    let done = apply(s, p, &name, CleanStep::TidyRim { ears, rows, even, holes }, cmd)?;
    let count = done.triangle_count;
    let Report::TidyRim { ears, trimmed, moved, farthest } = done.report else { return Err(bad(cmd, "the step did something else")) };
    let reply = crate::schema::scan::ScanTidyRimResult {
        body: name,
        ears,
        trimmed,
        moved,
        farthest,
        triangles: count,
        feature: done.feature,
        changed: done.changed(),
        note: done.nothing,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

pub(super) fn repair(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.repair";
    let name = mesh_name(s, p, cmd)?;
    let crossings = crate::params::bool_(p, "crossings").unwrap_or(true);
    let done = apply(s, p, &name, CleanStep::Repair { crossings }, cmd)?;
    let count = done.triangle_count;
    let Report::Repair { joined, duplicates, non_manifold, slivers, crossings, crossing_faces, refilled } = done.report else {
        return Err(bad(cmd, "the step did something else"));
    };
    let reply = ScanRepairResult {
        body: name,
        joined,
        duplicates,
        non_manifold,
        slivers,
        crossings,
        crossing_faces,
        refilled,
        triangles: count,
        feature: done.feature,
        changed: done.changed(),
        note: done.nothing,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

/// Clean Up: Repair, Remove Floating, Fill Holes and, when asked, Reduce, each kept as its own
/// step (with `in_place` each written back into the Insert Mesh); a tool with nothing to do is
/// left out with the reason.
pub(super) fn clean_up(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.clean_up";
    let name = mesh_name(s, p, cmd)?;
    let on = |key: &str| crate::params::bool_(p, key).unwrap_or(true);
    let reduce = match p.get("reduce").filter(|v| !v.is_null()) {
        Some(v) => Some(v.as_f64().filter(|r| *r > 0.0 && *r < 1.0).ok_or_else(|| bad(cmd, "`reduce` must be a share above 0 and below 1"))?),
        None => None,
    };
    let mut plan: Vec<(&str, Value)> = Vec::new();
    if on("repair") {
        plan.push(("scan.repair", json!({ "body": name })));
    }
    if on("floating") {
        plan.push(("scan.remove_floating", json!({ "body": name })));
    }
    if on("holes") {
        plan.push(("scan.fill_holes", json!({ "body": name })));
    }
    if let Some(r) = reduce {
        plan.push(("scan.reduce", json!({ "body": name, "ratio": r })));
    }
    if plan.is_empty() {
        return Err(bad(cmd, "choose at least one step"));
    }
    // With `in_place` each tool writes the scan back too, so no step is added.
    if in_place(p) {
        for (_, params) in &mut plan {
            params["in_place"] = json!(true);
        }
    }
    let mut steps = Vec::new();
    for (id, params) in plan {
        let spec = super::super::find_command(id).ok_or_else(|| EngineError::UnknownCommand(id.into()))?;
        match spec.run_nested(s, &params) {
            // Nothing to do: left out, saying why; the rest go on.
            Ok(reply) if reply.get("changed") == Some(&Value::Bool(false)) => {
                let note = reply.get("note").and_then(Value::as_str).unwrap_or("nothing to do").to_owned();
                steps.push(ScanCleanUpStep { command: id.into(), done: false, note, feature: None });
            }
            Ok(reply) => {
                let note = match id {
                    "scan.repair" => format!(
                        "{} cracks joined, {} copies, {} over-shared edges, {} slivers, {} crossings put right",
                        reply["joined"], reply["duplicates"], reply["non_manifold"], reply["slivers"], reply["crossings"]
                    ),
                    "scan.remove_floating" => format!("{} of {} pieces taken off", reply["removed"], reply["pieces"]),
                    "scan.fill_holes" => format!("{} of {} holes closed", reply["filled"], reply["holes"]),
                    _ => format!("{} → {} triangles", reply["before"], reply["triangles"]),
                };
                steps.push(ScanCleanUpStep { command: id.into(), done: true, note, feature: reply["feature"].as_u64() });
            }
            // It could not be done: left out, saying why; the rest go on.
            Err(e) => steps.push(ScanCleanUpStep { command: id.into(), done: false, note: e.to_string(), feature: None }),
        }
    }
    if !steps.iter().any(|st| st.done) {
        let why: Vec<String> = steps.iter().map(|st| format!("{}: {}", st.command, st.note)).collect();
        return Err(bad(cmd, format!("nothing to clean: {}", why.join("; "))));
    }
    let triangles = s.model.state().body(&name).and_then(|b| b.body.triangle_mesh()).map_or(0, |(_, t)| t.len());
    let reply = ScanCleanUpResult { body: name, steps, triangles, param_warnings: Vec::new() };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}
