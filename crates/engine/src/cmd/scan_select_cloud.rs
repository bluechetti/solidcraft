//! `scan.select` on a point cloud (`cloud`): the points selected by a brush, a polygon, a region,
//! the inside of a closed curve (`scan.select_inside_curve` with `cloud`), a box, all, none or
//! the inverse or the selection grown or shrunk, held by the session as a scan's selected
//! triangles are: a view of the cloud, not part of the design and not an undo step. The fits
//! take it (`scan.fit_*` with the same `cloud` and no `point`). It follows the cloud while its
//! points are the same count; a cloud inserted again or cut down gives it up.

use std::sync::Arc;

use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_doc::ids::ObjectId;

use super::{MOST_PLACES, MOST_RINGS, Mode, NEXT_STAMP, mode, points};
use crate::params::bad;
use crate::schema::scan_select::{ScanDeleteSelectionResult, ScanKeepSelectionResult, ScanSelectResult};
use crate::{EngineError, Result, Session};

/// What Region and the spacing read of a point cloud's points, kept with what it was read from: the
/// cloud's points (held, so the same buffer is the same points), where its frame sits and where
/// the cloud is placed. The same three give the same places, so the index holds for them.
#[derive(Debug)]
pub struct CloudCache {
    points: Arc<[f32]>,
    origin: Vec3,
    transform: solidcraft_doc::Mat,
    index: solidcraft_scan::selection::CloudIndex,
}

/// What a cloud's places come from.
type CloudKey = (Arc<[f32]>, Vec3, solidcraft_doc::Mat);

/// The index kept for the cloud with this `key` of `count` points, if there is one.
fn kept_index(s: &Session, key: &CloudKey, count: usize) -> Option<Arc<CloudCache>> {
    s.cloud_index.as_ref().filter(|c| Arc::ptr_eq(&c.points, &key.0) && c.origin == key.1 && c.transform == key.2 && c.index.holds(count)).cloned()
}

/// The index of the cloud with this `key` and these `places`: the one kept if it is of them, else
/// made now and kept (a cloud moved, cut down or replaced is read again).
fn indexed(s: &mut Session, key: &CloudKey, places: &[Vec3]) -> Arc<CloudCache> {
    if let Some(kept) = kept_index(s, key, places.len()) {
        return kept;
    }
    let made =
        Arc::new(CloudCache { points: key.0.clone(), origin: key.1, transform: key.2, index: solidcraft_scan::selection::CloudIndex::new(places) });
    s.cloud_index = Some(made.clone());
    made
}

/// What is selected on a point cloud.
#[derive(Debug)]
pub struct CloudSelected {
    /// The cloud's id, and its name.
    pub id: ObjectId,
    pub cloud: String,
    /// One flag a point.
    pub selected: Arc<Vec<bool>>,
    pub count: usize,
    /// This selection's own number, as [`super::ScanSelected::stamp`].
    pub stamp: u64,
}

/// What is selected on the cloud `id` of `points` points now, if it is of the cloud as it is.
pub fn selected(s: &Session, id: ObjectId, points: usize) -> Option<Arc<CloudSelected>> {
    s.cloud_selection.clone().filter(|k| k.id == id && k.selected.len() == points)
}

pub(super) fn select(s: &mut Session, p: &Value, cmd: &str) -> Result<Value> {
    let ways = ["brush", "polygon", "region", "inside", "box", "saved", "all", "none", "invert", "grow", "shrink"];
    for other in ["shape", "triangles", "unexplained", "body"] {
        if p.get(other).is_some_and(|v| !v.is_null() && *v != json!(false)) {
            return Err(bad(cmd, format!("`{other}` is for a scan's triangles: with `cloud`, give one of {}", ways.join(", "))));
        }
    }
    let given: Vec<&str> = ways.iter().copied().filter(|k| p.get(*k).is_some_and(|v| !v.is_null() && *v != json!(false))).collect();
    let [way] = given[..] else {
        return Err(bad(cmd, format!("give one way to select points: {}", ways.join(", "))));
    };
    let mode = mode(p, cmd)?;
    let cloud = super::super::mesh::find_cloud(s, p, cmd)?;
    let (id, name, count) = (cloud.id, cloud.name.clone(), cloud.len());
    let cloud_name = name.as_str();
    let key: CloudKey = (cloud.points.values().clone(), cloud.origin, cloud.transform);
    // The ways that say what is selected whole, or that name a selection kept, need no places; nor
    // does a brush on a cloud whose index is kept (it reads the places it needs from the points).
    let kept_for_brush = if way == "brush" { kept_index(s, &key, count) } else { None };
    let places: Vec<Vec3> = if matches!(way, "all" | "none" | "invert" | "saved") || kept_for_brush.is_some() {
        Vec::new()
    } else {
        (0..count).filter_map(|i| cloud.world_point(i)).collect()
    };
    let before = selected(s, id, count);
    let current = || before.as_ref().map(|k| (*k.selected).clone()).unwrap_or_else(|| vec![false; count]);
    let v = &p[way];
    let found = match way {
        "all" => vec![true; count],
        "none" => vec![false; count],
        "invert" => current().into_iter().map(|f| !f).collect(),
        "region" => {
            let point = crate::params::vec3(&v["point"]).ok_or_else(|| bad(cmd, "`region.point` must be [x, y, z]"))?;
            let angle = v.get("angle").and_then(Value::as_f64).unwrap_or(super::REGION_ANGLE);
            if !(1.0..=90.0).contains(&angle) {
                return Err(bad(cmd, "`region.angle` is 1 to 90 degrees"));
            }
            let crease = match v.get("until").and_then(Value::as_str) {
                None | Some("facing") => false,
                Some("crease") => true,
                Some(_) => return Err(bad(cmd, "`region.until` is facing or crease")),
            };
            let kept = indexed(s, &key, &places);
            solidcraft_scan::selection::points_region_in(&places, &kept.index, point, angle.to_radians(), crease)
        }
        "inside" => {
            let sketch = v.get("sketch").filter(|k| !k.is_null());
            let curves: Vec<String> =
                v.get("curves").and_then(Value::as_array).map_or_else(Vec::new, |a| a.iter().filter_map(|c| c.as_str().map(str::to_owned)).collect());
            let (_, _, path) = super::super::section::along_path(s, sketch, &curves, cmd)?;
            let kept = indexed(s, &key, &places);
            solidcraft_scan::selection::points_inside_curve(&places, &kept.index, &path).map_err(|e| bad(cmd, e.to_string()))?
        }
        "saved" => {
            let name = v.as_str().ok_or_else(|| bad(cmd, "`saved` is the name of a kept selection"))?;
            let kept = s
                .doc
                .cloud_selections
                .iter()
                .find(|k| k.name == name)
                .ok_or_else(|| bad(cmd, format!("no kept selection `{name}` of a point cloud")))?;
            if kept.body != cloud_name || kept.of() != count {
                return Err(bad(cmd, format!("the kept selection `{name}` is of `{}` as it was, not of `{cloud_name}` as it is now", kept.body)));
            }
            kept.flags()
        }
        "grow" | "shrink" => {
            let rings = v
                .as_u64()
                .filter(|n| (1..=MOST_RINGS).contains(n))
                .ok_or_else(|| bad(cmd, format!("`{way}` is a number of rings, 1 to {MOST_RINGS}")))?;
            // A ring is as wide as `step`, else twice the cloud's point spacing.
            let step = match crate::params::expr(p, "step") {
                Some(e) => s.doc.eval(&e, solidcraft_doc::expr::Kind::Length).map_err(|e| bad(cmd, format!("step: {e}")))?,
                None => 2.0 * indexed(s, &key, &places).index.spacing(),
            };
            if !(step.is_finite() && step > 0.0) {
                return Err(bad(cmd, "`step` is how wide a ring is, a length above 0 (the cloud's points have no spacing to take it from)"));
            }
            solidcraft_scan::selection::points_grown(&places, &current(), step * rings as f64, way == "grow")
        }
        "polygon" => {
            let (ring, view, through) = super::polygon_of(v, cmd)?;
            solidcraft_scan::selection::points_seen_inside(&places, &ring, &view, through)
        }
        "box" => {
            let corner =
                |key: &str| crate::params::vec3(&v[key]).ok_or_else(|| bad(cmd, format!("`box.{key}` must be a point [x, y, z] of numbers")));
            let (lo, hi) = (corner("min")?, corner("max")?);
            if lo.x > hi.x || lo.y > hi.y || lo.z > hi.z {
                return Err(bad(cmd, "`box.min` must be below `box.max` on every axis"));
            }
            places.iter().map(|q| q.x >= lo.x && q.x <= hi.x && q.y >= lo.y && q.y <= hi.y && q.z >= lo.z && q.z <= hi.z).collect()
        }
        _ => {
            let at = points(&v["points"], cmd, "brush.points", 1)?;
            debug_assert!(at.len() <= MOST_PLACES);
            let radius = match crate::params::expr(v, "radius") {
                Some(e) => s.doc.eval(&e, solidcraft_doc::expr::Kind::Length).map_err(|e| bad(cmd, format!("brush.radius: {e}")))?,
                None => return Err(bad(cmd, "`brush.radius` is the brush's radius, a length above 0")),
            };
            if !(radius.is_finite() && radius > 0.0) {
                return Err(bad(cmd, "`brush.radius` must be a length above 0"));
            }
            // The first brush on a cloud reads its index (kept for the next); after that a stroke
            // searches a few rows of cells, not all of the cloud's points.
            let index = match kept_for_brush {
                Some(kept) => kept,
                None => indexed(s, &key, &places),
            };
            let world = |i: usize| solidcraft_doc::point_cloud::world_place(&key.0, key.1, &key.2, i).unwrap_or(Vec3::ZERO);
            index.index.points_near(count, world, &at, radius)
        }
    };
    let flags: Vec<bool> = match (mode, way) {
        // These say what is selected whole, whichever the mode.
        (_, "all" | "none" | "invert" | "grow" | "shrink") => found,
        (Mode::Replace, _) => found,
        (Mode::Add, _) => current().into_iter().zip(&found).map(|(a, b)| a | *b).collect(),
        (Mode::Remove, _) => current().into_iter().zip(&found).map(|(a, b)| a & !*b).collect(),
    };
    let total = flags.iter().filter(|f| **f).count();
    let changed = before.as_ref().is_none_or(|k| *k.selected != flags) && !(before.is_none() && total == 0);
    let stamp = match before.as_ref().filter(|_| !changed) {
        Some(k) => k.stamp,
        None => NEXT_STAMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
    };
    s.cloud_selection = (total > 0).then(|| Arc::new(CloudSelected { id, cloud: name.clone(), selected: Arc::new(flags), count: total, stamp }));
    let reply = ScanSelectResult {
        body: name,
        triangles: 0,
        area: 0.0,
        of: count,
        points: Some(total),
        changed,
        pieces: None,
        limit: None,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

/// Keep what is selected on a point cloud in the design (`scan.keep_selection`): the cloud `p`
/// names, else the one a selection is held on.
pub(super) fn keep(s: &mut Session, p: &Value, cmd: &str) -> Result<Value> {
    let pick = match p.get("cloud").filter(|v| !v.is_null()) {
        Some(_) => p.clone(),
        None => json!({"cloud": s.cloud_selection.as_ref().map(|k| k.id)}),
    };
    let cloud = super::super::mesh::find_cloud(s, &pick, cmd)?;
    let (id, cloud_name, count) = (cloud.id, cloud.name.clone(), cloud.len());
    let held = selected(s, id, count).ok_or_else(|| bad(cmd, "nothing is selected on the point cloud: select some of its points first"))?;
    let name = match crate::params::str_(p, "name").map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) if n.chars().count() > solidcraft_doc::scan_selection::MAX_NAME => return Err(bad(cmd, "the name is too long")),
        Some(n) => n.to_owned(),
        None => (1..).map(|n| format!("Selection {n}")).find(|n| !s.doc.cloud_selections.iter().any(|k| k.name == *n)).unwrap_or_default(),
    };
    let kept = solidcraft_doc::scan_selection::ScanSelection::from_flags(&name, &cloud_name, &held.selected);
    let replaced = s.doc.cloud_selections.iter().any(|x| x.name == name);
    if !replaced && s.doc.cloud_selections.len() >= solidcraft_doc::scan_selection::MAX_SELECTIONS {
        return Err(bad(cmd, "the design keeps as many selections as it can: delete one first"));
    }
    let points = kept.count();
    let doc = s.doc_mut();
    match doc.cloud_selections.iter_mut().find(|x| x.name == name) {
        Some(old) => *old = kept,
        None => doc.cloud_selections.push(kept),
    }
    let reply = ScanKeepSelectionResult { name, body: cloud_name, triangles: 0, points: Some(points), replaced, param_warnings: Vec::new() };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

/// Take a kept selection of a point cloud out of the design (`scan.delete_selection` with `cloud`).
pub(super) fn delete(s: &mut Session, name: &str, cmd: &str) -> Result<Value> {
    if !s.doc.cloud_selections.iter().any(|k| k.name == name) {
        return Err(bad(cmd, format!("no kept selection `{name}` of a point cloud")));
    }
    s.doc_mut().cloud_selections.retain(|k| k.name != name);
    let reply = ScanDeleteSelectionResult { name: name.to_owned(), left: s.doc.cloud_selections.len(), param_warnings: Vec::new() };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}
