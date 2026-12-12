//! Fit Patches (`scan.fit_patches`, #8615), after SurfaceCraft's grid, block and quad layouts: a
//! region of the scan (what is selected, the piece clicked, or as far as a radius round the
//! click) fitted with a bicubic surface placed by the region's own flattening, so a region that
//! curves round fits too; in blocks, cut exactly into rows and columns of faces sewn into one
//! body; or as a quad whose edges follow the region's edge. The surface is kept as STEP in a
//! Scan Surface feature, so a design opens anywhere.

use serde_json::{Value, json};
use cad_values::Vec3;
use solidcraft_geom::prelude::*;
use solidcraft_scan::patches::{self, Layout, Patches};

use super::{CommandSpec, mesh};
use crate::params::{bad, num, str_};
use crate::schema::scan_patches::{ScanPatchesParams, ScanPatchesResult};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session};

const PATCHES_CONTRACT: TypedContract<ScanPatchesParams> = TypedContract::new();

// No ribbon place of its own: a Layout of Fit Surface (patches in a grid, blocks or a quad), found
// by name in command search (the surface tools as two entries, the user's choice 2026-12-11).
pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new("scan.fit_patches", "Fit Patches", crate::checked!("scan.fit_patches", fit_patches))
    .icon("scan_fit_patches")
    .contract(&PATCHES_CONTRACT)
    .output(output_schema_for::<ScanPatchesResult>)
    .params("body?: the scan (default: what is selected on a scan, else the picked or only one); the region: triangles?: [indices] | saved?: a kept selection (Keep Selection) | point?: [x,y,z] (the piece there; on a piece that wraps round, a closed part, the side of it facing the click) with radius?: length, or grow?: true | degrees (the face there, as far as it faces within 30° or that angle of the way it faces at the point) (default: what is selected, else the point picked); layout?: grid (default: one patch over the region's flattened box) | blocks (that patch cut exactly into `rows` × `columns` faces, sewn into one body) | quads (one patch whose edges follow the region's edge, its corners where the region's are); controls?: 4–30 or [u, v] (default 10: control points each way over the whole); tolerance?: length (with no `controls`: as many control points, 6 to 100, as bring the fit within half of it, or as close as one surface comes; a whole panel's skin takes 40 or more each way and a minute or two); rows?, columns?: blocks (default 2 × 2); smoothing?: 0–1 (default 0.1); trim?: bool (default true: where the surface's corners hang past the region, it is trimmed to the region's outline; false keeps it whole, warned): fitted in all three directions to the region's points, each starting on the base surface the region fits best (its plane, a cylinder round it, or its flattening, so a region that curves round fits too) and moved to its foot on the surface between rounds; kept as a surface body `Patches1`, … (one undo step); a surface that folds, pinches or passes through itself is kept and said so (warning), and blocks that cannot be sewn because of it are refused → body, surface, layout, patches, rows, columns, controls, rms, max, points, within (the share of the points within `within_tolerance` of the surface: the tolerance given, else the scan's), within_tolerance, short? (said under 95 %: how to bring it closer), folds, pinches, crossings, warning?, trimmed?, feature")];

fn reply<T: serde::Serialize>(r: T) -> Result<Value> {
    serde_json::to_value(r).map_err(|e| EngineError::Other(e.to_string()))
}

/// What `p` would fit: the scan, the layout and controls, and the patches.
pub fn fitted(s: &Session, p: &Value, cmd: &str) -> Result<(String, Layout, [usize; 2], Patches)> {
    let body = super::flatten::region_scan(s, p);
    let on = mesh(s, &json!({ "body": body }), cmd)?;
    let region = super::flatten::region(s, p, &on, cmd)?;
    let whole = |key: &str, low: u64, high: u64, default: u64| -> Result<usize> {
        match p.get(key).filter(|v| !v.is_null()) {
            None => Ok(default as usize),
            Some(v) => v
                .as_u64()
                .filter(|n| (low..=high).contains(n))
                .map(|n| n as usize)
                .ok_or_else(|| bad(cmd, format!("`{key}` must be a whole number from {low} to {high}"))),
        }
    };
    let layout = match str_(p, "layout").unwrap_or("grid") {
        "grid" => Layout::Grid,
        "blocks" => Layout::Blocks { rows: whole("rows", 1, 8, 2)?, columns: whole("columns", 1, 8, 2)? },
        "quads" => Layout::Quads,
        other => return Err(bad(cmd, format!("`layout` is grid, blocks or quads, not `{other}`"))),
    };
    // No control points asked, with a tolerance: as many as bring the fit within half of it.
    let tolerance = match crate::params::expr(p, "tolerance") {
        Some(e) if p.get("controls").is_none_or(Value::is_null) => {
            let t = s.doc.eval(&e, solidcraft_doc::expr::Kind::Length).map_err(|e| bad(cmd, format!("tolerance: {e}")))?;
            if !(t.is_finite() && t > 0.0) {
                return Err(bad(cmd, "`tolerance` must be a length above 0"));
            }
            Some(t)
        }
        _ => None,
    };
    let controls = match p.get("controls").filter(|v| !v.is_null()) {
        None => [10, 10],
        Some(Value::Array(a)) if a.len() == 2 => {
            let one = |v: &Value| v.as_u64().filter(|n| (4..=30).contains(n)).map(|n| n as usize);
            match (one(&a[0]), one(&a[1])) {
                (Some(u), Some(v)) => [u, v],
                _ => return Err(bad(cmd, "`controls` must be 4 to 30, or [u, v] of them")),
            }
        }
        Some(v) => {
            let n = v.as_u64().filter(|n| (4..=30).contains(n)).ok_or_else(|| bad(cmd, "`controls` must be 4 to 30, or [u, v] of them"))? as usize;
            [n, n]
        }
    };
    let smoothing = num(p, "smoothing").unwrap_or(0.1);
    if !(0.0..=1.0).contains(&smoothing) {
        return Err(bad(cmd, "`smoothing` is 0 to 1"));
    }
    let (found, controls) = match tolerance {
        Some(t) => patches::fit_close(&on.scan(), &region, layout, smoothing, t / 2.0).map(|(found, n)| (found, [n, n])),
        None => patches::fit(&on.scan(), &region, layout, controls, smoothing).map(|found| (found, controls)),
    }
    .map_err(|e| bad(cmd, e.to_string()))?;
    Ok((on.body, layout, controls, found))
}

/// Under this share of the region's points within the tolerance, the reply says how to
/// bring the surface closer.
const SHORT_OF: f64 = 0.95;

/// The most triangles a recipe keeps as its region: a part selected on a scan is kept as its
/// triangle numbers, which a vast part would make a vast design file.
const MOST_RECIPE_TRIANGLES: usize = 200_000;

/// The parameters a Scan Surface's recipe keeps to fit the same region again: the click's point (and
/// radius) as given, else the region's triangles (what was selected, or given) with how many the
/// scan had, so a scan since cleaned or split, whose triangles are numbered differently, is
/// noticed; else the point picked. `None` where the region cannot be kept (a vast selection).
fn recipe_params(s: &Session, p: &Value, body: &str) -> Option<Value> {
    let mut params = p.clone();
    params["body"] = json!(body);
    let has = |key: &str| p.get(key).is_some_and(|v| !v.is_null());
    if has("point") {
        return Some(params);
    }
    let total = s.model.state().body(body).and_then(|b| b.body.triangle_mesh()).map(|(_, t)| t.len())?;
    let list: Vec<usize> = if has("triangles") {
        p["triangles"].as_array()?.iter().filter_map(|v| v.as_u64().map(|t| t as usize)).collect()
    } else if has("saved") {
        // A kept selection may be deleted or kept again: the recipe keeps its triangles.
        let name = str_(p, "saved")?;
        let kept = s.doc.scan_selections.iter().find(|k| k.name == name && k.body == body)?;
        params.as_object_mut()?.remove("saved");
        kept.flags().iter().enumerate().filter(|(_, on)| **on).map(|(t, _)| t).collect()
    } else if let Some(sel) = super::select::selected(s).filter(|k| k.scan == body && k.count > 0) {
        sel.selected.iter().enumerate().filter(|(_, on)| **on).map(|(t, _)| t).collect()
    } else {
        let at = super::flatten::picked_on(s, body)?;
        params["point"] = json!([at.x, at.y, at.z]);
        return Some(params);
    };
    if list.len() > MOST_RECIPE_TRIANGLES {
        return None;
    }
    params["triangles"] = json!(list);
    params["of_triangles"] = json!(total);
    Some(params)
}

/// Places each way a patch is looked at for [`surface_off`].
const OFF_PLACES: usize = 32;

/// How far the surfaces lie from the scan at worst, and the diagonal of the box round them: each
/// looked at on an even grid of places, edges and corners too, each to the scan's nearest place.
/// Unlike Free Form's `worst_off`, a place whose nearest scan lies to its side counts too: past
/// the region's edge that is the patch hanging off the scan, which is what this is for.
fn surface_off(on: &solidcraft_scan::curve::Projector, surfaces: &[solidcraft_geom::bspline::NurbsSurface]) -> (f64, f64) {
    let mut worst = 0.0_f64;
    let (mut lo, mut hi) =
        (Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY), Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY));
    for surface in surfaces {
        let [[u0, u1], [v0, v1]] = surface.domain();
        for j in 0..=OFF_PLACES {
            for i in 0..=OFF_PLACES {
                let (a, b) = (i as f64 / OFF_PLACES as f64, j as f64 / OFF_PLACES as f64);
                let Ok(q) = surface.eval(u0 + a * (u1 - u0), v0 + b * (v1 - v0)) else { continue };
                lo = lo.min(q);
                hi = hi.max(q);
                if let Some((_, d)) = on.nearest(q).filter(|(_, d)| d.is_finite()) {
                    worst = worst.max(d);
                }
            }
        }
    }
    (worst, if lo.x <= hi.x { (hi - lo).len() } else { 0.0 })
}

/// A surface reaching past the scan farther than this many times the fit's own largest distance,
/// [`OFF_LEAST`] mm and [`OFF_SHARE`] of its size is said to: a grid patch's corners a few
/// millimetres off a 600 mm roof are the patch's way, 80 mm off a trunk lid are a wrong surface.
const OFF_TIMES: f64 = 4.0;
const OFF_LEAST: f64 = 2.0;
const OFF_SHARE: f64 = 0.02;

fn fit_patches(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.fit_patches";
    let (body, layout, controls, found) = fitted(s, p, cmd)?;
    let (worst_off, size) = super::curve::projector(s, Some(&body), cmd).map(|(_, on)| surface_off(&on, &found.surfaces)).unwrap_or((0.0, 0.0));
    let hangs = worst_off > (OFF_TIMES * found.max).max(OFF_LEAST).max(OFF_SHARE * size);
    let trim = crate::params::bool_(p, "trim").unwrap_or(true) && hangs;
    let overhang = (hangs && !trim).then(|| {
        format!(
            "the surface reaches up to {worst_off:.1} mm from the scan, though the scan's points lie within {:.2} mm of it: a grid patch spans the region's flattened box, and here its corners hang past the region; use layout quads, or fit a region shaped more like a rectangle",
            found.max
        )
    });
    // The recipe keeps how the region was chosen (a click, or the triangles selected), so
    // `scan.refit` can fit it again.
    let recipe = recipe_params(s, p, &body).map(|params| super::refit::recipe(&body, "scan.fit_patches", params, &found.surfaces));
    let (surface, feature) = if let [one] = found.surfaces.as_slice() {
        super::surface::keep_surface(s, one, "Patches", "Fit Patches", "patches", recipe, cmd)?
    } else {
        // The blocks sewn into one body along the cuts they share.
        let sheets = found
            .surfaces
            .iter()
            .map(|f| {
                solidcraft_kernel::nurbs_sheet(f).map_err(|e| super::refusal::refused(cmd, "a patch could not be made into a face", &e.to_string()))
            })
            .collect::<Result<Vec<_>>>()?;
        let refs: Vec<&_> = sheets.iter().collect();
        // A surface that folds over itself has blocks whose sides do not meet where their
        // neighbours' do: said so, rather than in the kernel's words.
        let sewn = solidcraft_kernel::stitch(&refs, 0.0).map_err(|e| {
            if found.trouble.iter().sum::<usize>() > 0 {
                bad(
                    cmd,
                    format!(
                        "the blocks could not be sewn into one body: the surface folds over itself ({}), so the blocks' sides do not meet; take a smaller region (more control points do not stop it folding)",
                        super::surface::trouble_text(found.trouble)
                    ),
                )
            } else {
                super::refusal::refused(cmd, "the blocks could not be sewn", &e.to_string())
            }
        })?;
        let step = solidcraft_kernel::step_export(&[&sewn], "SolidCraft")
            .map_err(|e| super::refusal::refused(cmd, "the patches could not be kept", &e.to_string()))?;
        let taken: Vec<String> = s.model.state().bodies.iter().map(|b| b.name.clone()).collect();
        let name = (1..).map(|i| format!("Patches{i}")).find(|n| !taken.contains(n)).unwrap_or_else(|| "Patches".into());
        let kind = solidcraft_doc::FeatureKind::ScanSurface { file: "patches".into(), step: step.into(), recipe };
        let reply = super::super::features::add_feature(s, &json!({ "body_name": name, "name": "Fit Patches" }), kind)?;
        (name, reply)
    };
    // Hanging past the region: trimmed to its outline, the piece at the region's middle kept.
    let (trimmed, untrimmed) = if trim {
        let on = mesh(s, &json!({ "body": body }), cmd)?;
        let region = super::flatten::region(s, p, &on, cmd)?;
        let scan = on.scan();
        let mids: Vec<Vec3> = region.iter().filter_map(|&t| scan.corners(t)).map(|[a, b, c]| (a + b + c) / 3.0).collect();
        let middle = mids.iter().fold(Vec3::ZERO, |s, m| s + *m) / mids.len().max(1) as f64;
        let inside = mids.iter().copied().min_by(|a, b| a.dist(middle).total_cmp(&b.dist(middle))).unwrap_or(middle);
        let keep = found
            .surfaces
            .iter()
            .filter_map(|f| solidcraft_scan::surface_edit::foot(f, inside))
            .min_by(|a, b| a.point.dist(inside).total_cmp(&b.point.dist(inside)))
            .map_or(inside, |f| f.point);
        let within = (2.0 * found.max).max(solidcraft_scan::fit::tolerance(scan.extent()));
        let done = super::trimmed_to_region(s, &on, &region, &surface, keep, within, "Fit Patches Outline", cmd)?;
        (done.reply, done.warning)
    } else {
        (None, None)
    };
    let overhang = match (overhang, untrimmed) {
        (Some(a), Some(b)) => Some(format!("{a}; {b}")),
        (a, b) => a.or(b),
    };
    // How much of the region the surface holds: by the tolerance asked for, else the scan's own.
    // Short of it with nothing else wrong, the surface needs more control points than it was
    // given, or the region is more than one surface can hold.
    let asked = crate::params::expr(p, "tolerance")
        .and_then(|e| s.doc.eval(&e, solidcraft_doc::expr::Kind::Length).ok())
        .filter(|t| t.is_finite() && *t > 0.0);
    let within_tolerance = asked.unwrap_or_else(|| super::tolerance::of(s, &body));
    let within = found.within(within_tolerance);
    let short = (within < SHORT_OF && found.trouble == [0, 0, 0]).then(|| {
        let most = asked.is_some() && p.get("controls").is_none_or(Value::is_null);
        format!(
            "{:.0}% of the region's points lie within {within_tolerance} mm of the surface, the farthest {:.2} mm off, with {} by {} control points: {}",
            100.0 * within,
            found.max,
            controls[0],
            controls[1],
            if most {
                "one surface holds this region no closer; take a region that is one smooth face (`grow` with fewer degrees stops sooner where the scan turns away), or fit it in parts"
            } else {
                "give `tolerance` (and no `controls`) for as many control points as it takes, up to 100 each way, or take a region that is one surface (`grow` stops where the scan turns away)"
            }
        )
    });
    reply(ScanPatchesResult {
        body,
        surface,
        layout: match layout {
            Layout::Grid => "grid",
            Layout::Blocks { .. } => "blocks",
            Layout::Quads => "quads",
        }
        .into(),
        patches: found.surfaces.len(),
        rows: found.rows,
        columns: found.columns,
        controls,
        rms: found.rms,
        max: found.max,
        points: found.points,
        within,
        within_tolerance,
        short,
        folds: found.trouble[0],
        pinches: found.trouble[1],
        crossings: found.trouble[2],
        worst_off,
        warning: match (super::surface::fold_warning(found.trouble), overhang) {
            (Some(a), Some(b)) => Some(format!("{a}; {b}")),
            (a, b) => a.or(b),
        },
        trimmed,
        feature,
        param_warnings: Vec::new(),
    })
}

#[cfg(test)]
#[path = "scan_patches_tests.rs"]
mod tests;
