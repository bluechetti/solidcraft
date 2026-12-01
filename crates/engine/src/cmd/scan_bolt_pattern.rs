//! Bolt Pattern (`scan.bolt_pattern`): the holes of one size on a circle read off a scan, with
//! the circle's diameter and the bore at its middle. Changes nothing.

use serde_json::Value;
use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;
use solidcraft_scan::bolt_pattern::{self, Hole, Pattern};
use solidcraft_scan::fit::{Kind, Shape};
use solidcraft_scan::reconstruct::Axis;

use super::{CommandSpec, length, mesh};
use crate::params::bad;
use crate::schema::scan_bolt_pattern::{ScanBoltFace, ScanBoltHole, ScanBoltPatternParams, ScanBoltPatternResult};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session};

const CONTRACT: TypedContract<ScanBoltPatternParams> = TypedContract::new();

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new("scan.bolt_pattern", "Bolt Pattern", crate::checked!("scan.bolt_pattern", bolt_pattern))
    .icon("hole")
    .noundo()
    .read_only()
    .contract(&CONTRACT)
    .output(output_schema_for::<ScanBoltPatternResult>)
    .params("body?: mesh body (default: the selected or only one); point?: [x,y,z] on the flat face the holes are in (a wheel's mounting face, a flange's gasket face: the holes are looked for along its normal, and its flatness read) | direction?: X|Y|Z|[x,y,z] the way the holes run (default, with neither: X, Y and Z each tried, the most holes on a circle taken, so stand the scan square first with scan.quick_align or scan.stand_on_base); tolerance?: length (default the scan's, see scan.tolerance): the round holes through the scan seen that way, each read off cuts square to its own wall; the most of one size on one circle are the pattern. A hole not through the part, or hidden behind another part of it seen that way, is not found. Changes nothing → body, direction, count, pcd (the circle's diameter), middle, hole_diameter (mean), hole_diameter_least, hole_diameter_most, off_circle (mm), off_even (degrees), holes [{middle, axis, diameter, rms}], bore? {…}, bore_off?, others [{…}], face? {normal, rms, max}, tolerance")];

fn xyz(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn hole(h: &Hole) -> ScanBoltHole {
    ScanBoltHole { middle: xyz(h.middle), axis: xyz(h.axis), diameter: 2.0 * h.radius, rms: h.rms }
}

/// The direction `direction` names: a world axis by its letter, or a vector.
fn direction_of(v: &Value, cmd: &str) -> Result<Vec3> {
    let named = match v.as_str().map(str::to_ascii_uppercase).as_deref() {
        Some("X") => Some(Vec3::X),
        Some("Y") => Some(Vec3::Y),
        Some("Z") => Some(Vec3::Z),
        _ => crate::params::vec3(v).filter(|d| d.is_finite()).and_then(|d| d.normalized()),
    };
    named.ok_or_else(|| bad(cmd, "`direction` is X, Y, Z or a direction [x, y, z] that is not zero"))
}

fn bolt_pattern(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.bolt_pattern";
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    if given("point").is_some() && given("direction").is_some() {
        return Err(bad(cmd, "give `point` (on the face the holes are in) or `direction`, not both"));
    }
    let direction = given("direction").map(|v| direction_of(v, cmd)).transpose()?;
    let point = match given("point") {
        Some(v) => Some(crate::params::vec3(v).filter(|q| q.is_finite()).ok_or_else(|| bad(cmd, "`point` must be a point [x, y, z] of numbers"))?),
        None => None,
    };
    let on = mesh(s, p, cmd)?;
    let tolerance = match given("tolerance") {
        Some(_) => {
            let t = length(s, p, "tolerance", 0.0, cmd)?;
            if !(t.is_finite() && t > 0.0) {
                return Err(bad(cmd, "`tolerance` must be a length above 0"));
            }
            t
        }
        None => super::tolerance::of(s, &on.body),
    };
    let scan = on.scan();
    if scan.triangle_count() == 0 {
        return Err(bad(cmd, format!("`{}` has no triangles", on.body)));
    }
    let middle = scan.positions.iter().fold(Vec3::ZERO, |sum, q| sum + *q) / scan.positions.len().max(1) as f64;
    // The face a point was given on: its plane's normal is the way the holes run.
    let face = match point {
        Some(at) => {
            let seed = solidcraft_scan::base::nearest_triangle(&scan, at).ok_or_else(|| bad(cmd, "the scan has no triangles"))?;
            let fitted = solidcraft_scan::fit::fit(&scan, seed, Kind::Plane, Some(tolerance)).map_err(|e| {
                bad(cmd, format!("the scan at `point` is not a flat face ({e}): give a point on the flat face the holes are in, or `direction`"))
            })?;
            let Shape::Plane { normal, .. } = fitted.shape else {
                return Err(bad(cmd, "the scan at `point` is not a flat face: give a point on the flat face the holes are in, or `direction`"));
            };
            let normal = normal.normalized().ok_or_else(|| bad(cmd, "the face at `point` has no normal"))?;
            Some((normal, fitted.rms, fitted.max))
        }
        None => None,
    };
    let ways: Vec<Vec3> = match (direction, &face) {
        (Some(d), _) => vec![d],
        (None, Some((normal, ..))) => vec![*normal],
        (None, None) => vec![Vec3::X, Vec3::Y, Vec3::Z],
    };
    // The most holes on a circle; of as many, those lying closest to it.
    let found: Option<Pattern> = ways
        .iter()
        .filter_map(|&d| bolt_pattern::read(&scan, &Axis { point: middle, direction: d }, tolerance))
        .max_by(|a, b| a.holes.len().cmp(&b.holes.len()).then(b.off_circle.total_cmp(&a.off_circle)));
    let Some(found) = found else {
        let tried = if ways.len() > 1 { "X, Y or Z".to_owned() } else { format!("[{:.3}, {:.3}, {:.3}]", ways[0].x, ways[0].y, ways[0].z) };
        return Err(bad(
            cmd,
            format!(
                "no three round holes of one size on a circle are seen through the scan along {tried}: give `point` on the flat face the holes are in, or `direction`; a hole that does not go through the part is not seen (read it with scan.fit_cylinder at a point on its wall)"
            ),
        ));
    };
    let diameters: Vec<f64> = found.holes.iter().map(|h| 2.0 * h.radius).collect();
    let reply = ScanBoltPatternResult {
        body: on.body.clone(),
        direction: xyz(found.direction),
        count: found.holes.len(),
        pcd: found.diameter,
        middle: xyz(found.middle),
        hole_diameter: diameters.iter().sum::<f64>() / diameters.len().max(1) as f64,
        hole_diameter_least: diameters.iter().copied().fold(f64::INFINITY, f64::min),
        hole_diameter_most: diameters.iter().copied().fold(0.0, f64::max),
        off_circle: found.off_circle,
        off_even: found.off_even,
        holes: found.holes.iter().map(hole).collect(),
        bore: found.bore.as_ref().map(|(h, _)| hole(h)),
        bore_off: found.bore.as_ref().map(|(_, off)| *off),
        others: found.others.iter().map(hole).collect(),
        face: face.map(|(normal, rms, max)| ScanBoltFace { normal: xyz(normal), rms, max }),
        tolerance,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}
