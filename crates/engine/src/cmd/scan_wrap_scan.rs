//! Auto Surface (`scan.wrap_scan`): a whole scan wrapped in one network of patches fitted to it by
//! least squares (`solidcraft_scan::wrap_scan`), for parts no exact face describes. The patches are
//! sewn into one body (a solid when the scan is closed) and kept as STEP in a Scan Surface feature,
//! so the design opens anywhere. Design: `designs/A1-wrap-and-hybrid.md` in the scan handoff.

use serde_json::{Value, json};
use solidcraft_scan::handles;
use solidcraft_scan::wrap_planes;
use solidcraft_scan::wrap_scan::{self, Settings};

use super::{CommandSpec, mesh};
use crate::params::bad;
use crate::schema::scan_wrap_scan::{ScanWrapScanChecks, ScanWrapScanGoal, ScanWrapScanParams, ScanWrapScanResult};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session};

const WRAP_CONTRACT: TypedContract<ScanWrapScanParams> = TypedContract::new();

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new("scan.wrap_scan", "Auto Surface", crate::checked!("scan.wrap_scan", wrap_scan))
    .at("SCAN", "FREEFORM")
    .icon("scan_free_form")
    .contract(&WRAP_CONTRACT)
    .output(output_schema_for::<ScanWrapScanResult>)
    .params("body?: the scan (default: what is selected on a scan, else the only one); tolerance?: length (default the scan's, see scan.tolerance: how far the patches may lie from the scan; the verdict reads the scan's whatever is given); max_patches?: 300–60000 (default 12000, or 60000 where the tolerance asks for far more than any wrap may have; a scan that needs more is wrapped with this many, short of the tolerance, its holes smaller than the patches closed first); planes?: bool (default true: where Find All reads a plane over half a percent of the scan, fitting as well as the scan's noise lets a plane, one plane face in place of the patches there, bounded by the sides of the patches round it); close_tunnels?: bool (default true: the scan's small tunnels and bridges, a scanner's through thin walls, closed on the copy wrapped); tunnel_size?: length (default 12 median edges: the widest patch a tunnel is closed in); again?: bool (default false: a scan wrapped before has its wrap replaced by this one, in the same feature and under the same name, `replaced` in the reply; true keeps the earlier wrap and adds another): the whole scan reduced as far as the tolerance allows (checked both ways, detail kept where it misses), three patches laid on each triangle left (four on two laid as one quad), each side and each patch fitted to the scan by least squares (so noise averages out), sewn into one body: a solid when the scan is closed, else a surface; refused when that body cannot be drawn (faces too thin for the tessellator, as across a CAD export's long rounded edges: Reconstruct is for those); kept as a surface body `Wrap1`, … (one undo step); position only across the patches' sides (G0) → body, surface, solid, patches, coarse_triangles, plane_faces, tunnels_closed, tunnel_parts, holes_closed (a capped wrap's: holes smaller than its patches, closed before the scan is reduced so the patches need not go round them), rounds, goal {share, reached} (the wrap's own aim, one way: that share of the scan within the tolerance of the patches; whether the model is done is the verdict's), capped, within, p99, max (the scan's points to the patches), tolerance, scan_tolerance, patches_wanted?, warning?, verdict, feature, checks {validity: pass|fail|unknown (the kernel's full check of the body kept), validity_detail?, self_intersection: unknown (nothing checks whether patches pass through each other)}")];

/// A plane, in place of the patches on it, needs this share of the scan's area (Find All's
/// smaller planes are a few patches' worth: no face worth having).
const PLANE_SHARE: f64 = 0.005;
/// And it must be as flat as the scan's noise lets a plane be: its fit within this many times the
/// noise Find All read (or this share of the tolerance on a mesh with none). A machined face fits
/// so; a curved patch Find All reads as a plane only within the tolerance, snapped flat, would
/// crease the surface round it for nothing (and slow its meshing a hundredfold).
const PLANE_NOISE: f64 = 2.0;
const PLANE_FLOOR: f64 = 0.01;

/// A patch's 4 × 4 control points, u fastest.
fn net_of(f: &solidcraft_geom::bspline::NurbsSurface) -> [cad_values::Vec3; 16] {
    let pts = solidcraft_scan::surface_edit::points(f);
    std::array::from_fn(|k| pts.get(k).copied().unwrap_or(cad_values::Vec3::ZERO))
}

/// A plane face: its loops of the cubic sides the patches round it share.
fn plane_face(f: &wrap_planes::PlaneFace) -> solidcraft_kernel::FaceSpec {
    let chain = |s: &[cad_values::Vec3; 4]| solidcraft_kernel::EdgeSpec::Chain { degree: 3, ctrl: s.to_vec().into() };
    solidcraft_kernel::FaceSpec {
        loops: f.loops.iter().map(|l| l.iter().map(chain).collect()).collect(),
        surface: solidcraft_kernel::SurfSpec::Plane,
        probe: None,
    }
}

/// A patch as a face to sew: its bicubic net and its four sides (cubic chains, counter-clockwise
/// about its natural normal), which neighbouring patches share exactly.
fn patch_face(net: &[cad_values::Vec3; 16]) -> solidcraft_kernel::FaceSpec {
    let net = *net;
    let side = |idx: [usize; 4]| solidcraft_kernel::EdgeSpec::Chain { degree: 3, ctrl: idx.iter().map(|&i| net[i]).collect::<Vec<_>>().into() };
    solidcraft_kernel::FaceSpec {
        loops: vec![vec![side([0, 1, 2, 3]), side([3, 7, 11, 15]), side([15, 14, 13, 12]), side([12, 8, 4, 0])]],
        surface: solidcraft_kernel::SurfSpec::Bicubic { net: Box::new(net) },
        probe: None,
    }
}

/// [`EngineError::Cancelled`] once the watch over this command (the app's Cancel,
/// `control.cancel`) asks it to stop: asked between its steps, as the wrap asks it inside its own.
fn go_on(cmd: &str) -> Result<()> {
    if solidcraft_kernel::watch::cancelled() { Err(EngineError::Cancelled(cmd.to_owned())) } else { Ok(()) }
}

/// Most patches allowed, and the fewest a cap may ask for.
const MOST_PATCHES: u64 = 60_000;
const FEWEST_PATCHES: u64 = 300;

fn wrap_scan(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.wrap_scan";
    let on = mesh(s, p, cmd)?;
    // One tolerance for the scan: the one every check reads it against (scan.tolerance), unless
    // the wrap is asked for another.
    let scan_tolerance = crate::cmd::scan::tolerance::of(s, &on.body);
    let tolerance = match crate::params::expr(p, "tolerance") {
        Some(e) => s.doc.eval(&e, solidcraft_doc::expr::Kind::Length).map_err(|e| bad(cmd, format!("tolerance: {e}")))?,
        None => scan_tolerance,
    };
    if !(tolerance.is_finite() && tolerance > 0.0) {
        return Err(bad(cmd, "`tolerance` must be a length above 0"));
    }
    let max_patches = match p.get("max_patches").filter(|v| !v.is_null()) {
        None => 12_000,
        Some(v) => v
            .as_u64()
            .filter(|n| (FEWEST_PATCHES..=MOST_PATCHES).contains(n))
            .ok_or_else(|| bad(cmd, format!("`max_patches` must be a whole number from {FEWEST_PATCHES} to {MOST_PATCHES}")))?
            as usize,
    };
    let settings = Settings { tolerance, max_patches, ..Settings::default() };
    // A tolerance far out of any wrap's reach is wrapped with the most patches a wrap may have,
    // unless a number was asked for: fewer only hold less of the scan (the own scan: 17 % of it
    // at 12,000, 70 % at 30,000, 91 % at 60,000).
    let asked_patches = p.get("max_patches").is_some_and(|v| !v.is_null());
    let out_of_reach = if asked_patches { settings } else { Settings { max_patches: MOST_PATCHES as usize, ..settings } };
    let with_planes =
        p.get("planes").filter(|v| !v.is_null()).map_or(Ok(true), |v| v.as_bool().ok_or_else(|| bad(cmd, "`planes` must be true or false")))?;
    let scan = on.scan();
    // Find All's planes: the scan is snapped onto them, so the patches laid there lie on them.
    let plane_regions = |outcome: &solidcraft_scan::segment::Outcome| -> Vec<wrap_planes::PlaneRegion> {
        let total: f64 = outcome.segments.iter().map(|g| g.area).sum();
        let flat = (PLANE_NOISE * outcome.noise).max(PLANE_FLOOR * tolerance);
        outcome
            .segments
            .iter()
            .filter(|g| g.area >= PLANE_SHARE * total && g.rms <= flat)
            .filter_map(|g| match g.shape.as_ref() {
                Some(solidcraft_scan::fit::Shape::Plane { point, normal }) => {
                    Some(wrap_planes::PlaneRegion { point: *point, normal: *normal, triangles: g.triangles.clone() })
                }
                _ => None,
            })
            .collect()
    };
    // The scan's small tunnels closed (on the copy wrapped): they would keep the coarse mesh at full
    // resolution round them.
    let again =
        p.get("again").filter(|v| !v.is_null()).map_or(Ok(false), |v| v.as_bool().ok_or_else(|| bad(cmd, "`again` must be true or false")))?;
    let close_tunnels = p
        .get("close_tunnels")
        .filter(|v| !v.is_null())
        .map_or(Ok(true), |v| v.as_bool().ok_or_else(|| bad(cmd, "`close_tunnels` must be true or false")))?;
    let tunnel_size = match crate::params::expr(p, "tunnel_size") {
        Some(e) => {
            let v = s.doc.eval(&e, solidcraft_doc::expr::Kind::Length).map_err(|e| bad(cmd, format!("tunnel_size: {e}")))?;
            if !(v.is_finite() && v > 0.0) {
                return Err(bad(cmd, "`tunnel_size` must be a length above 0"));
            }
            v
        }
        None => handles::DEFAULT_SIZE_EDGES * handles::median_edge(scan.positions, scan.triangles),
    };
    // The scales the tunnels are looked for at are counted in the scan's own edges, whichever of it
    // or its reduction they are closed on.
    let edge = Some(handles::median_edge(scan.positions, scan.triangles));
    let close = |of: &solidcraft_scan::Scan| {
        if close_tunnels {
            solidcraft_scan::progress::stage("Auto Surface: closing the scan's small tunnels", 0, 1);
            handles::close(of, &handles::Settings { max_size: tunnel_size, tolerance, edge })
        } else {
            None
        }
    };
    let unwrapped = |e| match e {
        wrap_scan::WrapError::Cancelled => EngineError::Cancelled(cmd.to_owned()),
        e => bad(cmd, format!("the scan could not be wrapped: {e}")),
    };
    let mut regions: Vec<wrap_planes::PlaneRegion> = Vec::new();
    let mut closed = None;
    let mut wrapped = None;
    // A scan whose tolerance is far out of a wrap's reach (its patches bound it, tens of times
    // looser than asked) is wrapped from a reduction within the tolerance: its planes are found
    // and its tunnels closed on that, and its patches fitted to the scan itself. On a 4 m scan of
    // 8,000,000 triangles Find All (90 s to find no plane), the tunnels (66 s) and the coarse mesh
    // no longer work through every triangle to lay 30,000 patches. Where Find All's shapes are
    // known already, they are the scan's own and are used as they are.
    let known = if with_planes { super::reconstruct::shapes_known(s, &on.body) } else { None };
    let thin = if known.is_none() {
        solidcraft_scan::progress::stage("Auto Surface: whether the scan is first thinned", 0, 1);
        wrap_scan::thinned(&scan, &settings)
    } else {
        None
    };
    go_on(cmd)?;
    if let Some(thin) = thin {
        let found = if with_planes {
            plane_regions(&super::reconstruct::shapes_on(s, &on.body, &solidcraft_scan::Scan::new(&thin.positions, &thin.triangles), cmd)?)
        } else {
            Vec::new()
        };
        go_on(cmd)?;
        let reduced = solidcraft_scan::Scan::new(&thin.positions, &thin.triangles);
        let snapped = (!found.is_empty()).then(|| wrap_planes::snapped(&reduced, &found, tolerance));
        let reduced = snapped.as_deref().map_or(reduced, |positions| solidcraft_scan::Scan::new(positions, &thin.triangles));
        let c = close(&reduced);
        go_on(cmd)?;
        let c_scan = c.as_ref().map(|c| solidcraft_scan::Scan::new(&c.positions, &c.triangles));
        if let Some(w) = wrap_scan::wrap_fitted(c_scan.as_ref().unwrap_or(&reduced), &scan, &out_of_reach, thin.wanted).map_err(unwrapped)? {
            (wrapped, closed, regions) = (Some(w), c, found);
        }
    }
    let w = match wrapped {
        Some(w) => w,
        None => {
            if with_planes {
                regions = plane_regions(&super::reconstruct::shapes(s, &json!({"body": on.body}), cmd, false)?.outcome);
            }
            go_on(cmd)?;
            let snapped = (!regions.is_empty()).then(|| wrap_planes::snapped(&scan, &regions, tolerance));
            let snapped_scan = snapped.as_deref().map(|positions| solidcraft_scan::Scan::new(positions, scan.triangles));
            let base = snapped_scan.as_ref().unwrap_or(&scan);
            // With the shapes known, whether the scan is thinned is asked here, of the scan on its planes.
            let mut w = None;
            let thin = if known.is_some() { wrap_scan::thinned(base, &settings) } else { None };
            go_on(cmd)?;
            if let Some(thin) = thin {
                let reduced = solidcraft_scan::Scan::new(&thin.positions, &thin.triangles);
                let c = close(&reduced);
                go_on(cmd)?;
                let c_scan = c.as_ref().map(|c| solidcraft_scan::Scan::new(&c.positions, &c.triangles));
                if let Some(fitted) =
                    wrap_scan::wrap_fitted(c_scan.as_ref().unwrap_or(&reduced), base, &out_of_reach, thin.wanted).map_err(unwrapped)?
                {
                    (w, closed) = (Some(fitted), c);
                }
            }
            match w {
                Some(w) => w,
                None => {
                    closed = close(base);
                    go_on(cmd)?;
                    let closed_scan = closed.as_ref().map(|c| solidcraft_scan::Scan::new(&c.positions, &c.triangles));
                    wrap_scan::wrap_whole(closed_scan.as_ref().unwrap_or(base), &settings).map_err(unwrapped)?
                }
            }
        }
    };
    if w.faces.is_empty() {
        return Err(bad(cmd, "the scan could not be wrapped: no patch could be laid"));
    }
    go_on(cmd)?;
    solidcraft_scan::progress::stage("Auto Surface: sewing the patches", 0, 1);
    // The patches share their sides exactly, so they are built straight into one body (each side
    // one edge, laid on its two patches by straight pcurves): no intersection, no gaps. The
    // patches on a plane are one plane face, bounded by the sides of the patches round it.
    let (kept, plane_faces) = wrap_planes::planes(&w.faces, &regions, scan.extent());
    let mut faces: Vec<solidcraft_kernel::FaceSpec> = kept.iter().map(patch_face).collect();
    faces.extend(plane_faces.iter().map(plane_face));
    let mut planes_note = None;
    // A wrap whose pieces meet at one point (a thin neck the reduction left as a corner, a
    // casting's flash) is sewn with a vertex for each piece there, and said: a plain network sew
    // refuses it, and a water pump's housing, 11,748 patches, was left with no wrap at all for
    // one such point (2026-12-08).
    let mut touching_note = None;
    let mut sew = |faces: &[solidcraft_kernel::FaceSpec]| match solidcraft_kernel::sew_network(faces) {
        Err(e) if e.to_string().contains("touch only at a vertex") => {
            let sewn = solidcraft_kernel::sew_network_touching(faces)?;
            touching_note = Some("pieces of the wrap meet at a single point: they are sewn as one body touching itself there".to_owned());
            Ok(sewn)
        }
        done => done,
    };
    let (sewn, plane_count) = match sew(&faces) {
        Ok(sewn) => (sewn, plane_faces.len()),
        Err(e) if !plane_faces.is_empty() => {
            planes_note = Some(format!("the plane faces could not be sewn ({e}): the wrap is patches only"));
            let all: Vec<solidcraft_kernel::FaceSpec> = w.faces.iter().map(|f| patch_face(&net_of(f))).collect();
            let sewn = sew(&all).map_err(|e| bad(cmd, format!("the {} patches could not be sewn: {e}", all.len())))?;
            (sewn, 0)
        }
        Err(e) => return Err(bad(cmd, format!("the {} patches could not be sewn: {e}", faces.len()))),
    };
    let patch_count = if plane_count > 0 { kept.len() } else { w.faces.len() };
    // A body the view can draw, or none: some faces (long thin ones across a CAD export's rounded
    // edges) are more than the tessellator can follow, and a body kept with them would fail to
    // show. Checked on the plan the view draws (display tolerance, as an import's parts are
    // checked), not on a standard export mesh: on a large scan's wrap (26,000 patches, 4 m) that
    // mesh took 1,450 s and 27 GB to say only that the wrap can be drawn.
    go_on(cmd)?;
    solidcraft_scan::progress::stage("Auto Surface: whether the wrap can be drawn", 0, 1);
    let _span_mesh = solidcraft_profile::span("scan", "wrap cmd: after sew");
    let unmeshed = match sewn.mesh_plan(&solidcraft_kernel::display_tolerance(sewn.size())) {
        Ok(plan) => solidcraft_kernel::api::DisplayPlan::faces_with_triangles(&plan, sewn.face_count()).iter().filter(|h| !**h).count(),
        Err(e) => {
            return Err(bad(
                cmd,
                format!(
                    "the wrap could not be drawn ({e}); a CAD export is built better by Reconstruct, a scan by a larger tolerance or fewer patches"
                ),
            ));
        }
    };
    if unmeshed > 0 {
        return Err(bad(
            cmd,
            format!(
                "the wrap could not be drawn ({unmeshed} of its {} faces have no triangles); a CAD export is built better by Reconstruct, a scan by a larger tolerance or fewer patches",
                sewn.face_count()
            ),
        ));
    }
    go_on(cmd)?;
    solidcraft_scan::progress::stage("Auto Surface: keeping the wrap", 0, 1);
    let step = solidcraft_kernel::step_export(&[&sewn], "SolidCraft").map_err(|e| bad(cmd, format!("the sewn patches could not be kept: {e}")))?;
    // A scan has one wrap: wrapped again (more patches, another tolerance), the new wrap takes
    // the earlier one's place, in its feature and under its name, so what was built on it
    // follows and the design does not gather Wrap2, Wrap3 of the same scan. `again` keeps both.
    let earlier = (!again)
        .then(|| {
            s.doc.features.iter().find_map(|f| {
                let wrap = matches!(&f.kind, solidcraft_doc::FeatureKind::ScanSurface { file, .. } if file == "wrap");
                (wrap && !f.suppressed && f.made_from.contains(&on.body)).then(|| Some((f.id, f.body_names.first()?.clone()))).flatten()
            })
        })
        .flatten();
    let replaced = earlier.is_some();
    let (feature, name) = match earlier {
        Some((id, name)) => {
            let before = s.model.state().clone();
            if let Some(solidcraft_doc::FeatureKind::ScanSurface { step: kept, .. }) = s.doc_mut().feature_mut(id).map(|f| &mut f.kind) {
                *kept = step.into();
            }
            s.refresh();
            (super::super::features::feature_reply(s, id, &before, true)?, name)
        }
        None => {
            let taken: Vec<String> = s.model.state().bodies.iter().map(|b| b.name.clone()).collect();
            let name = (1..).map(|i| format!("Wrap{i}")).find(|n| !taken.contains(n)).unwrap_or_else(|| "Wrap".into());
            let kind = solidcraft_doc::FeatureKind::ScanSurface { file: "wrap".into(), step: step.into(), recipe: None };
            (super::super::features::add_feature(s, &json!({ "body_name": name, "name": "Auto Surface" }), kind)?, name)
        }
    };
    // The kernel's full check of the body kept, said in the reply: a wrap was kept on its patches
    // sewing and drawing alone, and nothing said whether it is a valid body. The body kept is the
    // one the design reads back from the wrap's STEP, healed where its check fails, which the
    // import checks anyway: that check is waited for and said, not another of the sewn patches.
    // Whether patches pass through each other is not checked by anything, and is said as unknown.
    // Run inside another command (Scan to CAD's wrap step), which reads no checks, the import's
    // check of the body kept is left to run in the background, as an import's does, beside the
    // work after it: waited for here, it held Scan to CAD a minute on a car door (its check,
    // heal and keep).
    let checks = if crate::frames::depth() > 1 {
        ScanWrapScanChecks {
            validity: "unknown".to_owned(),
            validity_detail: Some("the import checks the body kept in the background".to_owned()),
            self_intersection: "unknown".to_owned(),
        }
    } else {
        checks_of_kept(s, &name).unwrap_or_else(|| checks_of(&sewn))
    };
    let solid = s.model.state().body(&name).is_some_and(|b| b.is_closed());
    let short = !w.coarse.met;
    let wanted = w.coarse.capped.then_some(w.coarse.wanted.max(w.faces.len()));
    let p99 = w.scan_to_patches.p99;
    // What this many patches holds, as a tolerance: 99 % of the scan lies within it (rounded up
    // to a hundredth of a millimetre, as scan.tolerance takes it).
    let holds = ((100.0 * p99).ceil() / 100.0).max(0.01);
    let most = MOST_PATCHES as usize;
    let mut notes: Vec<String> = Vec::new();
    if short {
        notes.push(format!(
            "{:.1} % of the scan is within {tolerance} mm of the patches{}",
            100.0 * w.scan_to_patches.within,
            match wanted {
                Some(n) if n > most => format!(
                    ": the most patches bounded the wrap; the tolerance asks for about {n}, more than a wrap may have ({most}); at {patch_count} patches 99 % of the scan lies within {holds:.2} mm"
                ),
                Some(n) => format!(
                    ": the most patches bounded the wrap; the tolerance asks for about {n} (max_patches); at {patch_count} patches 99 % of the scan lies within {holds:.2} mm"
                ),
                None => String::new(),
            }
        ));
    }
    if w.coarse.holes_closed > 0 {
        notes.push(format!("{} holes smaller than the patches were closed (the scan itself is unchanged)", w.coarse.holes_closed));
    }
    // Built looser than the scan's tolerance, it is still judged at the scan's: done is the plan's.
    if tolerance > scan_tolerance * (1.0 + 1e-9) {
        notes.push(format!("built to {tolerance} mm, looser than the scan's {scan_tolerance} mm, which the verdict reads it at"));
    }
    notes.extend(planes_note);
    notes.extend(touching_note);
    if checks.validity == "fail" {
        notes.push(format!(
            "the body does not pass the kernel's validity check ({}): later features on it may be refused",
            checks.validity_detail.as_deref().unwrap_or("no reason given")
        ));
    }
    let warning = (!notes.is_empty()).then(|| notes.join("; "));
    // The verdict on the model, as scan.verdict gives it: the only judgement of whether it is done.
    // A capped wrap's first next step is the same wrap with the patches the tolerance asks for;
    // when that is more than a wrap may have, first the scan's tolerance at what these patches
    // hold (for a part that needs no closer), then the wrap with the most patches.
    let mut verdict = super::plan::verdict(s, &json!({"scan": on.body, "model": name}))?;
    if let (true, Some(n), Some(next)) = (short, wanted, verdict.get_mut("next").and_then(Value::as_array_mut)) {
        let more = json!({
            "command": cmd,
            "why": if n > most {
                format!("the most patches held the wrap back: the tolerance asks for about {n}; {most} come nearest")
            } else {
                format!("the most patches held the wrap back: about {n} meet the tolerance")
            },
            "params": {"body": on.body, "tolerance": tolerance, "max_patches": n.min(most)},
        });
        let mut first = vec![more];
        if n > most {
            first.insert(
                0,
                json!({
                    "command": "scan.tolerance",
                    "why": format!("{tolerance} mm asks for about {n} patches, more than a wrap may have ({most}); at {patch_count} patches 99 % of the scan lies within {holds:.2} mm: if the part needs no closer, read it at that"),
                    "params": {"body": on.body, "tolerance": holds},
                }),
            );
        }
        next.splice(0..0, first);
        next.truncate(3);
    }
    let reply = ScanWrapScanResult {
        body: on.body,
        surface: name,
        replaced,
        solid,
        patches: patch_count,
        coarse_triangles: w.coarse.triangle_count(),
        plane_faces: plane_count,
        tunnels_closed: closed.as_ref().map_or(0, |c| c.handles_before.saturating_sub(c.handles_after)),
        holes_closed: w.coarse.holes_closed,
        tunnel_parts: closed.as_ref().map_or(0, |c| c.parts),
        rounds: w.coarse.rounds,
        goal: ScanWrapScanGoal { share: settings.share, reached: w.coarse.met },
        capped: w.coarse.capped,
        within: w.scan_to_patches.within,
        p99: w.scan_to_patches.p99,
        max: w.scan_to_patches.max,
        tolerance,
        scan_tolerance,
        patches_wanted: wanted,
        warning,
        verdict,
        feature,
        checks,
    };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

/// [`checks_of`] the body the design keeps as the wrap `name`: its import's check waited for and
/// what it healed taken into the model first, so the kernel's check of that body is the
/// import's own (`after heal` said when the import healed it). `None` when the design holds no
/// such wrap.
fn checks_of_kept(s: &mut Session, name: &str) -> Option<ScanWrapScanChecks> {
    let wrap = |f: &&solidcraft_doc::Feature| matches!(&f.kind, solidcraft_doc::FeatureKind::ScanSurface { file, .. } if file == "wrap");
    let feature = s.doc.features.iter().filter(wrap).find(|f| !f.suppressed && f.body_names.iter().any(|n| n == name))?.id;
    let found = s.model.result(feature).and_then(|r| r.import_report.clone()).and_then(|report| report.checks.wait());
    s.settle_import_checks();
    let kept = s.model.state().body(name)?.body.clone();
    let mut checks = checks_of(&kept);
    if found.is_some_and(|issues| issues.iter().any(|i| i.kind == solidcraft_doc::kernel::IssueKind::Repaired)) {
        checks.validity_detail = Some(checks.validity_detail.map_or_else(|| "after heal".to_owned(), |why| format!("after heal: {why}")));
    }
    Some(checks)
}

/// The kernel's full validity check of a wrap's body, as the reply gives it. Faces passing
/// through each other are checked by nothing yet: `unknown`.
fn checks_of(sewn: &solidcraft_kernel::Body) -> ScanWrapScanChecks {
    let _span = solidcraft_profile::span("scan", "wrap cmd: checks_of");
    use solidcraft_kernel::SmlibCheck;
    let validity = solidcraft_kernel::validity(sewn);
    let (state, detail) = match (&validity.record, &validity.smlib) {
        (Err(e), _) => ("fail", Some(e.clone())),
        (Ok(()), Some(SmlibCheck::Invalid(e))) => ("fail", Some(e.clone())),
        (Ok(()), Some(SmlibCheck::NotSupported(e))) => ("unknown", Some(format!("the kernel's own check could not take the body: {e}"))),
        (Ok(()), Some(SmlibCheck::Valid) | None) => ("pass", None),
    };
    ScanWrapScanChecks { validity: state.to_owned(), validity_detail: detail, self_intersection: "unknown".to_owned() }
}
