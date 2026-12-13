//! Loft from Scan, Pipe from Scan and Coil from Scan: the parts Reconstruct reads that are no prism and no turned
//! part. Loft from Scan sketches each section the scan's slices give as a closed fit-point spline and
//! lofts them; Pipe from Scan sketches the path through a bent bar's axes (lines and arcs, held
//! tangent where they run on into each other) and sweeps the bar's circle along it; Coil from Scan
//! sketches the wire's section where it starts and winds it with Coil.

use cad_geom::det::DetMath as _;
use cad_values::{Plane, Vec2, Vec3};
use serde_json::{Value, json};
use solidcraft_geom::prelude::*;
use solidcraft_scan::pipe::Piece;
use solidcraft_scan::tubes::PathPiece;

use super::{View, at, into_params, merged, reply, run, view};
use crate::params::bad;
use crate::schema::scan_reconstruct::{ScanBuildResult, ScanCoil, ScanLoft, ScanLoftStation, ScanPipe, ScanThread, ScanTube};
use crate::{EngineError, Result, Session};

fn in_plane(plane: &Plane, p: Vec3) -> [f64; 2] {
    let d = p - plane.origin;
    [d.dot(plane.x), d.dot(plane.y)]
}

/// A new sketch on `plane`, left open for drawing; its id.
pub(super) fn open_sketch(s: &mut Session, plane: &Plane, name: &str) -> Result<u64> {
    let made = super::super::new_sketch(s, json!({"plane": {"origin": at(plane.origin), "x_dir": at(plane.x), "y_dir": at(plane.y)}, "name": name}))?;
    made.get("sketch").and_then(Value::as_u64).ok_or_else(|| EngineError::Other("the sketch was not made".into()))
}

/// The curve ids a draw command's reply lists.
pub(super) fn curves(reply: &Value) -> Vec<String> {
    reply.get("curves").and_then(Value::as_array).map(|c| c.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

/// Runs `draw` in the open sketch, cancelling the sketch when it fails.
pub(super) fn drawing<T>(s: &mut Session, draw: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
    match draw(s) {
        Ok(done) => {
            // Dimensioned from its origin, as a profile drawn by hand is.
            super::super::section::finish_dimensioned(s, true, None)?;
            Ok(done)
        }
        Err(e) => {
            let _ = run(s, "sketch.cancel", json!({}));
            Err(e)
        }
    }
}

fn built(view: &View, sketch: Option<u64>, feature: Value, solid: String, how: &str, depth: Option<f64>, lines: usize, arcs: usize) -> Result<Value> {
    reply(ScanBuildResult {
        body: view.found.scan.clone(),
        sketch,
        feature,
        solid,
        operation: how.into(),
        lines,
        arcs,
        tangents: 0,
        depth,
        count: None,
        openings: None,
        skin: None,
        allowance: None,
        changed: None,
        note: None,
        fit: None,
        wheel: None,
        fallbacks: Vec::new(),
        param_warnings: Vec::new(),
    })
}

/// The reading's coil as the reply lists it.
pub(super) fn coil_of(c: &solidcraft_scan::coil::Coil) -> ScanCoil {
    ScanCoil {
        base: at(c.base),
        axis: at(c.axis),
        diameter: c.diameter,
        wire: c.wire,
        pitch: c.pitch,
        turns: c.turns,
        clockwise: c.clockwise,
        faces: c.faces.iter().copied().collect(),
    }
}

fn piece_length(p: &Piece, normal: Vec3) -> f64 {
    match *p {
        Piece::Line { from, to } => from.dist(to),
        Piece::Arc { centre, from, to, clockwise } => {
            let (a, b) = (from - centre, to - centre);
            let mut turn = a.cross(b).dot(normal).det_atan2(a.dot(b));
            if clockwise {
                turn = -turn;
            }
            if turn < 0.0 {
                turn += std::f64::consts::TAU;
            }
            a.len() * turn
        }
    }
}

/// The reading's pipe as the reply lists it.
pub(super) fn pipe_of(p: &solidcraft_scan::pipe::Pipe) -> ScanPipe {
    ScanPipe {
        diameter: 2.0 * p.radius,
        lines: p.pieces.iter().filter(|k| matches!(k, Piece::Line { .. })).count(),
        arcs: p.pieces.iter().filter(|k| matches!(k, Piece::Arc { .. })).count(),
        length: p.pieces.iter().map(|k| piece_length(k, p.normal)).sum(),
        faces: p.faces.iter().copied().collect(),
    }
}

/// The reading's loft as the reply lists it.
pub(super) fn loft_of(l: &solidcraft_scan::loft::Loft) -> ScanLoft {
    let length = match (l.sections.first(), l.sections.last()) {
        (Some(a), Some(b)) => (b.plane.origin - a.plane.origin).dot(l.direction).abs(),
        _ => 0.0,
    };
    let first = l.sections.first().map(|s| s.plane.origin);
    let base = l.sections.iter().find_map(|s| s.shape).map(|f| f.twist);
    let stations = l
        .sections
        .iter()
        .filter_map(|section| {
            let found = section.shape?;
            let plane = &section.plane;
            Some(ScanLoftStation {
                at: first.map_or(0.0, |o| (plane.origin - o).dot(l.direction).abs()),
                chord: found.chord,
                twist: (found.twist - base.unwrap_or(found.twist)).to_degrees(),
                thickness: found.thickness,
                thickness_share: found.thickness / found.chord,
                thickest_at: found.thickest_at,
                camber_share: found.camber / found.chord,
                leading: at(plane.origin + plane.x * found.leading.x + plane.y * found.leading.y),
                naca: found.naca.map(|[m, p, t]| format!("{m}{p}{t:02}")),
            })
        })
        .collect();
    ScanLoft { direction: at(l.direction), capped: l.capped, sections: l.sections.len(), length, stations }
}

/// Stacked Extrudes from Scan: the part read as slabs along its axis off the scan's own sections
/// ([`solidcraft_scan::stack`]), each slab's middle slice fitted as Section to Sketch fits a cut
/// (lines and arcs, holes and all), sketched at the slab's low end and extruded to its high end,
/// the first into the body asked (or a new one), the rest joined to it. For a part whose shapes
/// make no prism and no turned profile Revolve from Scan can build (a cast flange, a wheel's hub): read
/// as turned, it was given up to a freeform wrap (2026-11-29).
pub(super) fn stack_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.stack_it";
    let view = view(s, p, cmd, false)?;
    let reading = view.reading();
    let measures = view.measures(s);
    let tolerance = measures.form;
    let scan = view.found.scan.clone();
    // Along the axis Reconstruct reads, else along `direction`, else along whichever way the part's
    // walls stand reads it in fewest slabs: a cast part with no round shape has no axis
    // (2026-11-29: refused, and Scan to CAD wrapped it).
    let axis = reading.revolve.as_ref().or(reading.partly_turned.as_ref()).map(|r| r.axis);
    let asked = match p.get("direction").filter(|v| !v.is_null()) {
        Some(v) => Some(
            crate::params::vec3(v)
                .and_then(solidcraft_scan::stack::direction)
                .ok_or_else(|| bad(cmd, "`direction` must be a direction [x, y, z], not zero"))?,
        ),
        None => None,
    };
    let planes: Vec<Vec3> = {
        let mut planes: Vec<(f64, Vec3)> = reading
            .faces
            .iter()
            .filter_map(|f| match f.shape {
                solidcraft_scan::fit::Shape::Plane { normal, .. } => Some((f.area, normal)),
                _ => None,
            })
            .collect();
        planes.sort_by(|a, b| b.0.total_cmp(&a.0));
        planes.into_iter().take(STACK_PLANES).map(|(_, n)| n).collect()
    };
    let turned = axis.is_some();
    let stacked = |s: &Session, measures: &solidcraft_scan::budget::Measures| {
        super::super::with_shown(s, &scan, |pos, tri| {
            let scanned = view.scan(pos, tri);
            let middle = scanned.bounds().map_or(Vec3::ZERO, |(lo, hi)| (lo + hi) / 2.0);
            match (axis, asked) {
                (Some(axis), None) => solidcraft_scan::stack::read(&scanned, axis.point, axis.direction, measures),
                (_, Some(d)) => solidcraft_scan::stack::read(&scanned, middle, d, measures),
                (None, None) => {
                    let ways = solidcraft_scan::stack::directions(&scanned, &planes);
                    solidcraft_scan::stack::best(&scanned, middle, &ways, measures)
                }
            }
        })
        .ok_or_else(|| bad(cmd, format!("`{scan}` is not a scan")))?
        .map_err(|e| bad(cmd, format!("the part cannot be read as slabs: {e}")))
    };
    let stack = stacked(s, &measures)?;
    let (first_operation, solid, how) = into_params(s, &scan, p, cmd)?;
    // By its loops first: each loop of the slices one feature for as long as it lasts, when the
    // loops that last hold the slices. A cast flange 19 mm tall was 23 slabs, each sketching
    // every loop again, with a seam round the part at each; by its loops it is 18 features
    // (2026-12-07). Slabs are for the part whose walls are in no line (a wheel's spokes).
    // Kept where it holds the scan: a wheel reads well by its loops (barrel, bore, windows, stud
    // holes) and builds 23 % within 0.2 mm, where its slabs hold 60 % (2026-12-07); what the
    // loops built is then taken out and the slabs built, the note saying so.
    let mut by_loops: Option<String> = None;
    if crate::params::bool_(p, "features").unwrap_or(true) {
        let tracks = super::super::with_shown(s, &scan, |pos, tri| solidcraft_scan::tracks::read(&view.scan(pos, tri), &stack, &measures, None));
        let had: Vec<u64> = s.doc.features.iter().map(|f| f.id).collect();
        if let Some(Ok(tracks)) = tracks
            && tracks.held >= TRACKS_HOLD
            && let Some(done) = super::tracks::build(s, &view, &scan, &stack, &tracks, &measures, &first_operation, &solid)?
        {
            let within = super::super::step_fit::sample(s, &scan, &solid).map(|fit| fit.within);
            if within.is_none_or(|within| within >= TRACKS_WITHIN) {
                let mut reply = built(&view, Some(done.sketch), done.feature, solid, how, Some(done.depth), done.lines, done.arcs)?;
                reply["note"] = json!(done.note);
                return Ok(reply);
            }
            let made: Vec<u64> = s.doc.features.iter().map(|f| f.id).filter(|id| !had.contains(id)).collect();
            for id in made.into_iter().rev() {
                let _ = run(s, "timeline.delete", json!({"feature": id}));
            }
            by_loops = within.map(|within| format!("Built a feature for each loop of its slices, the part held {:.0} % of the scan within the tolerance: taken out, and built as slabs. ", 100.0 * within));
        }
    }
    // Slabs are sliced no closer than Find All's tolerance, as they were: a slab is a body for
    // each slice, and a wheel sliced by its triangles is 240 of them, which the kernel would not
    // join (2026-12-09). The loops above read the finer slices; a slab gains a seam from each.
    let slab_step = measures.step.max(view.outcome().tolerance);
    let (stack, measures) = if slab_step > measures.step {
        let measures = solidcraft_scan::budget::Measures { step: slab_step, ..measures };
        (stacked(s, &measures)?, measures)
    } else {
        (stack, measures)
    };
    let before: Vec<String> = s.model.state().bodies.iter().map(|b| b.name.clone()).collect();
    let (mut feature, mut sketch, mut made, mut lines, mut arcs, mut depth) = (Value::Null, None, 0usize, 0usize, 0usize, 0.0);
    let (mut empty, mut straight, mut leaned): (Vec<usize>, Vec<usize>, usize) = (Vec::new(), Vec::new(), 0);
    let mut skipped: Vec<String> = Vec::new();
    // Slabs that would stand past what the scan has at one of their ends: tapered (with how far),
    // and as one straight slab (with their slices and how far), built a step for each slice.
    let (mut past, mut stepped): (Vec<(usize, f64)>, Vec<(usize, usize, f64)>) = (Vec::new(), Vec::new());
    // Each slab after the first is built as bodies of its own, all joined to the body at the end
    // in one step: joined slab by slab, each join measured the whole growing body again, 311 of a
    // wheel's 405 s (2026-11-29).
    let mut pieces: Vec<(String, Option<usize>)> = Vec::new();
    // The slab the body itself was built from: the first one built.
    let mut first_slab = 0;
    for (k, slab) in stack.slabs.iter().enumerate() {
        let own = format!("{solid} Stack {}", k + 1);
        let (operation, target) =
            if made == 0 { (first_operation.clone(), solid.clone()) } else { (json!({"operation": "new", "body_name": own}), own.clone()) };
        // A slab whose loops lean (a cone, a drafted casting) is built loop by loop, tapered.
        if slab.leans(tolerance) {
            match lean_slab(s, &view, &scan, &stack, k, &measures, &operation, &target)? {
                LeanSlab::Built(built) => {
                    if made > 0 {
                        pieces.extend(built.bodies.iter().map(|b| (b.clone(), Some(k))));
                    } else {
                        first_slab = k;
                    }
                    (feature, sketch) = (built.feature, Some(built.sketch));
                    made += 1;
                    leaned += 1;
                    lines += built.lines;
                    arcs += built.arcs;
                    depth += slab.high - slab.low;
                    if built.straightened {
                        straight.push(k + 1);
                    }
                    skipped.extend(built.skipped.iter().map(|part| format!("{} part {part}", k + 1)));
                    continue;
                }
                LeanSlab::Empty => {
                    empty.push(k + 1);
                    continue;
                }
                // Its outline would not extrude from the cut near its foot: built straight from its
                // middle below, as a slab that does not lean is (a wheel's slab 13, 2026-11-29).
                LeanSlab::Refused => straight.push(k + 1),
                // Tapered, it would stand past the scan's own slice at one of its ends: built
                // from its slices below, as a slab that does not lean is.
                LeanSlab::Past(by) => past.push((k + 1, by)),
            }
        }
        // The middle slice's outline, sketched where the slab starts (the planes share their axes),
        // when one straight slab of it stands within what the scan has at the slab's two ends. Else
        // a step for each of its slices, each its own slice's outline: a wheel's flange running
        // into its barrel over 12 mm, which the kernel would not taper, stood 11.8 mm past the scan
        // at its top built straight from its middle (2026-12-02).
        let cut = |s: &Session, at: f64| {
            super::super::with_shown(s, &scan, |pos, tri| solidcraft_scan::section::section(&view.scan(pos, tri), &stack.plane_at(at)))
                .unwrap_or_default()
        };
        let middle = cut(s, slab.middle);
        let standing = super::super::section::fitted(&middle, tolerance)
            .iter()
            .filter_map(|(outline, _)| outline_box(outline))
            .fold(None, union_box)
            .map_or(0.0, |boxed| slab.straight_past(boxed));
        let spans: Vec<(f64, f64, Vec<solidcraft_scan::section::Run>)> = if standing > WITHIN_SLICES * measures.guard && slab.slices.len() > 1 {
            stepped.push((k + 1, slab.slices.len(), standing));
            slab.steps().into_iter().map(|(low, high, at)| (low, high, cut(s, at))).collect()
        } else {
            vec![(slab.low, slab.high, middle)]
        };
        let (several, mut any) = (spans.len() > 1, false);
        let _ = (&operation, &target);
        for (n, (low, high, runs)) in spans.into_iter().enumerate() {
            let label = if several { format!("{}.{}", k + 1, n + 1) } else { format!("{}", k + 1) };
            let operation =
                if made == 0 { first_operation.clone() } else { json!({"operation": "new", "body_name": format!("{solid} Stack {label}")}) };
            let rings: Vec<Vec<Vec2>> = runs.iter().filter(|r| r.closed).map(|r| r.points.clone()).collect();
            let outlines = super::super::section::fitted(&runs, tolerance);
            if outlines.is_empty() {
                continue;
            }
            let id = open_sketch(s, &stack.plane_at(low), &format!("Slab Section {label}"))?;
            let mut added = super::super::section::Added::default();
            if let Err(e) = super::super::super::sketch_store::update(s, id, |_, _, sk| super::super::section::draw(sk, &outlines, &mut added)) {
                let _ = run(s, "sketch.cancel", json!({}));
                return Err(e);
            }
            // Dimensioned as a profile drawn by hand is; left as drawn when it cannot be.
            if super::super::section::finish_dimensioned(s, true, None).is_err() && super::super::super::sketch_store::active(s).is_some() {
                run(s, "sketch.finish", json!({}))?;
            }
            let height = high - low;
            let material = material_in_section(s, id, &rings, measures.speck_area());
            if material.is_empty() {
                continue;
            }
            let extrude = json!({"sketch": id, "distance": height, "direction": "positive", "name": format!("Stacked Extrudes from Scan {label}"), "profiles": material});
            feature = run(s, "solid.extrude", merged(extrude, operation)).map_err(|e| {
                super::super::refusal::refused(cmd, &format!("the kernel could not extrude slab {label} of the stack"), &e.to_string())
            })?;
            if made > 0 {
                pieces.extend(created(&feature).into_iter().filter(|b| *b != solid).map(|b| (b, Some(k))));
            } else {
                first_slab = k;
            }
            sketch = Some(id);
            made += 1;
            any = true;
            lines += added.lines;
            arcs += added.arcs + added.circles;
            depth += height;
        }
        // No material in any section of it: said, as a slab with no material in its one section was.
        if !any {
            empty.push(k + 1);
        }
    }
    if made == 0 {
        return Err(bad(cmd, "no slab of the stack has an outline to sketch"));
    }
    // Pieces too small to be part of the body with nothing touching them (a speck of a lip a
    // slice grazed, with nothing under it: 2026-11-29's wheel, a 302 mm³ sliver beside its rim)
    // are taken away; the rest joined to the body in one step.
    let mut made_now: Vec<String> =
        s.model.state().bodies.iter().filter(|b| !before.contains(&b.name) && b.name != solid && !b.body.is_mesh()).map(|b| b.name.clone()).collect();
    made_now.retain(|b| !pieces.iter().any(|(p, _)| p == b));
    pieces.extend(made_now.into_iter().map(|b| (b, None)));
    let dropped = specks(s, (&solid, first_slab), &pieces);
    if !dropped.is_empty() {
        feature = run(s, "solid.remove", json!({"bodies": dropped.clone(), "name": "Remove Specks from Scan"}))?;
    }
    let joined: Vec<String> = pieces.into_iter().map(|(b, _)| b).filter(|b| !dropped.contains(b)).collect();
    if !joined.is_empty() {
        feature = run(s, "solid.combine", json!({"operation": "join", "target": solid, "tools": joined, "name": "Join from Scan"}))
            .map_err(|e| super::super::refusal::refused(cmd, "the kernel could not join the slabs into one body", &e.to_string()))?;
    }
    let apart: Vec<String> =
        s.model.state().bodies.iter().filter(|b| !before.contains(&b.name) && b.name != solid && !b.body.is_mesh()).map(|b| b.name.clone()).collect();
    let mut reply = built(&view, sketch, feature, solid, how, Some(depth), lines, arcs)?;
    // The slabs, so what was stacked can be checked: each one's heights along the axis and loops.
    let slabs: Vec<String> = stack
        .slabs
        .iter()
        .enumerate()
        .map(|(k, sl)| format!("{}: {:.2} to {:.2} mm, {} loop(s), {:.0} mm²", k + 1, sl.low, sl.high, sl.loops, sl.area))
        .collect();
    let mut note = format!("{} slabs along the axis ({}): {}", stack.slabs.len(), solidcraft_scan::stack::describe(&stack), slabs.join("; "));
    if let Some(why) = &by_loops {
        note.push_str(&format!(". {}", why.trim_end().trim_end_matches('.')));
    }
    if leaned > 0 {
        note.push_str(&format!(". {leaned} slab(s) lean and are built loop by loop, each tapered by its own draft"));
    }
    if !straight.is_empty() {
        note.push_str(&format!(". Slab(s) {straight:?} lean, but the kernel would not taper some of their loops: those built straight"));
    }
    if !skipped.is_empty() {
        note.push_str(&format!(". The kernel would extrude none of these, tapered or straight, left out: slab {}", skipped.join(", slab ")));
    }
    // Built as slabs, a body for each run of slices, and not a feature for each loop: said, so a
    // caller weighing models of features (Scan to CAD's other route) can tell steps from features.
    let mut fallbacks: Vec<&str> = vec!["slabs"];
    if !past.is_empty() {
        note.push_str(&format!(
            ". Slab(s) {:?}, tapered by the draft read, would stand past the scan's own slice at one end (by up to {:.1} mm): not tapered",
            past.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
            past.iter().map(|(_, by)| *by).fold(0.0, f64::max)
        ));
    }
    if !stepped.is_empty() {
        note.push_str(&format!(
            ". Slab(s) {} would stand past the scan's own slice at one end as one straight slab (by up to {:.1} mm): built a step for each slice",
            stepped.iter().map(|(k, slices, _)| format!("{k} ({slices} steps)")).collect::<Vec<_>>().join(", "),
            stepped.iter().map(|(_, _, by)| *by).fold(0.0, f64::max)
        ));
        fallbacks.push("slabs_in_steps");
    }
    // A turned part's end that no one slab holds is a lip turning over: said, and handed to the
    // revolve, which turns a lip from the scan's own section where slabs hold it only in steps.
    let mut lips: Vec<usize> =
        [1, stack.slabs.len()].into_iter().filter(|end| past.iter().any(|(k, _)| k == end) || stepped.iter().any(|(k, _, _)| k == end)).collect();
    lips.dedup();
    if turned && !lips.is_empty() {
        note.push_str(&format!(
            ". Slab(s) {lips:?}, at the part's end, turn over like a lip, which slabs hold only in steps: Revolve from Scan (scan.revolve_it) turns a lip from the scan's own section"
        ));
        fallbacks.push("lip_in_steps");
    }
    if !empty.is_empty() {
        note.push_str(&format!(". No material in the section of slab(s) {:?}: not built", empty));
    }
    if !dropped.is_empty() {
        note.push_str(&format!(". {} speck(s) apart from the body taken away", dropped.len()));
    }
    if !apart.is_empty() {
        note.push_str(&format!(". Apart from the body and kept: {}", apart.join(", ")));
    }
    reply["note"] = json!(note);
    if !fallbacks.is_empty() {
        reply["fallbacks"] = json!(fallbacks);
    }
    Ok(reply)
}

/// The loops that last hold at least this share of the slices' loops, by length, for the part to
/// be built by its loops; under it too much of the part is walls in no line, and slabs hold more.
const TRACKS_HOLD: f64 = 0.85;

/// ... and what they built holds at least this share of the scan within the tolerance; under it
/// the slabs are built instead.
const TRACKS_WITHIN: f64 = 0.75;

/// What Stacked Extrudes from Scan builds for a slab may stand this many tolerances past the box of the scan's own
/// slice at either end of the slab; past that a tapered slab is not tapered, and a straight one is
/// built a step for each slice.
const WITHIN_SLICES: f64 = 2.0;

/// The box of a fitted outline in its sketch's plane, exactly: a circle's, and of a chain each
/// piece's ends and each point where an arc passes the far side of its circle along an axis.
pub(super) fn outline_box(outline: &solidcraft_scan::chain::Outline) -> Option<(Vec2, Vec2)> {
    use solidcraft_scan::chain::{Outline, Piece};
    use std::f64::consts::{FRAC_PI_2, TAU};
    let mut points: Vec<Vec2> = Vec::new();
    match outline {
        Outline::Circle { center, radius } => {
            points.push(*center - Vec2::new(*radius, *radius));
            points.push(*center + Vec2::new(*radius, *radius));
        }
        Outline::Chain(pieces) => {
            for piece in pieces {
                points.push(piece.from());
                points.push(piece.to());
                if let Piece::Arc { center, radius, from, to, ccw } = *piece {
                    let (a, b) = ((from - center).angle(), (to - center).angle());
                    let (way, all) = if ccw { (1.0, (b - a).rem_euclid(TAU)) } else { (-1.0, (a - b).rem_euclid(TAU)) };
                    for (k, side) in [Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(-1.0, 0.0), Vec2::new(0.0, -1.0)].into_iter().enumerate() {
                        if (way * (FRAC_PI_2 * k as f64 - a)).rem_euclid(TAU) <= all {
                            points.push(center + side * radius);
                        }
                    }
                }
            }
        }
    }
    let first = *points.first()?;
    Some(
        points.iter().fold((first, first), |(low, high), p| (Vec2::new(low.x.min(p.x), low.y.min(p.y)), Vec2::new(high.x.max(p.x), high.y.max(p.y)))),
    )
}

/// The box holding `a` (when there is one) and `b`.
fn union_box(a: Option<(Vec2, Vec2)>, b: (Vec2, Vec2)) -> Option<(Vec2, Vec2)> {
    Some(match a {
        Some(a) => (Vec2::new(a.0.x.min(b.0.x), a.0.y.min(b.0.y)), Vec2::new(a.1.x.max(b.1.x), a.1.y.max(b.1.y))),
        None => b,
    })
}

/// What a leaning slab built: its last sketch and feature, and the lines and arcs drawn.
struct Leaned {
    sketch: u64,
    feature: Value,
    lines: usize,
    arcs: usize,
    /// Some of its loops the kernel would not taper were built straight.
    straightened: bool,
    /// The parts (numbered from 1) after the first the kernel would extrude neither way.
    skipped: Vec<usize>,
    /// The bodies its first outline made (none when it was built into a body already there).
    bodies: Vec<String>,
}

/// What became of a leaning slab.
enum LeanSlab {
    Built(Leaned),
    /// No closed loop of its cut is an outline.
    Empty,
    /// Its first part would extrude neither tapered nor straight; nothing of it was kept.
    Refused,
    /// Tapered as read, its outlines would stand this far (mm) past the box of the scan's own
    /// slice at the slab's low end or high end; nothing of it was built.
    Past(f64),
}

/// Slab `k` of `stack`, whose loops lean, built from its cut a tenth of a slice above its low end
/// (off there by a tenth of a slice times the slope): each closed loop fitted on its own, sketched
/// at the low end and extruded to the high end tapered by its own lean; outlines (inside an even
/// number of the others) joined, holes cut, outward in. Loops as deep and leaning alike share a
/// sketch and an extrude: a feature for each loop, each join measuring the whole body again, took
/// a wheel's stack from two minutes to over ten (2026-11-29). The first outline is made with
/// `first` when the stack has nothing built yet. `None` when the cut has no closed loop that is an
/// outline.
#[allow(clippy::too_many_arguments)]
fn lean_slab(
    s: &mut Session,
    view: &View,
    scan: &str,
    stack: &solidcraft_scan::stack::Stack,
    k: usize,
    measures: &solidcraft_scan::budget::Measures,
    first: &Value,
    target: &str,
) -> Result<LeanSlab> {
    let Some(slab) = stack.slabs.get(k) else { return Ok(LeanSlab::Empty) };
    let tolerance = measures.form;
    let at = (slab.low + CUT_ABOVE_LOW * stack.step).min(slab.first);
    let runs = super::super::with_shown(s, scan, |pos, tri| solidcraft_scan::section::section(&view.scan(pos, tri), &stack.plane_at(at)))
        .unwrap_or_default();
    let long = |r: &solidcraft_scan::section::Run| r.points.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() > measures.speck;
    let closed: Vec<&solidcraft_scan::section::Run> = runs.iter().filter(|r| r.closed && long(r)).collect();
    // Each loop's depth (how many others it is inside), its taper (degrees, to a hundredth) and outline.
    let mut loops: Vec<(usize, i64, solidcraft_scan::chain::Outline)> = Vec::new();
    for (i, run) in closed.iter().enumerate() {
        let Some((outline, _)) = super::super::section::fitted(std::slice::from_ref(*run), tolerance).into_iter().next() else { continue };
        let inside = closed
            .iter()
            .enumerate()
            .filter(|&(j, other)| j != i && run.points.first().is_some_and(|p| solidcraft_scan::profile::contains(&other.points, *p)))
            .count();
        let n = run.points.len().max(1) as f64;
        let centre = run.points.iter().fold(Vec2::new(0.0, 0.0), |sum, p| sum + *p) / n;
        let area = 0.5 * solidcraft_scan::profile::area(&run.points).abs();
        let cost = |l: &solidcraft_scan::stack::Lean| centre.dist(l.centre) + (area.sqrt() - l.area.sqrt()).abs();
        let slope = slab.leans.iter().min_by(|a, b| cost(a).total_cmp(&cost(b))).map_or(0.0, |l| l.slope);
        // A loop that leans less than the tolerance over the slab is built straight.
        let slope = if (slope * (slab.high - slab.low)).abs() > tolerance { slope } else { 0.0 };
        loops.push((inside, (slope.det_atan().to_degrees() * 100.0).round() as i64, outline));
    }
    if !loops.iter().any(|l| l.0 == 0) {
        return Ok(LeanSlab::Empty);
    }
    // Within what the scan has at the slab's two ends, or not built this way: the outlines' box
    // at the foot against the scan's lowest slice of the slab, and grown by each outline's own
    // lean over the slab's height against its highest. A lean read wrongly (loops matched across
    // a wheel's spokes, a transition slice joined to the slab) carried an outline 8 mm out over
    // 3 mm of height, a slope of 2.7 (a car rim's slab 13, 2026-12-02). The foot is cut half a
    // slice below the lowest slice, so the steepest lean over half a slice is allowed besides.
    let rise = slab.high - slab.low;
    let (mut foot, mut top, mut steepest, mut alone) = (None, None, 0.0f64, 0.0f64);
    for (inside, taper, outline) in &loops {
        let Some(boxed) = outline_box(outline).filter(|_| inside % 2 == 0) else { continue };
        let slope = (*taper as f64 / 100.0).to_radians().det_tan();
        let out = Vec2::new(slope * rise, slope * rise);
        let grown = (boxed.0 - out, boxed.1 + out);
        foot = union_box(foot, boxed);
        top = union_box(top, grown);
        steepest = steepest.max(slope.abs());
        // And each outline against the scan's own loop it is most like, at both ends: together
        // they can lie inside the slice's box while one stands well past its own loop.
        alone = alone.max(slab.loop_past(boxed, false).max(slab.loop_past(grown, true)) - 0.5 * slope.abs() * stack.step);
    }
    if let (Some(foot), Some(top)) = (foot, top) {
        let by = solidcraft_scan::stack::past(foot, slab.low_box).max(solidcraft_scan::stack::past(top, slab.high_box)) - 0.5 * steepest * stack.step;
        if by.max(alone) > WITHIN_SLICES * measures.guard {
            return Ok(LeanSlab::Past(by.max(alone)));
        }
    }
    // What the slab has made so far, to take out again if it is given up part-way.
    let had: Vec<u64> = s.doc.features.iter().map(|f| f.id).collect();
    // Alike loops together, outward in.
    let mut groups: Vec<(usize, i64, Vec<(solidcraft_scan::chain::Outline, bool)>)> = Vec::new();
    for (inside, taper, outline) in loops {
        match groups.iter_mut().find(|g| g.0 == inside && g.1 == taper) {
            Some(g) => g.2.push((outline, true)),
            None => groups.push((inside, taper, vec![(outline, true)])),
        }
    }
    groups.sort_by_key(|g| (g.0, g.1));
    let height = slab.high - slab.low;
    let mut done: Option<(u64, Value)> = None;
    let (mut lines, mut arcs) = (0usize, 0usize);
    let (mut made_outline, mut straightened, mut skipped) = (false, false, Vec::new());
    let mut bodies: Vec<String> = Vec::new();
    for (j, (inside, taper, outlines)) in groups.into_iter().enumerate() {
        let id = open_sketch(s, &stack.plane_at(slab.low), &format!("Slab Section {} Part {}", k + 1, j + 1))?;
        let mut added = super::super::section::Added::default();
        if let Err(e) = super::super::super::sketch_store::update(s, id, |_, _, sk| super::super::section::draw(sk, &outlines, &mut added)) {
            let _ = run(s, "sketch.cancel", json!({}));
            return Err(e);
        }
        if super::super::section::finish_dimensioned(s, true, None).is_err() && super::super::super::sketch_store::active(s).is_some() {
            run(s, "sketch.finish", json!({}))?;
        }
        // The slab's own bodies once its first outline made them (several where its outlines
        // are apart), else the body it builds into.
        let into: Vec<String> = if bodies.is_empty() { vec![target.to_owned()] } else { bodies.clone() };
        let operation = match (inside % 2 == 1, made_outline) {
            (true, _) => json!({"operation": "cut", "targets": into}),
            (false, false) => first.clone(),
            (false, true) => json!({"operation": "join", "targets": into}),
        };
        let extrude = |taper: i64| {
            json!({"sketch": id, "distance": height, "direction": "positive", "taper": format!("{} deg", taper as f64 / 100.0),
                "corner": "preserve_curvature", "name": format!("Stacked Extrudes from Scan {} Part {}", k + 1, j + 1)})
        };
        // Loops the kernel will not taper (a wheel's spokes, 2026-11-29: "refused the joined
        // surface") are built straight, as a slab that does not lean is.
        let feature = match feature_or_take_back(s, "solid.extrude", merged(extrude(taper), operation.clone())) {
            Err(_) if taper != 0 => {
                // Straight, the outlines cut at the slab's foot run its whole height: held to the
                // scan's own loops at its high end, as the tapered ones were. Past them, the slab
                // is given up whole (what it made taken out) and built from its slices instead: a
                // wheel's lip, its taper refused, stood 0.9 mm past the scan at its top built
                // straight from its foot (2026-12-02).
                let by = outlines
                    .iter()
                    .filter(|_| inside % 2 == 0)
                    .filter_map(|(outline, _)| outline_box(outline))
                    .map(|boxed| slab.loop_past(boxed, true))
                    .fold(0.0, f64::max);
                if by > WITHIN_SLICES * measures.guard {
                    let made: Vec<u64> = s.doc.features.iter().map(|f| f.id).filter(|id| !had.contains(id)).collect();
                    for id in made.into_iter().rev() {
                        let _ = run(s, "timeline.delete", json!({"feature": id}));
                    }
                    return Ok(LeanSlab::Past(by));
                }
                straightened = true;
                feature_or_take_back(s, "solid.extrude", merged(extrude(0), operation))
            }
            done => done,
        };
        let feature = match feature {
            Ok(feature) => feature,
            // Nothing of the slab built yet: it is built the straight way instead.
            Err(_) if j == 0 => {
                let _ = run(s, "timeline.delete", json!({"feature": id}));
                return Ok(LeanSlab::Refused);
            }
            // A later part (a hole, a boss) left out and said, the rest kept.
            Err(_) => {
                let _ = run(s, "timeline.delete", json!({"feature": id}));
                skipped.push(j + 1);
                continue;
            }
        };
        if inside % 2 == 0 && !made_outline {
            bodies = created(&feature);
            if bodies.is_empty() {
                bodies.push(target.to_owned());
            }
        }
        made_outline |= inside % 2 == 0;
        lines += added.lines;
        arcs += added.arcs + added.circles;
        done = Some((id, feature));
    }
    Ok(match done {
        Some((sketch, feature)) => LeanSlab::Built(Leaned { sketch, feature, lines, arcs, straightened, skipped, bodies }),
        None => LeanSlab::Empty,
    })
}

/// The feature command `command` run with `params`, and when the kernel refuses it, the feature
/// it added taken out of the timeline again. A feature the kernel refuses stays in the design, failed, with the
/// error returned (a command run on its own is undone whole); a step that goes on another way
/// after a refusal must take it out: Stacked Extrudes from Scan left 12 failed extrudes in a wheel's timeline, the
/// tapered tries of slabs it then built straight, and the design would not save (2026-11-30).
pub(super) fn feature_or_take_back(s: &mut Session, command: &str, params: Value) -> Result<Value> {
    let before: Vec<u64> = s.doc.features.iter().map(|f| f.id).collect();
    run(s, command, params).inspect_err(|_| {
        let added: Vec<u64> = s.doc.features.iter().map(|f| f.id).filter(|id| !before.contains(id)).collect();
        for id in added.into_iter().rev() {
            let _ = run(s, "timeline.delete", json!({"feature": id}));
        }
    })
}

/// A leaning slab is built from its cut this share of a slice above its low end.
const CUT_ABOVE_LOW: f64 = 0.1;

/// The normals of this many of Find All's largest planes are tried as ways to stack a part with
/// no axis, besides the ways its walls stand.
const STACK_PLANES: usize = 3;

/// A piece apart from the body under this share of its volume is a speck, taken away.
const SPECK_SHARE: f64 = 0.01;

/// The profiles of sketch `id` that are material in the section `rings` (the cut's closed loops,
/// in the sketch's own coordinates): a point inside the profile lies inside an odd number of
/// them, as [`solidcraft_scan::stack`] counts a slice's area. Read off the cut itself, not off
/// which profile's outline is another's hole: where fitted curves cross (a wheel's lip a slice
/// grazes, 2026-11-29) no outline matches a hole, every profile read as material, and the whole
/// slice was extruded, a lid over the wheel. Profiles under `least` mm² are left out.
pub(super) fn material_in_section(s: &mut Session, id: u64, rings: &[Vec<Vec2>], least: f64) -> Vec<usize> {
    if s.model.state().sketch(id).is_none_or(|k| k.profiles.is_empty()) {
        s.refresh();
    }
    let state = s.model.state();
    let Some(sketch) = state.sketch(id) else { return Vec::new() };
    sketch
        .profiles
        .iter()
        .enumerate()
        .filter(|(_, profile)| profile.area >= least)
        .filter(|(_, profile)| {
            let at = profile.region.interior_point();
            rings.iter().filter(|ring| solidcraft_scan::profile::contains(ring, at)).count() % 2 == 1
        })
        .map(|(k, _)| k)
        .collect()
}

/// The bodies a feature's reply says it made.
fn created(feature: &Value) -> Vec<String> {
    feature
        .get("created_bodies")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Of `pieces` (each with the slab it was built from, when known), those under [`SPECK_SHARE`]
/// of the whole stack's volume that no chain of touching pieces holds to `solid` (built from slab
/// `solid.1`) or to a larger piece: a sliver of a lip a slice grazed, with nothing under it. Two
/// pieces touch when their exact boxes meet and the kernel's union of them is one piece; only
/// pieces of one slab (its steps) or of neighbouring slabs can, so only those are tried (a piece whose slab is not known is
/// tried against every other). A union the kernel cannot make counts as touching: material is
/// kept, never taken away on a doubt. Decided by boxes alone, a wheel's slivers by its lip were all
/// kept: every slab is a ring, and a ring's box holds the whole disc (2026-11-30: the stack 4 mm
/// past the scan).
fn specks(s: &Session, solid: (&str, usize), pieces: &[(String, Option<usize>)]) -> Vec<String> {
    struct Piece<'a> {
        name: &'a str,
        slab: Option<usize>,
        body: &'a solidcraft_kernel::Body,
        volume: f64,
    }
    let state = s.model.state();
    let all: Vec<Piece<'_>> = std::iter::once((solid.0, Some(solid.1)))
        .chain(pieces.iter().map(|(name, slab)| (name.as_str(), *slab)))
        .filter_map(|(name, slab)| {
            let body = &state.body(name)?.body;
            let volume = solidcraft_kernel::measure(body).ok()?.volume;
            Some(Piece { name, slab, body, volume })
        })
        .collect();
    let total: f64 = all.iter().map(|p| p.volume.max(0.0)).sum();
    let mut held: Vec<bool> = all.iter().map(|p| p.name == solid.0 || p.volume >= SPECK_SHARE * total).collect();
    let near = |a: &Piece<'_>, b: &Piece<'_>| match (a.slab, b.slab) {
        (Some(x), Some(y)) => x.abs_diff(y) <= 1,
        _ => true,
    };
    let touch = |a: &Piece<'_>, b: &Piece<'_>| {
        if solidcraft_kernel::apart(a.body, b.body).unwrap_or(false) {
            return false;
        }
        match solidcraft_kernel::boolean(a.body, b.body, solidcraft_kernel::BoolOp::Union) {
            Ok(Some(union)) => union.lumps().map_or(true, |lumps| lumps.len() == 1),
            _ => true,
        }
    };
    // Held grows from the body and the larger pieces, a round at a time, until a round adds none.
    let mut tried: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    loop {
        let mut grew = false;
        for i in 0..all.len() {
            if held[i] {
                continue;
            }
            for j in 0..all.len() {
                if held[j] && near(&all[i], &all[j]) && tried.insert((i, j)) && touch(&all[i], &all[j]) {
                    held[i] = true;
                    grew = true;
                    break;
                }
            }
        }
        if !grew {
            break;
        }
    }
    all.iter().zip(held).filter(|(_, held)| !held).map(|(p, _)| p.name.to_owned()).collect()
}

/// Loft from Scan: each section sketched as a closed spline through its points, lofted in order.
pub(super) fn loft_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.loft_it";
    let view = view(s, p, cmd, false)?;
    let loft =
        view.reading().loft.clone().ok_or_else(|| {
            bad(cmd, "Reconstruct reads no lofted part: the part is read as prisms or turned, or a slice of it is not one closed loop")
        })?;
    let (operation, solid, how) = into_params(s, &view.found.scan, p, cmd)?;
    let mut sketches = Vec::new();
    for (k, section) in loft.sections.iter().enumerate() {
        let id = open_sketch(s, &section.plane, &format!("Loft Section {}", k + 1))?;
        let points: Vec<[f64; 2]> = section.points.iter().map(|q: &Vec2| [q.x, q.y]).collect();
        // The spline's points are held where the scan has them, not each given two sizes of its
        // own (72 to a section, none of them a number of the design): what a section measures is
        // in Reconstruct's `loft.stations`.
        if let Err(e) = run(s, "sketch.spline.fit_point", json!({"points": points, "periodic": true})) {
            let _ = run(s, "sketch.cancel", json!({}));
            return Err(e);
        }
        super::super::super::sketch_store::update(s, id, |_, _, sk| {
            for point in 1..sk.points.len() {
                sk.add_constraint(solidcraft_sketch::ConstraintKind::Fix { p: point }, None)?;
            }
            Ok(())
        })?;
        run(s, "sketch.finish", json!({}))?;
        sketches.push(json!({"sketch": id}));
    }
    let feature = run(s, "solid.loft", merged(json!({"sections": sketches, "name": "Loft from Scan"}), operation))
        .map_err(|e| super::super::refusal::refused(cmd, "the kernel could not loft the sections the scan gives", &e.to_string()))?;
    let length = loft_of(&loft).length;
    built(&view, None, feature, solid, how, Some(length), 0, 0)
}

/// Pipe from Scan: the path sketched (lines and arcs in the path's plane) and the bar swept along it.
pub(super) fn pipe_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.pipe_it";
    let view = view(s, p, cmd, false)?;
    let pipe = view.reading().pipe.clone().ok_or_else(|| bad(cmd, "Reconstruct reads no bar bent along a flat path"))?;
    let (operation, solid, how) = into_params(s, &view.found.scan, p, cmd)?;
    let (x, y) = {
        let first = pipe.pieces.first().map(|k| k.ends()).ok_or_else(|| bad(cmd, "the path has no piece"))?;
        let x = (first.1 - first.0).normalized().or_else(|| pipe.normal.any_perp().normalized()).unwrap_or(Vec3::X);
        (x, pipe.normal.cross(x))
    };
    let plane = Plane { origin: pipe.origin, x, y };
    let sketch = open_sketch(s, &plane, "Pipe Path")?;
    let path = drawing(s, |s| {
        let mut ids = Vec::new();
        for piece in &pipe.pieces {
            let drawn = match *piece {
                Piece::Line { from, to } => run(s, "sketch.line", json!({"points": [in_plane(&plane, from), in_plane(&plane, to)]}))?,
                Piece::Arc { centre, from, to, clockwise } => run(
                    s,
                    "sketch.arc.center_point",
                    json!({"center": in_plane(&plane, centre), "start": in_plane(&plane, from), "end": in_plane(&plane, to), "clockwise": clockwise}),
                )?,
            };
            ids.extend(curves(&drawn));
        }
        Ok(ids)
    })?;
    let lines = pipe.pieces.iter().filter(|k| matches!(k, Piece::Line { .. })).count();
    let feature = run(
        s,
        "solid.pipe",
        merged(json!({"path_sketch": sketch, "path": path, "diameter": format!("{} mm", 2.0 * pipe.radius), "name": "Pipe from Scan"}), operation),
    )
    .map_err(|e| super::super::refusal::refused(cmd, "the kernel could not sweep the bar along the path the scan gives", &e.to_string()))?;
    built(&view, Some(sketch), feature, solid, how, Some(pipe_of(&pipe).length), lines, pipe.pieces.len() - lines)
}

/// The fit points of a tube's spline: its path's points no nearer than its radius to the one
/// kept before (a bend's points every 15° are many more than its curve needs), both ends kept.
fn tube_points(tube: &solidcraft_scan::tubes::Tube) -> Vec<Vec3> {
    let mut kept: Vec<Vec3> = Vec::new();
    for &p in &tube.path {
        if kept.last().is_none_or(|q| q.dist(p) >= tube.radius) {
            kept.push(p);
        }
    }
    if let (Some(&end), Some(last)) = (tube.path.last(), kept.last_mut())
        && *last != end
    {
        // the end itself, in place of a point nearer than the radius to it
        if kept.len() > 2 && kept[kept.len() - 2].dist(end) < 2.0 * tube.radius {
            if let Some(l) = kept.last_mut() {
                *l = end;
            }
        } else {
            kept.push(end);
        }
    }
    kept
}

/// Tubes from Scan: each tube's path as a tube is bent (straight between its corners, an arc of its bend
/// radius round each; a 3D spline through points along its axis where the corners crowd), in a sketch of its own,
/// and the tube's circle swept along it, the first into the body asked (or a new one), the rest
/// joined to it. A tube the kernel cannot sweep is left out and named in the note.
pub(super) fn tubes_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.tubes_it";
    let view = view(s, p, cmd, false)?;
    let tubes = view.reading().tubes.clone();
    if tubes.is_empty() {
        return Err(bad(cmd, "Reconstruct reads no round tube bent through space"));
    }
    let (operation, solid, how) = into_params(s, &view.found.scan, p, cmd)?;
    let (mut feature, mut sketch, mut swept, mut length, mut made) = (Value::Null, None, 0, 0.0, false);
    let mut failed: Vec<String> = Vec::new();
    for (k, tube) in tubes.iter().enumerate() {
        let points = tube_points(tube);
        let (Some(&a), Some(&b)) = (points.first(), points.get(1)) else { continue };
        let x = (b - a).normalized().unwrap_or(Vec3::X);
        let y = x.any_perp().normalized().unwrap_or(Vec3::Y);
        let id = open_sketch(s, &Plane { origin: a, x, y }, &format!("Tube {} Path", k + 1))?;
        let drawn = (|| -> Result<Vec<String>> {
            run(s, "sketch.options", json!({"sketch_3d": true}))?;
            let mut path = Vec::new();
            match tube.path_pieces() {
                // As a tube is bent: straight between its corners, an arc of the bend's radius
                // round each.
                Some(pieces) => {
                    for piece in pieces {
                        let drawn = match piece {
                            PathPiece::Line(a, b) => run(s, "sketch.line3d", json!({"points": [at(a), at(b)]}))?,
                            PathPiece::Arc(a, m, b) => run(s, "sketch.arc3d", json!({"start": at(a), "through": at(m), "end": at(b)}))?,
                        };
                        path.extend(curves(&drawn));
                    }
                }
                // Corners too crowded for its bends: a curve through the points along its axis.
                None => path.extend(curves(&run(s, "sketch.spline3d", json!({"points": points.iter().map(|q| at(*q)).collect::<Vec<_>>()}))?)),
            }
            run(s, "sketch.finish", json!({}))?;
            Ok(path)
        })();
        let path = match drawn {
            Ok(path) => path,
            Err(e) => {
                let _ = run(s, "sketch.cancel", json!({}));
                failed.push(format!("tube {}: {e}", k + 1));
                continue;
            }
        };
        // The first tube made into the body asked; the rest joined to it.
        let op = if made { json!({"operation": "join", "targets": [solid]}) } else { operation.clone() };
        match run(
            s,
            "solid.pipe",
            merged(json!({"path_sketch": id, "path": path, "diameter": format!("{} mm", 2.0 * tube.radius), "name": format!("Tube {}", k + 1)}), op),
        ) {
            Ok(done) => {
                (feature, sketch, made) = (done, Some(id), true);
                swept += 1;
                length += tube.length;
            }
            Err(e) => failed.push(format!("tube {}: {e}", k + 1)),
        }
    }
    if swept == 0 {
        return Err(super::super::refusal::refused(cmd, "the kernel could not sweep any tube the scan gives", &failed.join("; ")));
    }
    let mut out = built(&view, sketch, feature, solid, how, Some(length), 0, 0)?;
    if let Some(map) = out.as_object_mut() {
        map.insert("count".into(), json!(swept));
        if !failed.is_empty() {
            map.insert("note".into(), json!(format!("{} of {} tubes swept; not swept: {}", swept, tubes.len(), failed.join("; "))));
        }
    }
    Ok(out)
}

/// A tube as the reply lists it.
pub(super) fn tube_of(t: &solidcraft_scan::tubes::Tube) -> ScanTube {
    ScanTube {
        diameter: 2.0 * t.radius,
        length: t.length,
        start: at(t.path.first().copied().unwrap_or(Vec3::ZERO)),
        end: at(t.path.last().copied().unwrap_or(Vec3::ZERO)),
        bends: t.bends,
        straights: t.straights,
        faces: t.faces.iter().copied().collect(),
    }
}

/// Coil from Scan: the wire's section sketched where it starts, on the plane through the axis, and
/// wound with Coil at the pitch and turns read.
pub(super) fn coil_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.coil_it";
    let view = view(s, p, cmd, false)?;
    let coil = view.reading().coil.clone().ok_or_else(|| bad(cmd, "Reconstruct reads no coil spring"))?;
    let (operation, solid, how) = into_params(s, &view.found.scan, p, cmd)?;
    let plane = Plane { origin: coil.base, x: coil.start, y: coil.axis };
    let sketch = open_sketch(s, &plane, "Coil Section")?;
    drawing(s, |s| run(s, "sketch.circle.center", json!({"center": [0.5 * coil.diameter, 0.0], "radius": 0.5 * coil.wire})))?;
    let feature = run(
        s,
        "solid.coil",
        merged(
            json!({"sketch": sketch, "base": at(coil.base), "axis": at(coil.axis), "pitch": format!("{} mm", coil.pitch), "revolutions": coil.turns,
                "clockwise": coil.clockwise, "name": "Coil from Scan"}),
            operation,
        ),
    )
    .map_err(|e| super::super::refusal::refused(cmd, "the kernel could not wind the coil the scan shows", &e.to_string()))?;
    built(&view, Some(sketch), feature, solid, how, Some(coil.pitch * coil.turns), 0, 1)
}

/// A thread cut is in phase with the scan's when their phases are this near (radians: 0.012 mm
/// along a 1.5 mm pitch). A scan with 0.01 mm of noise in 0.2 mm triangles reads 0.02 rad off the
/// thread it was made from, so a nearer turn follows the noise.
const PHASE_HELD: f64 = 0.05;
/// Rays a pitch along the axis that Thread from Scan reads its blank's teeth with.
const PHASE_RAYS_A_PITCH: f64 = 24.0;
/// Rays round the axis at each step along it that Thread from Scan reads its blank's teeth with.
const PHASE_RAY_ANGLES: usize = 24;

/// ISO 261's diameters of metric screw threads (first, second and third choice), mm.
const METRIC_SIZES: [f64; 38] = [
    1.0, 1.2, 1.4, 1.6, 1.8, 2.0, 2.2, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 27.0,
    30.0, 33.0, 36.0, 39.0, 42.0, 45.0, 48.0, 52.0, 56.0, 60.0, 64.0,
];
/// ISO 261's pitches, coarse and fine, mm.
const METRIC_PITCHES: [f64; 24] =
    [0.2, 0.25, 0.3, 0.35, 0.4, 0.45, 0.5, 0.6, 0.7, 0.75, 0.8, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 5.5, 6.0];

/// The ISO metric size a thread read off a scan is (`M10x1.5`): the nearest diameter within 3 %
/// (at least 0.15 mm) of its major diameter (a shank's crests, a bore's roots), the nearest pitch
/// within 5 %. A thread's crests are flattened and its scan's sag rounds them, so its major
/// diameter reads a little under the size. `None` when no size is that near.
pub(super) fn metric_designation(t: &solidcraft_scan::coil::Thread) -> Option<String> {
    let (d, p) = metric_size(t)?;
    let number = |x: f64| if x.fract() == 0.0 { format!("{x:.0}") } else { format!("{x}") };
    Some(format!("M{}x{}", number(d), number(p)))
}

/// [`metric_designation`]'s diameter and pitch, mm.
fn metric_size(t: &solidcraft_scan::coil::Thread) -> Option<(f64, f64)> {
    let near = |list: &[f64], v: f64, slack: f64| {
        list.iter().copied().min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).filter(|x| (x - v).abs() <= slack)
    };
    Some((near(&METRIC_SIZES, t.major, (0.03 * t.major).max(0.15))?, near(&METRIC_PITCHES, t.pitch, 0.05 * t.pitch)?))
}

/// The reading's thread as the reply lists it.
pub(super) fn thread_of(t: &solidcraft_scan::coil::Thread) -> ScanThread {
    ScanThread {
        point: at(t.point),
        axis: at(t.axis),
        pitch: t.pitch,
        hand: if t.right { "right" } else { "left" }.into(),
        major: t.major,
        minor: t.minor,
        length: t.to - t.from,
        internal: t.internal,
        designation: metric_designation(t),
        faces: t.faces.iter().copied().collect(),
    }
}

/// Thread from Scan: the thread read cut as a modelled ISO metric thread on the body's cylinder about its
/// axis, from the free end its teeth start at, as long as they run.
pub(super) fn thread_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.thread_it";
    let view = view(s, p, cmd, false)?;
    let thread = view.reading().thread.clone().ok_or_else(|| bad(cmd, "Reconstruct reads no screw thread"))?;
    let designation = metric_designation(&thread).ok_or_else(|| {
        bad(
            cmd,
            format!(
                "the thread reads Ø {:.2} at a pitch of {:.3}, no ISO metric size: cut it with solid.thread and its own designation",
                thread.major, thread.pitch
            ),
        )
    })?;
    let solid = crate::params::str_(p, "into").filter(|b| !b.trim().is_empty()).map_or_else(|| super::built_name(&view.found.scan), str::to_owned);
    // The body's cylinder about the thread's axis, the one the thread is cut on: its own axis
    // and radius, so a blank laid beside it lies on it exactly.
    let (origin, axis, radius) = {
        let state = s.model.state();
        let body = state.body(&solid).ok_or_else(|| bad(cmd, format!("there is no `{solid}` to thread: build the part first")))?;
        body.body
            .record()
            .faces
            .iter()
            .filter_map(|f| match &f.surface {
                solidcraft_kernel::api::record::brep::Surface::Cylinder { frame, radius } => {
                    let [x, y, o] = [frame.x_axis, frame.y_axis, frame.origin].map(|a| Vec3::new(a[0], a[1], a[2]));
                    let along = x.cross(y).normalized()?;
                    let along = if along.dot(thread.axis) < 0.0 { -along } else { along };
                    let off = thread.point - o;
                    (along.dot(thread.axis) >= 0.9994
                        && (off - along * off.dot(along)).len() <= 0.05 * radius
                        && (*radius - 0.5 * thread.major).abs() <= 0.2 * thread.major)
                        .then_some((o, along, *radius))
                }
                _ => None,
            })
            .min_by(|a, b| (a.2 - 0.5 * thread.major).abs().total_cmp(&(b.2 - 0.5 * thread.major).abs()))
            .ok_or_else(|| bad(cmd, format!("`{solid}` has no cylinder about the thread's axis to cut it on: build its shank or bore first")))?
    };
    // Heights along that axis from its origin.
    let shift = (thread.point - origin).dot(axis);
    let (from, to) = (thread.from + shift, thread.to + shift);
    // The free end the teeth start at: the end of the scan along the axis nearer them.
    let (low, high) = {
        let shown = super::super::shown_mesh(s, &view.found.scan).ok_or_else(|| bad(cmd, format!("`{}` is not a scan", view.found.scan)))?;
        shown.positions.iter().map(|q| (*q - origin).dot(axis)).fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), x| (l.min(x), h.max(x)))
    };
    let (start, lo, hi) = if high - to <= from - low { (high, from, high) } else { (low, low, to) };
    let length = hi - lo;
    let on_axis = |h: f64| origin + axis * h;
    let across = axis.any_perp().normalized().unwrap_or(Vec3::X) * radius;
    let hand = if thread.right { "right" } else { "left" };
    let thread_on = |s: &mut Session, face: Vec3, from: Vec3| {
        run(
            s,
            "solid.thread",
            json!({"face": at(face), "designation": designation, "modeled": true, "length": format!("{:.3} mm", length.max(thread.pitch)), "from": at(from), "hand": hand}),
        )
        .map_err(|e| super::super::refusal::refused(cmd, "the kernel could not cut the thread the scan shows", &e.to_string()))
    };
    if thread.internal {
        let feature = thread_on(s, on_axis(0.5 * (lo + hi)) + across, on_axis(start) + across)?;
        return built(&view, None, feature, solid, "thread", Some(length), 0, 0);
    }
    // A shank's thread is cut in a blank of its own, a cylinder of the body's over the stretch,
    // turned about the axis until its teeth lie where the scan's do, and joined: Thread from Scan sets no
    // angle its groove starts at, and cut out of phase it put teeth where the scan has grooves
    // (an exported M10 rebuilt to its volume with half the scan 1 mm off). The body's own
    // material over the stretch (a turned reading revolves the teeth into rings) is cut away
    // first, past the free end.
    let margin = (0.5 * (thread.major - thread.minor)).max(0.5);
    let inside_at = |s: &Session, h: f64| {
        s.model.state().body(&solid).is_some_and(|b| matches!(b.body.classify_point(on_axis(h)), Ok(solidcraft_kernel::PointClass::Inside)))
    };
    // Anywhere along the stretch, its inner end too: a shank read a few tenths into the teeth.
    let inner_end = if start == hi { lo + 0.1 * margin } else { hi - 0.1 * margin };
    if inside_at(s, inner_end) || (1..=5).any(|k| inside_at(s, lo + length * k as f64 / 6.0)) {
        let (from, to) = if start == hi { (lo, hi + margin) } else { (lo - margin, hi) };
        run(
            s,
            "solid.cylinder",
            json!({"radius": radius + margin, "height": to - from, "base": at(on_axis(from)), "axis": at(axis), "operation": "cut", "targets": [solid], "name": "Thread from Scan Clear"}),
        )
        .map_err(|e| super::super::refusal::refused(cmd, "the kernel could not clear the stretch the thread is cut on", &e.to_string()))?;
    }
    let taken: Vec<String> = s.model.state().bodies.iter().map(|b| b.name.clone()).collect();
    let blank = (1..).map(|k| format!("Thread from Scan Blank {k}")).find(|n| !taken.contains(n)).unwrap_or_else(|| "Thread from Scan Blank".into());
    // Begun at the body's own end face nearest the teeth's inner end (a plane square to the axis
    // facing the stretch: the shank's end, or the face the clearing left), exactly, so the two
    // meet face to face: a CAD mesh's prism read ends a few tenths before the teeth, which left the
    // blank a body of its own, and run on into the shank the blank's cylinder lay on the shank's,
    // which the kernel refuses.
    let toward = if start == hi { 1.0 } else { -1.0 };
    let inner = if start == hi { lo } else { hi };
    let end_face = {
        let state = s.model.state();
        state.body(&solid).and_then(|b| {
            b.body
                .record()
                .faces
                .iter()
                .filter_map(|f| match &f.surface {
                    solidcraft_kernel::api::record::brep::Surface::Plane { origin: o, u_axis, v_axis } => {
                        let [o, u, v] = [*o, *u_axis, *v_axis].map(|a| Vec3::new(a[0], a[1], a[2]));
                        let n = u.cross(v).normalized()?;
                        (n.dot(axis).abs() >= 0.9999).then(|| (o - origin).dot(axis))
                    }
                    _ => None,
                })
                .filter(|h| (h - inner) * toward <= margin && (inner - h) * toward <= 3.0 * margin)
                .min_by(|a, b| (a - inner).abs().total_cmp(&(b - inner).abs()))
        })
    };
    let base_at = end_face.unwrap_or(inner);
    let (base, height) = if start == hi { (base_at, hi - base_at) } else { (lo, base_at - lo) };
    // Its teeth where the scan's are: the blank threaded, then turned about the axis by the
    // difference of the two phases (Thread from Scan sets no angle its groove starts at: neither the
    // points it is given nor a turned blank cylinder move it), each read at the pitch cut (the
    // scan's own reads a little off it: 1.4933 for an M10 x 1.5, which over ten turns moves the
    // phase by a third of a radian, the more the further its points lie from the middle) over one
    // stretch, a pitch in from each end of the teeth. Measured again after the turn, and turned
    // back twice as far when it went the wrong way round (the phase is read in its own frame, the
    // turn in the design's).
    let pitch = metric_size(&thread).map_or(thread.pitch, |(_, p)| p);
    let teeth_only = |samples: Vec<(Vec3, f64)>| -> Vec<(Vec3, f64)> {
        samples
            .into_iter()
            .filter(|(q, _)| {
                let h = (*q - thread.point).dot(thread.axis);
                h >= thread.from + pitch && h <= thread.to - pitch
            })
            .collect()
    };
    let scan_phase = super::super::with_shown(s, &view.found.scan, |positions, triangles| {
        solidcraft_scan::coil::tooth_phase(
            &teeth_only(solidcraft_scan::coil::triangle_samples(positions, triangles)),
            thread.point,
            thread.axis,
            pitch,
            thread.right,
            0.5 * thread.minor,
            0.5 * thread.major,
        )
    })
    .flatten();
    // The blank's teeth read on its exact faces: rays in toward the axis over two pitches in the
    // middle of the stretch, each hit a point of the flanks (a step of a ray in angle and a step
    // along the axis cover alike areas of either flank, so the points weigh alike).
    let phase_of = |s: &Session| {
        let state = s.model.state();
        let body = &state.body(&blank)?.body;
        let (u, v) = (thread.axis.any_perp().normalized()?, thread.axis.cross(thread.axis.any_perp()).normalized()?);
        let outside = 0.5 * thread.major + margin;
        let middle = 0.5 * (thread.from + thread.to);
        let (low, high) = ((middle - pitch).max(thread.from + pitch), (middle + pitch).min(thread.to - pitch));
        let steps = ((high - low) / pitch * PHASE_RAYS_A_PITCH).ceil().max(1.0) as usize;
        let samples: Vec<(Vec3, f64)> = (0..=steps)
            .flat_map(|i| (0..PHASE_RAY_ANGLES).map(move |k| (i, k)))
            .filter_map(|(i, k)| {
                let turn = std::f64::consts::TAU * k as f64 / PHASE_RAY_ANGLES as f64;
                let out = u * turn.det_cos() + v * turn.det_sin();
                let from = thread.point + thread.axis * (low + (high - low) * i as f64 / steps as f64) + out * outside;
                let (d, _) = body.raycast_face(from, -out)?;
                (d < outside).then(|| (from - out * d, 1.0))
            })
            .collect();
        solidcraft_scan::coil::tooth_phase(&samples, thread.point, thread.axis, pitch, thread.right, 0.5 * thread.minor, 0.5 * thread.major)
    };
    let apart = |a: f64, b: f64| {
        let d = (a - b).rem_euclid(std::f64::consts::TAU);
        d.min(std::f64::consts::TAU - d)
    };
    run(
        s,
        "solid.cylinder",
        json!({"radius": radius, "height": height, "base": at(on_axis(base)), "axis": at(axis), "body_name": blank, "name": "Thread from Scan Blank"}),
    )
    .map_err(|e| super::super::refusal::refused(cmd, "the kernel could not lay the blank the thread is cut in", &e.to_string()))?;
    let feature = thread_on(s, on_axis(0.5 * (lo + hi)) + across, on_axis(start) + across)?;
    let turn_by = |s: &mut Session, angle: f64| -> Result<()> {
        // About the body's own axis, the one the blank was laid on, not the scan's reading of it
        // (a few microns and microradians off): turned about that, the blank's cylinder left the
        // shank's by as much, and the join of two all but coincident cylinders was refused.
        run(s, "solid.move", json!({"bodies": [blank], "axis": at(axis), "angle": angle.to_degrees(), "origin": at(origin)}))?;
        Ok(())
    };
    let join =
        |s: &mut Session| run(s, "solid.combine", json!({"operation": "join", "target": solid, "tools": [blank], "name": "Thread from Scan Join"}));
    let unturned = s.checkpoint();
    let mut turned = false;
    if let (Some(cut), Some(want)) = (phase_of(s), scan_phase) {
        let turn = cut - want;
        if apart(cut, want) > PHASE_HELD {
            turn_by(s, turn)?;
            turned = true;
            // Turned the wrong way round, the teeth are about twice as far off as before; the
            // right way, as near as the scan and the rays read them (a hundredth of a radian).
            if phase_of(s).is_some_and(|now| apart(now, want) > 0.5 * apart(cut, want)) {
                turn_by(s, -2.0 * turn)?;
            }
        }
    }
    // A turned blank meets the body's end face in a join the kernel sometimes refuses (an M10 x
    // 1.5 blank turned 0.05, 0.1 or 0.22 rad was refused, 0.42 joined): then it is joined as it
    // was cut, its teeth where the kernel started them, rather than not at all.
    let joined = match join(s) {
        Err(_) if turned => {
            s.restore_checkpoint(unturned)?;
            join(s)
        }
        done => done,
    };
    joined.map_err(|e| super::super::refusal::refused(cmd, "the kernel could not join the threaded stretch to the body", &e.to_string()))?;
    built(&view, None, feature, solid, "thread", Some(length), 0, 0)
}
