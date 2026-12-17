//! Aligning scans beyond one pass onto another (#8615), after SurfaceCraft's: `scan.align_all`
//! lays several passes of one part together at once, `scan.align_pairs` lays a scan by points
//! picked in pairs (then fits it onto the surface they were picked on), and `scan.align_to_model`
//! lays a scan onto a solid or surface body. Every move is an ordinary Move of the scan.

use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_geom::Vec3Geom as _;
use solidcraft_scan::Scan;
use solidcraft_scan::align::{self, AllSettings};
use solidcraft_scan::metrology;
use solidcraft_scan::register::{self, Settings};

use super::{CommandSpec, Mesh, made_from, mesh, move_by, move_features, move_scan_individually, placement_mesh};
use crate::params::{bad, bool_, num, str_};
use crate::schema::scan_align_passes::{
    ScanAlignAllParams, ScanAlignAllResult, ScanAlignDatumParams, ScanAlignDatumResult, ScanAlignLink, ScanAlignModelParams, ScanAlignModelResult,
    ScanAlignPairsParams, ScanAlignPairsResult, ScanAlignPass, ScanCombineParams, ScanCombineResult, ScanDatumPlane,
};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Sel, Session};

const ALL_CONTRACT: TypedContract<ScanAlignAllParams> = TypedContract::new();
const ALIGN_CONTRACT: TypedContract<crate::schema::scan_align_passes::ScanAlignParams> = TypedContract::new();
const PAIRS_CONTRACT: TypedContract<ScanAlignPairsParams> = TypedContract::new();
const MODEL_CONTRACT: TypedContract<ScanAlignModelParams> = TypedContract::new();
const COMBINE_CONTRACT: TypedContract<ScanCombineParams> = TypedContract::new();
const DATUM_CONTRACT: TypedContract<ScanAlignDatumParams> = TypedContract::new();

/// How finely a model is meshed to lay a scan on it: a hundredth of a millimetre off at most.
const MODEL_CHORD: f64 = 0.01;

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("scan.align_scans", "Align", crate::checked!("scan.align_scans", align))
        .at("SCAN", "ALIGN")
        .icon("align")
        .contract(&ALIGN_CONTRACT)
        .params("method: own_axes (as scan.quick_align) | to_scan (as scan.register) | all (as scan.align_all) | by_points (as scan.align_pairs) | to_model (as scan.align_to_model); the other parameters are that command's: one way of aligning a scan chosen by name → that command's reply"),
    CommandSpec::new("scan.combine", "Combine Scans", crate::checked!("scan.combine", combine))
        .at("SCAN", "ALIGN")
        .icon("align")
        .contract(&COMBINE_CONTRACT)
        .output(output_schema_for::<ScanCombineResult>)
        .params("body?: the scan the others are fused into and held where it is (default: the first selected scan, else the first); with?: [the other passes] (default: the other selected scans, else every other scan); align?: bool (default true: the passes laid on `body` first, as scan.align_all lays them; false when they already lie together); search?, overlap?: as scan.align_all; cell?: length, sharp?: bool as scan.remesh: the passes laid together and fused into `body` as one even surface (the other passes stay as they are, laid on it), the passes fused in are hidden (shown again from the browser); one undo step → body, with, aligned? (scan.align_all's reply), fused (scan.remesh's reply)"),
    CommandSpec::new("scan.align_all", "Align All Scans", crate::checked!("scan.align_all", align_all))
        .icon("align")
        .contract(&ALL_CONTRACT)
        .output(output_schema_for::<ScanAlignAllResult>)
        .params("bodies?: [scans, in the order they were made] (default: the selected scans, else every scan); hold?: [scans that stay] (default: the first); search?: bool (default true: a pass not yet lying on those before it is placed from wherever it lies, as Align to Scan places one); overlap?: 0.02–0.9 (default 0.1: the least share two passes must have in common to be fitted to each other): every overlapping pair fitted where they lie, then one move for each pass that agrees with all the fits (the errors shared out, not piled on the last); each pass moved kept as a Move of it, one undo step → passes [{body, held, placed, moved, searched?, feature?}], links [{a, b, overlap_before, overlap_after, rms_after, accepted, note?, disagreement?: [mm, degrees]}], rounds"),
    CommandSpec::new("scan.align_pairs", "Align by Points", crate::checked!("scan.align_pairs", align_pairs))
        .icon("align")
        .contract(&PAIRS_CONTRACT)
        .output(output_schema_for::<ScanAlignPairsResult>)
        .params("body?: the scan to move (default: the selected or only one); from: [[x,y,z], …] points on it; onto: [[x,y,z], …] their partners, in order (three pairs or more, not all in a line); to?: the scan or model the partners are on; refine?: bool (default true with `to`: fitted onto it after the points, where its surface allows; refined_rms tells): the turn and shift that lay the points on their partners best (no scale, no mirror), kept as a Move of the scan, one undo step → body, to?, residuals, rms, worst, refined_rms?, matched?, moved, feature?"),
    CommandSpec::new("scan.align_to_model", "Align to Model", crate::checked!("scan.align_to_model", align_to_model))
        .at("SCAN", "CHECK")
        .icon("align")
        .contract(&MODEL_CONTRACT)
        .output(output_schema_for::<ScanAlignModelResult>)
        .params("body?: the scan to move (default: the selected or only one); model?: a solid or surface body (default: the selected one, else the only one); search?: bool (default true: from the ways the two could lie on each other too); ignored?: 0–0.6 (default 0.2: the share of the scan with no model under it, a fixture or the table): the scan fitted onto the model's surface (point-to-plane both ways, trimmed and robust), the model not moved, one undo step kept as a Move of the scan → body, model, moved, rms_before, rms_after, matched, start, converged, rival?, feature?"),
    CommandSpec::new("scan.align_datum", "Align to Datum Planes", crate::checked!("scan.align_datum", align_datum))
        .icon("align")
        .contract(&DATUM_CONTRACT)
        .output(output_schema_for::<ScanAlignDatumResult>)
        .params("body?: the scan to move (default: the selected or only one); planes: [{point: [x,y,z], normal?: [x,y,z]}, …] three datum planes, primary first: with `normal` the plane is exact, without it the plane is fitted to the face of the scan `point` is on (as scan.fit_plane does); inside?: [x,y,z] a point on the part's side of all three planes (default: the middle of the scan's box); tolerance?: length (how far from a fitted plane a point of the scan may lie to belong to its face; default by the scan's size): the first plane becomes Z = 0, the second (turned square to the first) X = 0 and the third Y = 0, the planes' corner the origin, the part on the inner side of each, so a part that sits in a box's corner stands in the positive corner; squareness is reported, not forced; kept as a Move of the scan, one undo step → body, planes [{point, normal, fitted, triangles?, area?, rms?, max?}] (before the move), origin, axes, angles [1-2, 1-3, 2-3 degrees], off_square (degrees), third_inside (false: the part lies at negative Y, the three planes in this order make a left-handed corner), moved, feature?, note?"),
];

/// The ways of aligning a scan, as `scan.align_scans` names them, and the command each runs.
pub const ALIGN_METHODS: [(&str, &str); 5] = [
    ("own_axes", "scan.quick_align"),
    ("to_scan", "scan.register"),
    ("all", "scan.align_all"),
    ("by_points", "scan.align_pairs"),
    ("to_model", "scan.align_to_model"),
];

/// Align: the way named by `method`, run with the other parameters.
fn align(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.align_scans";
    let names = ALIGN_METHODS.map(|(n, _)| n).join(", ");
    let method = str_(p, "method").ok_or_else(|| bad(cmd, format!("`method` must be one of {names}")))?;
    let (_, id) = ALIGN_METHODS.iter().find(|(n, _)| *n == method).ok_or_else(|| bad(cmd, format!("`method` must be one of {names}")))?;
    let mut rest = p.clone();
    if let Some(o) = rest.as_object_mut() {
        o.remove("method");
    }
    super::super::find_command(id).ok_or_else(|| EngineError::UnknownCommand((*id).into()))?.run_nested(s, &rest)
}

pub use solidcraft_scan::align::ByPairs;

/// What laying `from` onto `onto` pair by pair would do, for a dialog's preview.
pub fn pairs_preview(from: &[Vec3], onto: &[Vec3]) -> std::result::Result<ByPairs, String> {
    align::by_pairs(from, onto).map_err(|e| e.to_string())
}

fn reply<T: serde::Serialize>(r: T) -> Result<Value> {
    serde_json::to_value(r).map_err(|e| EngineError::Other(e.to_string()))
}

/// The scans of the design, in the order they were made.
fn scans(s: &Session) -> Vec<String> {
    s.model.state().bodies.iter().filter(|b| b.body.is_mesh()).map(|b| b.name.clone()).collect()
}

/// The bodies picked, in the order picked, each once.
fn selected(s: &Session) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in &s.selection {
        if let Sel::Body { name } | Sel::Face { body: name, .. } | Sel::Edge { body: name, .. } = x
            && !out.contains(name)
        {
            out.push(name.clone());
        }
    }
    out
}

/// A model's surface (a solid or surface body, meshed finely), or a scan's triangles.
fn surface_of(s: &Session, name: &str, cmd: &str) -> Result<Mesh> {
    let state = s.model.state();
    let body = state.body(name).ok_or_else(|| bad(cmd, format!("no body `{name}`")))?;
    if body.body.is_mesh() {
        return mesh(s, &json!({ "body": name }), cmd);
    }
    let surface =
        body.body.mesh(&solidcraft_kernel::MeshTolerance::chord(MODEL_CHORD)).map_err(|e| bad(cmd, format!("`{name}` could not be meshed: {e}")))?;
    Ok(Mesh::made(name.to_owned(), surface))
}

fn align_all(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.align_all";
    let all = scans(s);
    let bodies: Vec<String> = match p.get("bodies").filter(|v| !v.is_null()) {
        Some(_) => crate::params::string_list_or_default(p, "bodies"),
        None => {
            let picked: Vec<String> = selected(s).into_iter().filter(|n| all.contains(n)).collect();
            if picked.len() >= 2 { picked } else { all.clone() }
        }
    };
    if bodies.len() < 2 {
        return Err(bad(cmd, "align needs two passes or more: insert the other passes with Insert Mesh"));
    }
    for name in &bodies {
        if !all.contains(name) {
            return Err(bad(cmd, format!("`{name}` is not a scan")));
        }
    }
    let hold = crate::params::string_list_or_default(p, "hold");
    for name in &hold {
        if !bodies.contains(name) {
            return Err(bad(cmd, format!("`hold` names `{name}`, which is not among the passes")));
        }
    }
    let overlap = num(p, "overlap").unwrap_or(0.1);
    if !(0.02..=0.9).contains(&overlap) {
        return Err(bad(cmd, "`overlap` is a share from 0.02 to 0.9"));
    }
    let settings = AllSettings { search: bool_(p, "search").unwrap_or(true), least_overlap: overlap };
    let meshes: Vec<Mesh> = bodies.iter().map(|b| mesh(s, &json!({ "body": b }), cmd)).collect::<Result<_>>()?;
    let held: Vec<bool> = bodies.iter().map(|b| hold.contains(b)).collect();
    let passes: Vec<Scan> = meshes.iter().map(Mesh::scan).collect();
    let done = align::align_all(&passes, &held, &settings).map_err(|e| bad(cmd, e.to_string()))?;
    let held_now: Vec<bool> = if held.iter().any(|&h| h) { held } else { (0..bodies.len()).map(|i| i == 0).collect() };
    let mut out = Vec::with_capacity(bodies.len());
    for (i, m) in meshes.iter().enumerate() {
        let feature = if done.placed[i] && !held_now[i] { move_scan_individually(s, m, &done.moves[i])? } else { None };
        out.push(ScanAlignPass {
            body: m.body.clone(),
            held: held_now[i],
            placed: done.placed[i],
            moved: feature.is_some(),
            searched: done.searched[i].map(str::to_owned),
            feature,
        });
    }
    for link in done.links.iter().filter(|l| l.accepted && done.placed[l.a] && done.placed[l.b]) {
        let features = [link.a, link.b].iter().filter_map(|&i| out[i].feature.as_ref()).flat_map(move_features).collect();
        made_from::link_scans(s, &bodies[link.a], &bodies[link.b], features);
    }
    let links = done
        .links
        .iter()
        .map(|l| ScanAlignLink {
            a: bodies[l.a].clone(),
            b: bodies[l.b].clone(),
            overlap_before: l.overlap_before,
            overlap_after: l.overlap_after,
            rms_after: l.rms_after,
            accepted: l.accepted,
            note: l.note.clone(),
            disagreement: l.disagreement.map(|(mm, deg)| [mm, deg]),
        })
        .collect();
    if !done.placed.iter().all(|&x| x) {
        let left: Vec<&str> = bodies.iter().zip(&done.placed).filter(|(_, p)| !**p).map(|(b, _)| b.as_str()).collect();
        if left.len() == bodies.len() - 1 && out.iter().all(|o| !o.moved) {
            return Err(bad(
                cmd,
                format!("no pass could be laid on the others ({}): align one by points first, or lower `overlap`", left.join(", ")),
            ));
        }
    }
    reply(ScanAlignAllResult { passes: out, links, rounds: done.rounds, param_warnings: Vec::new() })
}

/// A list of points `key`.
fn points(p: &Value, key: &str, cmd: &str) -> Result<Vec<Vec3>> {
    p.get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| bad(cmd, format!("`{key}` must list points [[x, y, z], …]")))?
        .iter()
        .map(|v| crate::params::vec3(v).ok_or_else(|| bad(cmd, format!("a point of `{key}` must be [x, y, z]"))))
        .collect()
}

fn align_pairs(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.align_pairs";
    let (from, onto) = (points(p, "from", cmd)?, points(p, "onto", cmd)?);
    if from.len() != onto.len() {
        return Err(bad(cmd, format!("`from` has {} points and `onto` {}: give them in pairs", from.len(), onto.len())));
    }
    let scan = mesh(s, p, cmd)?;
    let to = str_(p, "to").filter(|t| !t.trim().is_empty()).map(str::to_owned);
    if to.as_deref() == Some(scan.body.as_str()) {
        return Err(bad(cmd, "a scan cannot be laid onto itself"));
    }
    let refine = bool_(p, "refine").unwrap_or(to.is_some());
    if refine && to.is_none() {
        return Err(bad(cmd, "`refine` needs `to`: the scan or model the points were picked on"));
    }
    let found = align::by_pairs(&from, &onto).map_err(|e| bad(cmd, e.to_string()))?;
    let mut moved = found.moved;
    let (mut refined_rms, mut matched) = (None, None);
    if let (true, Some(target)) = (refine, to.as_deref()) {
        let reference = surface_of(s, target, cmd)?;
        let placed: Vec<Vec3> = scan.positions.iter().map(|q| moved.apply(*q)).collect();
        // A finishing step: where the surfaces are too sparse to fit, the points' move stands.
        if let Ok(fit) = register::register(&Scan::new(&placed, &scan.triangles), &reference.scan(), &Settings { search: false, ignored: 0.3 }) {
            // Kept only when it brings the scan closer than the points alone laid it.
            if fit.rms_after <= fit.rms_before {
                moved = moved.then(&fit.moved);
                refined_rms = Some(fit.rms_after);
            } else {
                refined_rms = Some(fit.rms_before);
            }
            matched = Some(fit.matched);
        }
    }
    let feature = move_scan_individually(s, &scan, &moved)?;
    if let Some(target) = to.as_deref().filter(|name| s.model.state().body(name).is_some_and(|b| b.body.is_mesh())) {
        made_from::link_scans(s, &scan.body, target, feature.iter().flat_map(move_features).collect());
    }
    reply(ScanAlignPairsResult {
        body: scan.body.clone(),
        to,
        worst: found.worst(),
        residuals: found.residuals,
        rms: found.rms,
        refined_rms,
        matched,
        moved: feature.is_some(),
        feature,
        param_warnings: Vec::new(),
    })
}

/// Align to Datum Planes: the scan laid in the frame of three planes (see `metrology::datum`).
fn align_datum(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.align_datum";
    let given = p
        .get("planes")
        .and_then(Value::as_array)
        .filter(|a| a.len() == 3)
        .ok_or_else(|| bad(cmd, "`planes` must list three planes {point, normal?}, primary first"))?;
    let scan = placement_mesh(s, p, cmd)?;
    let tolerance =
        p.get("tolerance").filter(|v| !v.is_null()).map(|v| super::fit_tolerance(s, &json!({ "tolerance": v }), cmd)).transpose()?.flatten();
    let inside = match p.get("inside").filter(|v| !v.is_null()) {
        Some(v) => crate::params::vec3(v).filter(|q| q.is_finite()).ok_or_else(|| bad(cmd, "`inside` must be a point [x, y, z] of numbers"))?,
        None => scan.scan().bounds().map(|(lo, hi)| (lo + hi) * 0.5).ok_or_else(|| bad(cmd, "the scan has no points"))?,
    };
    let mut planes = Vec::with_capacity(3);
    let mut used = Vec::with_capacity(3);
    for (i, plane) in given.iter().enumerate() {
        let point = plane
            .get("point")
            .and_then(crate::params::vec3)
            .filter(|q| q.is_finite())
            .ok_or_else(|| bad(cmd, format!("plane {} needs a `point` [x, y, z]", i + 1)))?;
        match plane.get("normal").filter(|v| !v.is_null()) {
            Some(n) => {
                let normal = crate::params::vec3(n)
                    .filter(|q| q.is_finite() && q.len() > 0.0)
                    .ok_or_else(|| bad(cmd, format!("plane {}: `normal` must be a direction [x, y, z]", i + 1)))?;
                planes.push(metrology::DatumPlane { point, normal });
                used.push((false, None));
            }
            None => {
                let picked = str_(plane, "body").unwrap_or(&scan.body);
                let place = scan.placement.as_ref().filter(|p| !p.linked);
                let included =
                    place.map_or_else(|| super::placement_members(s, &scan.body).contains(picked), |p| p.bodies.iter().any(|b| b == picked));
                if !included {
                    return Err(bad(cmd, format!("plane {}: `{picked}` is outside the scan placement set", i + 1)));
                }
                let mut ask = json!({ "body": picked, "point": [point.x, point.y, point.z] });
                if let Some(t) = p.get("tolerance").filter(|v| !v.is_null()) {
                    ask["tolerance"] = t.clone();
                }
                let (_, fitted) = super::fitted_shape(s, &ask, cmd, solidcraft_scan::fit::Kind::Plane, tolerance)
                    .map_err(|e| bad(cmd, format!("plane {}: {e}", i + 1)))?;
                let solidcraft_scan::fit::Shape::Plane { normal, .. } = fitted.shape else {
                    return Err(bad(cmd, format!("plane {}: the face at the point is not flat", i + 1)));
                };
                planes.push(metrology::DatumPlane { point: fitted.middle, normal });
                used.push((true, Some((fitted.triangles.len(), fitted.area, fitted.rms, fitted.max))));
            }
        }
    }
    let [a, b, c]: [metrology::DatumPlane; 3] = planes.try_into().map_err(|_| bad(cmd, "`planes` must list three planes"))?;
    let found = metrology::datum(&[a, b, c], inside).map_err(|e| bad(cmd, e.to_string()))?;
    let xyz = |v: Vec3| [v.x, v.y, v.z];
    let planes_out: Vec<ScanDatumPlane> = [a, b, c]
        .iter()
        .zip(&found.normals)
        .zip(&used)
        .map(|((plane, normal), (fitted, stats))| ScanDatumPlane {
            point: xyz(plane.point),
            normal: xyz(*normal),
            fitted: *fitted,
            triangles: stats.map(|s| s.0),
            area: stats.map(|s| s.1),
            rms: stats.map(|s| s.2),
            max: stats.map(|s| s.3),
        })
        .collect();
    let feature = move_by(s, &scan, &found.moved)?;
    let note = if !found.third_inside {
        Some("the three planes in this order make a left-handed corner, so the part lies at negative Y: name them in another order (the second and third swapped) to have it at positive Y".to_owned())
    } else if found.off_square > 1.0 {
        Some(format!(
            "the planes are {:.1}° off square to each other: the frame follows the first plane exactly, the second to within that, and the third only for where the origin is",
            found.off_square
        ))
    } else {
        None
    };
    reply(ScanAlignDatumResult {
        body: scan.body.clone(),
        planes: planes_out,
        origin: xyz(found.origin),
        axes: found.axes.map(xyz),
        angles: found.angles,
        off_square: found.off_square,
        third_inside: found.third_inside,
        moved: feature.is_some(),
        feature,
        note,
        param_warnings: Vec::new(),
    })
}

/// The model a scan is laid on: `model`, else the selected solid or surface body, else the only one.
fn model_name(s: &Session, p: &Value, cmd: &str) -> Result<String> {
    let state = s.model.state();
    if let Some(name) = str_(p, "model").filter(|n| !n.trim().is_empty()) {
        let body = state.body(name).ok_or_else(|| bad(cmd, format!("no body `{name}`")))?;
        // A model that came as a mesh (the CAD saved as STL or PLY) is a model too: its corners lie
        // on faces drawn exactly flat, as a scan's never do (what Deviation tells them apart by).
        if body.body.is_mesh() {
            let drawn = super::with_shown(s, name, |p, t| solidcraft_scan::denoise::drawn_share(&solidcraft_scan::Scan::new(p, t))).unwrap_or(0.0);
            if drawn < super::DRAWN_CAD {
                return Err(bad(
                    cmd,
                    format!(
                        "`{name}` is a scan (none of it is drawn exactly flat, as a model saved as a mesh is): lay one scan on another with Align to Scan"
                    ),
                ));
            }
        }
        return Ok(name.to_owned());
    }
    let solid = |n: &str| state.body(n).is_some_and(|b| !b.body.is_mesh());
    let picked: Vec<String> = selected(s).into_iter().filter(|n| solid(n)).collect();
    if let [one] = picked.as_slice() {
        return Ok(one.clone());
    }
    let models: Vec<&str> = state.bodies.iter().filter(|b| !b.body.is_mesh()).map(|b| b.name.as_str()).collect();
    match models.as_slice() {
        [one] => Ok((*one).to_owned()),
        [] => Err(bad(cmd, "the design has no model to lay the scan on: import its CAD, or model it")),
        _ => Err(bad(cmd, "select the model (a solid or surface body) to lay the scan on")),
    }
}

fn align_to_model(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.align_to_model";
    let ignored = num(p, "ignored").unwrap_or(0.2);
    if !(0.0..=0.6).contains(&ignored) {
        return Err(bad(cmd, "`ignored` is a share from 0 to 0.6"));
    }
    let model = model_name(s, p, cmd)?;
    let scan = placement_mesh(s, p, cmd)?;
    if model == scan.body {
        return Err(bad(cmd, format!("`{model}` is the scan to move: name the model to lay it on with `model`")));
    }
    let members = scan.placement.as_ref().filter(|p| !p.linked);
    if members.map_or_else(|| super::placement_members(s, &scan.body).contains(&model), |p| p.bodies.contains(&model)) {
        return Err(bad(cmd, format!("`{model}` is in the scan set to move: name the reference with `model`")));
    }
    let reference = surface_of(s, &model, cmd)?;
    let settings = Settings { search: bool_(p, "search").unwrap_or(true), ignored };
    let found = register::register(&scan.scan(), &reference.scan(), &settings).map_err(|e| bad(cmd, e.to_string()))?;
    let feature = move_by(s, &scan, &found.moved)?;
    reply(ScanAlignModelResult {
        body: scan.body.clone(),
        model,
        moved: feature.is_some(),
        rms_before: found.rms_before,
        rms_after: found.rms_after,
        matched: found.matched,
        rms_matched: found.rms_matched,
        start: found.start.to_string(),
        converged: found.converged,
        note: found.note(),
        rival: found.rival,
        feature,
        param_warnings: Vec::new(),
    })
}

#[cfg(test)]
#[path = "scan_align_tests.rs"]
mod tests;

/// Combine Scans: Align All Scans (`body` held), then Remesh with the other passes fused in, as
/// one command and one undo step. A failure in either leaves the design as it was.
fn combine(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.combine";
    let all = scans(s);
    let picked: Vec<String> = selected(s).into_iter().filter(|n| all.contains(n)).collect();
    let base = match str_(p, "body").filter(|b| !b.trim().is_empty()) {
        Some(b) => b.to_owned(),
        None => picked.first().or(all.first()).cloned().ok_or_else(|| bad(cmd, "the design has no scan: insert the passes with Insert Mesh"))?,
    };
    if !all.contains(&base) {
        return Err(bad(cmd, format!("`{base}` is not a scan")));
    }
    let with: Vec<String> = match p.get("with").filter(|v| !v.is_null()) {
        Some(_) => crate::params::string_list_or_default(p, "with"),
        None if picked.len() >= 2 => picked.iter().filter(|n| **n != base).cloned().collect(),
        None => all.iter().filter(|n| **n != base).cloned().collect(),
    };
    if with.is_empty() {
        return Err(bad(cmd, "combining needs two scans or more: insert the other passes with Insert Mesh"));
    }
    for name in &with {
        if !all.contains(name) {
            return Err(bad(cmd, format!("`{name}` is not a scan")));
        }
        if *name == base {
            return Err(bad(cmd, "`with` names the scan itself"));
        }
    }
    let command = |id: &str| super::super::find_command(id).ok_or_else(|| EngineError::UnknownCommand(id.to_owned()));
    // The keys one step takes and the other does not are passed on only to the step that has them.
    let pass_on = |keys: &[&str], mut to: serde_json::Map<String, Value>| {
        for key in keys {
            if let Some(v) = p.get(*key).filter(|v| !v.is_null()) {
                to.insert((*key).to_owned(), v.clone());
            }
        }
        Value::Object(to)
    };
    let aligned = if bool_(p, "align").unwrap_or(true) {
        let bodies: Vec<String> = std::iter::once(base.clone()).chain(with.iter().cloned()).collect();
        let mut given = serde_json::Map::new();
        given.insert("bodies".into(), json!(bodies));
        given.insert("hold".into(), json!([base]));
        Some(command("scan.align_all")?.run_nested(s, &pass_on(&["search", "overlap"], given))?)
    } else {
        None
    };
    let mut given = serde_json::Map::new();
    given.insert("body".into(), json!(base));
    given.insert("with".into(), json!(with));
    let fused = command("scan.remesh")?.run_nested(s, &pass_on(&["cell", "sharp"], given))?;
    // The passes fused in are hidden, not deleted: left showing, they lay over the one scan made
    // of them, which then looked like the passes still apart.
    command("browser.visibility")?.run_nested(s, &json!({"visible": false, "items": with}))?;
    reply(ScanCombineResult { body: base, with, aligned, fused, param_warnings: Vec::new() })
}
