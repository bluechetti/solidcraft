//! Mating Faces (`scan.mating`): the faces a scanned part mates by, read off the scan: its large
//! flat faces Find All read as planes with round holes in them, each hole sized off its own wall,
//! holes drilled alike snapped to one size, and the pattern they make where one fits. Measured,
//! not modelled: what a person checks the part's fitment against. Changes nothing.

use cad_values::Vec3;
use serde_json::Value;

use super::{CommandSpec, length};
use crate::params::bad;
use crate::schema::scan_mating::{ScanMatingFace, ScanMatingHole, ScanMatingParams, ScanMatingPattern, ScanMatingResult, ScanMatingSize};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session};

const CONTRACT: TypedContract<ScanMatingParams> = TypedContract::new();

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new("scan.mating", "Mating Faces", crate::checked!("scan.mating", mating))
    .icon("hole")
    .noundo()
    .read_only()
    .contract(&CONTRACT)
    .output(output_schema_for::<ScanMatingResult>)
    .params("body?: mesh body (default: the selected or only one); tolerance?: length (default Find All's): the faces the part mates by, read off the scan (Find All runs first when it has not): its largest flat faces (planes holding a hundredth of the scan or more, six at most) with round holes in them. A face's holes are those seen through the part along its normal, near the face or through it all, and the openings in the face itself, so a blind hole is found too; each is read off cuts square to its own wall, below a chamfer or spot face at its mouth. Holes drilled alike are snapped to one size, their mean, when they read within 4 % of it and a tolerance; each hole's own diameter and deviation are said. Changes nothing → body, faces [{shape, point, normal, area, flatness, hole_count, holes [{middle (on the face), axis, diameter (its size), own_diameter, deviation, rms}], sizes [{diameter, count, most_deviation}], pattern? {count, pcd, middle, off_circle}}], tolerance")];

fn xyz(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn mating(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.mating";
    let found = super::reconstruct::shapes(s, p, cmd, false)?;
    let tolerance = match p.get("tolerance").filter(|v| !v.is_null()) {
        Some(_) => {
            let t = length(s, p, "tolerance", 0.0, cmd)?;
            if !(t.is_finite() && t > 0.0) {
                return Err(bad(cmd, "`tolerance` must be a length above 0"));
            }
            t
        }
        None => found.outcome.tolerance,
    };
    let faces = super::with_shown(s, &found.scan, |positions, triangles| {
        solidcraft_scan::mating::read(&solidcraft_scan::Scan::new(positions, triangles), &found.outcome, tolerance)
    })
    .ok_or_else(|| bad(cmd, format!("`{}` is not a scan", found.scan)))?;
    let faces = faces
        .into_iter()
        .map(|f| {
            let size_of: Vec<f64> =
                (0..f.holes.len()).map(|k| f.sizes.iter().find(|z| z.members.contains(&k)).map_or(f.holes[k].radius, |z| z.radius)).collect();
            ScanMatingFace {
                shape: f.segment,
                point: xyz(f.point),
                normal: xyz(f.normal),
                area: f.area,
                flatness: f.rms,
                hole_count: f.holes.len(),
                holes: f
                    .holes
                    .iter()
                    .zip(&size_of)
                    .map(|(h, size)| ScanMatingHole {
                        middle: xyz(h.middle),
                        axis: xyz(h.axis),
                        diameter: 2.0 * size,
                        own_diameter: 2.0 * h.radius,
                        deviation: 2.0 * (h.radius - size),
                        rms: h.rms,
                    })
                    .collect(),
                sizes: f
                    .sizes
                    .iter()
                    .map(|z| ScanMatingSize {
                        diameter: 2.0 * z.radius,
                        count: z.members.len(),
                        most_deviation: z.members.iter().map(|&k| 2.0 * (f.holes[k].radius - z.radius).abs()).fold(0.0, f64::max),
                    })
                    .collect(),
                pattern: f.pattern.as_ref().map(|pt| ScanMatingPattern {
                    count: pt.holes.len(),
                    pcd: pt.diameter,
                    middle: xyz(pt.middle),
                    off_circle: pt.off_circle,
                }),
            }
        })
        .collect();
    serde_json::to_value(ScanMatingResult { body: found.scan.clone(), faces, tolerance, param_warnings: Vec::new() })
        .map_err(|e| EngineError::Other(e.to_string()))
}
