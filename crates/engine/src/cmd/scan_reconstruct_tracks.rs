//! Stacked Extrudes from Scan's features: the part built from its tracks ([`solidcraft_scan::tracks`]), one
//! feature for each loop of the scan's slices for as long as it lasts. An outline is sketched
//! once, where its walls run straight, and extruded both ways from there to its two ends,
//! tapered by its draft; a hole or a pocket is the same, cut; a loop that is a circle whose
//! radius is in no line (a dome, a spherical seat) is its radius at each height, revolved. The
//! rounds its walls end in are fillets of the radius read, each kept where the kernel builds it.

use cad_geom::det::DetMath as _;
use cad_values::{Plane, Vec2, Vec3};
use serde_json::{Value, json};
use solidcraft_geom::prelude::*;
use solidcraft_scan::chain::{Outline, Piece};
use solidcraft_scan::stack::Stack;
use solidcraft_scan::tracks::{Form, Track, Tracks};

use super::shapes::{curves, drawing, feature_or_take_back, open_sketch};
use super::{View, at, merged, run};
use crate::{Result, Session};

/// What the tracks built.
pub(super) struct Tracked {
    pub sketch: u64,
    pub feature: Value,
    pub lines: usize,
    pub arcs: usize,
    /// The heights of the outlines built, together.
    pub depth: f64,
    pub note: String,
}

/// A round is at most this share of its wall's height: the two at a wall's ends leave some wall.
const MOST_ROUND: f64 = 0.45;

/// The closed run of the cut at a track's middle slice that is the track's loop: of its kind
/// (inside as many others, odd or even), the nearest by its middle and its size.
fn loop_of<'a>(runs: &'a [solidcraft_scan::section::Run], track: &Track, least: f64) -> Option<&'a solidcraft_scan::section::Run> {
    let long = |r: &solidcraft_scan::section::Run| r.points.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() > least;
    let closed: Vec<&solidcraft_scan::section::Run> = runs.iter().filter(|r| r.closed && r.points.len() >= 3 && long(r)).collect();
    let mut best: Option<(f64, &solidcraft_scan::section::Run)> = None;
    for (i, run) in closed.iter().enumerate() {
        let first = *run.points.first()?;
        let inside = closed.iter().enumerate().filter(|&(j, other)| j != i && solidcraft_scan::profile::contains(&other.points, first)).count();
        if inside % 2 != track.depth % 2 {
            continue;
        }
        let centre = run.points.iter().fold(Vec2::new(0.0, 0.0), |sum, p| sum + *p) / run.points.len() as f64;
        let area = 0.5 * solidcraft_scan::profile::area(&run.points).abs();
        let unlike = centre.dist(track.centre) + (area.sqrt() - track.area.sqrt()).abs();
        if best.as_ref().is_none_or(|(least, _)| unlike < *least) {
            best = Some((unlike, run));
        }
    }
    // The track's own loop, not the nearest other: within a tenth of its size.
    best.filter(|(unlike, _)| *unlike <= 0.1 * track.area.sqrt()).map(|(_, run)| run)
}

/// A point on each piece of an outline, halfway along it.
fn piece_middles(outline: &Outline) -> Vec<Vec2> {
    match outline {
        Outline::Circle { center, radius } => vec![*center + Vec2::new(*radius, 0.0)],
        Outline::Chain(pieces) => pieces
            .iter()
            .map(|piece| match *piece {
                Piece::Line { from, to } => (from + to) / 2.0,
                Piece::Arc { center, radius, from, to, ccw } => {
                    let (a, b) = ((from - center).angle(), (to - center).angle());
                    let turn = if ccw { (b - a).rem_euclid(std::f64::consts::TAU) } else { -(a - b).rem_euclid(std::f64::consts::TAU) };
                    let mid = a + 0.5 * turn;
                    center + Vec2::new(mid.det_cos(), mid.det_sin()) * radius
                }
            })
            .collect(),
    }
}

/// One track built: its sketch, its feature's reply, what was drawn, and its outline in the
/// stack's plane (none for a turned one).
struct Built {
    sketch: u64,
    feature: Value,
    lines: usize,
    arcs: usize,
    outline: Option<Outline>,
    /// A drafted track the kernel would not taper, built square: the draft read and why not.
    square: Option<(f64, String)>,
    /// A drafted track built as two tapered extrudes from its sketch, one each way.
    in_halves: bool,
    /// A turned track's profile: fitted again to the whole part, or why not.
    refit: Option<String>,
    /// A turned track's axis (where it crosses the stack's plane) and the profile it was built
    /// from (along the stack, out from the axis).
    turn: Option<(Vec3, Vec<(f64, f64)>)>,
}

/// The sketch being drawn finished, dimensioned where it can be.
fn finish(s: &mut Session) -> Result<()> {
    if super::super::section::finish_dimensioned(s, true, None).is_err() && super::super::super::sketch_store::active(s).is_some() {
        run(s, "sketch.finish", json!({}))?;
    }
    Ok(())
}

/// `outlines` drawn in a new sketch on `plane`; the sketch and what was drawn.
fn sketched(s: &mut Session, plane: &Plane, name: &str, outlines: &[(Outline, bool)]) -> Result<(u64, usize, usize)> {
    let id = open_sketch(s, plane, name)?;
    let mut added = super::super::section::Added::default();
    if let Err(e) = super::super::super::sketch_store::update(s, id, |_, _, sk| super::super::section::draw(sk, outlines, &mut added)) {
        let _ = run(s, "sketch.cancel", json!({}));
        return Err(e);
    }
    finish(s)?;
    Ok((id, added.lines, added.arcs + added.circles))
}

/// A track whose walls run in a line: its loop cut at its middle slice, sketched there and
/// extruded up to its high end and down to its low end, tapered each way by its draft (straight
/// where the kernel will not taper it). `None` when the cut has no such loop or the kernel
/// extrudes it neither way.
#[allow(clippy::too_many_arguments)]
fn straight(
    s: &mut Session,
    view: &View,
    scan: &str,
    stack: &Stack,
    track: &Track,
    slope: f64,
    measures: &solidcraft_scan::budget::Measures,
    name: &str,
    operation: &Value,
    depth_name: Option<&str>,
) -> Result<Option<Built>> {
    let tolerance = measures.form;
    let runs = super::super::with_shown(s, scan, |pos, tri| solidcraft_scan::section::section(&view.scan(pos, tri), &stack.plane_at(track.middle)))
        .unwrap_or_default();
    let Some(run_) = loop_of(&runs, track, measures.speck) else { return Ok(None) };
    let Some((outline, closed)) = super::super::section::fitted(std::slice::from_ref(run_), tolerance).into_iter().next() else { return Ok(None) };
    let (id, lines, arcs) = sketched(s, &stack.plane_at(track.middle), name, &[(outline.clone(), closed)])?;
    let (up, down) = (track.high - track.middle, track.middle - track.low);
    // The depth below the sketch plane, as the named value it shares with pockets alike, if any.
    let below = || depth_name.map_or_else(|| json!(down), |n| json!(n));
    // A wall that leans less than the tolerance from end to end is built square.
    let degrees = if (slope * (track.high - track.low)).abs() > tolerance { (slope.det_atan().to_degrees() * 100.0).round() / 100.0 } else { 0.0 };
    let extrude = |degrees: f64| {
        let mut ask = json!({"sketch": id, "distance": up.max(1e-6), "direction": "positive", "name": name});
        if down > 1e-6 {
            ask["distance2"] = below();
        }
        if degrees != 0.0 {
            ask["taper"] = json!(format!("{degrees} deg"));
            ask["taper2"] = json!(format!("{} deg", -degrees));
            ask["corner"] = json!("preserve_curvature");
        }
        merged(ask, operation.clone())
    };
    // The same walls as two extrudes from the sketch, one each way, each tapered from its own
    // start: the kernel tapers a profile with a corner at an arc from the profile's plane, and
    // refuses it only where one extrude runs both ways from it (a cast flange, 2026-12-08: ten
    // drafted loops of nineteen). The second half joins or cuts what the first did.
    let halves = |s: &mut Session| -> Result<Value> {
        let one = |distance: Value, direction: &str, degrees: f64, name: String, operation: Value| {
            merged(
                json!({"sketch": id, "distance": distance, "direction": direction, "name": name, "taper": format!("{degrees} deg"), "corner": "preserve_curvature"}),
                operation,
            )
        };
        let first = feature_or_take_back(s, "solid.extrude", one(json!(up.max(1e-6)), "positive", degrees, name.to_owned(), operation.clone()))?;
        let again = match operation.get("operation").and_then(Value::as_str) {
            Some("new") => first
                .get("created_bodies")
                .and_then(Value::as_array)
                .and_then(|made| made.first())
                .map(|body| json!({"operation": "join", "targets": [body]})),
            _ => Some(operation.clone()),
        };
        let second = again
            .ok_or_else(|| crate::EngineError::Other("the first half made no body".into()))
            .and_then(|again| feature_or_take_back(s, "solid.extrude", one(below(), "negative", -degrees, format!("{name} Down"), again)));
        if let Err(e) = second {
            if let Some(feature) = first.get("feature").and_then(Value::as_u64) {
                let _ = run(s, "timeline.delete", json!({"feature": feature}));
            }
            return Err(e);
        }
        Ok(first)
    };
    let (mut square, mut in_halves) = (None, false);
    let feature = match feature_or_take_back(s, "solid.extrude", extrude(degrees)) {
        Err(e) if degrees != 0.0 => match if down > 1e-6 { halves(s) } else { Err(crate::EngineError::Other("one way only".into())) } {
            Ok(feature) => {
                in_halves = true;
                Ok(feature)
            }
            Err(_) => {
                square = Some((degrees, e.to_string()));
                feature_or_take_back(s, "solid.extrude", extrude(0.0))
            }
        },
        done => done,
    };
    match feature {
        Ok(feature) => Ok(Some(Built { sketch: id, feature, lines, arcs, outline: Some(outline), square, in_halves, refit: None, turn: None })),
        Err(_) => {
            let _ = run(s, "timeline.delete", json!({"feature": id}));
            Ok(None)
        }
    }
}

/// How far (in tolerances) a turned track's slice radius may be from the radius the scan that goes
/// round has there, to be read again from it ([`solidcraft_scan::turned_fit::round_radii`]).
const ROUND_REACH: f64 = 10.0;

/// A turned track: its radius at each height as a closed profile against its axis, sketched on
/// a plane through the axis and revolved. `None` when the profile fits no outline or the kernel
/// will not revolve it.
#[allow(clippy::too_many_arguments)]
fn turned(
    s: &mut Session,
    view: &View,
    scan: &str,
    stack: &Stack,
    centre: Vec2,
    profile: &[(f64, f64)],
    tolerance: f64,
    name: &str,
    operation: &Value,
) -> Result<Option<Built>> {
    // The radii read again on the scan that goes round the turn: a slice that takes in ribs or
    // pockets round a boss gives a short radius (a cast bracket's boss, 1.2 mm at its foot). As
    // the slices gave them where that profile builds nothing.
    // The axis through the middle of the track's own wall, where it reads one: a slice's loop
    // that takes in ribs round a boss is pulled off the boss's middle, and the turn about it
    // reads the wall as going round nowhere.
    let guess = stack.origin + stack.x * centre.x + stack.y * centre.y;
    let own = super::super::with_shown(s, scan, |pos, tri| {
        solidcraft_scan::turned_fit::own_centre(&view.scan(pos, tri), guess, stack.direction, profile, ROUND_REACH * tolerance, tolerance)
    })
    .flatten();
    let centre = own.map_or(centre, |p| Vec2::new((p - stack.origin).dot(stack.x), (p - stack.origin).dot(stack.y)));
    let axis_at = stack.origin + stack.x * centre.x + stack.y * centre.y;
    let round = super::super::with_shown(s, scan, |pos, tri| {
        solidcraft_scan::turned_fit::round_radii(
            &view.scan(pos, tri),
            axis_at,
            stack.direction,
            profile,
            ROUND_REACH * tolerance,
            0.5 * tolerance,
            2.0 * tolerance,
        )
    });
    if let Some(round) = round.filter(|r| r.as_slice() != profile) {
        let tried = turned_from(s, view, scan, stack, centre, &round, tolerance, name, operation);
        if let Some(built) = tried? {
            return Ok(Some(built));
        }
    }
    turned_from(s, view, scan, stack, centre, profile, tolerance, name, operation)
}

/// [`turned`] of the profile given.
#[allow(clippy::too_many_arguments)]
fn turned_from(
    s: &mut Session,
    view: &View,
    scan: &str,
    stack: &Stack,
    centre: Vec2,
    profile: &[(f64, f64)],
    tolerance: f64,
    name: &str,
    operation: &Value,
) -> Result<Option<Built>> {
    let (Some(&(low, _)), Some(&(high, _))) = (profile.first(), profile.last()) else { return Ok(None) };
    if !(high > low) {
        return Ok(None);
    }
    let said = profile.to_vec();
    // Along the wall low to high, in to the axis, back along it, and out again: the straight
    // sides walked in steps, so a fitter of the outline sees them as the straight runs they are.
    let mut points: Vec<Vec2> = profile.iter().map(|&(at, r)| Vec2::new(at, r.max(0.0))).collect();
    let walked = |from: Vec2, to: Vec2, points: &mut Vec<Vec2>| {
        let steps = ((from.dist(to) / stack.step).ceil() as usize).clamp(2, 400);
        for k in 1..steps {
            points.push(from + (to - from) * (k as f64 / steps as f64));
        }
    };
    let (Some(&top), Some(&foot)) = (points.last(), points.first()) else { return Ok(None) };
    walked(top, Vec2::new(high, 0.0), &mut points);
    points.push(Vec2::new(high, 0.0));
    walked(Vec2::new(high, 0.0), Vec2::new(low, 0.0), &mut points);
    points.push(Vec2::new(low, 0.0));
    walked(Vec2::new(low, 0.0), foot, &mut points);
    let triangles = vec![0; points.len()];
    let profile = solidcraft_scan::section::Run { points, triangles, closed: true };
    let Some((outline, _)) = super::super::section::fitted(std::slice::from_ref(&profile), tolerance).into_iter().next() else { return Ok(None) };
    let plane = Plane { origin: stack.origin + stack.x * centre.x + stack.y * centre.y, x: stack.direction, y: stack.x };
    // The profile read off the slices' radii, fitted again to the whole part folded about its
    // axis: kept where it holds more of the part.
    let again = super::super::with_shown(s, scan, |pos, tri| {
        solidcraft_scan::turned_fit::refit_said(&view.scan(pos, tri), plane.origin, stack.direction, 1.0, &outline, true, tolerance, 3.0 * tolerance)
    });
    let (outline, refit) = match again {
        Some(Ok((fitted, said))) => (fitted, format!("its profile fitted again to the whole part: {said}")),
        Some(Err(why)) => (outline, format!("its profile as the slices gave it: {why}")),
        None => (outline, "its profile as the slices gave it: the scan could not be read".to_owned()),
    };
    let (id, lines, arcs) = sketched(s, &plane, name, &[(outline, true)])?;
    match feature_or_take_back(s, "solid.revolve", merged(json!({"sketch": id, "axis": "x", "name": name}), operation.clone())) {
        Ok(feature) => Ok(Some(Built {
            sketch: id,
            feature,
            lines,
            arcs,
            outline: None,
            square: None,
            in_halves: false,
            refit: Some(refit),
            turn: Some((plane.origin, said)),
        })),
        Err(_) => {
            let _ = run(s, "timeline.delete", json!({"feature": id}));
            Ok(None)
        }
    }
}

/// The walls of a track extruded square leant by a Draft feature about the plane it was sketched
/// on (`middle` along the stack), by the draft read: the walls picked at the middle of each piece
/// of its outline. Which way the feature's angle leans a wall depends on whether it is an outside
/// wall or a pocket's, so both ways are built and the scan chooses (`same` keeps which for the
/// loops after: whether the feature's angle is the draft's own sign): the draft is kept the way
/// the scan lies nearer the body, and only where that is nearer than with the walls square.
/// `Err` says why none was kept: the Draft refused, or the scan no nearer. Leaning only the
/// walls the kernel leans alone was tried and dropped (2026-12-08: a cast flange's three more
/// loops leant in part, 2 or 3 walls of 7 to 10, held 0.1 point less of its scan and 0.2 less
/// of the model).
#[allow(clippy::too_many_arguments)]
fn drafted(
    s: &mut Session,
    scan: &str,
    body: &str,
    stack: &Stack,
    middle: f64,
    outline: &Outline,
    degrees: f64,
    name: &str,
    same: &mut Option<bool>,
) -> std::result::Result<(), String> {
    let within = |s: &mut Session| super::super::step_fit::sample(s, scan, body).map(|fit| fit.within);
    let Some(square) = within(s) else { return Err("the body could not be measured against the scan".into()) };
    let origin = stack.origin + stack.direction * middle;
    let faces: Vec<[f64; 3]> = piece_middles(outline).into_iter().map(|p| at(origin + stack.x * p.x + stack.y * p.y)).collect();
    let ask = |faces: &[[f64; 3]], angle: f64| {
        json!({
            "faces": faces,
            "angle": format!("{angle} deg"),
            "neutral": {"origin": at(origin), "normal": at(stack.direction)},
            "body": body,
            "name": format!("{name} Draft"),
        })
    };
    // The walls leant and taken out again: how much of the scan the body then held.
    let tried = |s: &mut Session, faces: &[[f64; 3]], angle: f64| -> std::result::Result<Option<f64>, String> {
        let feature = feature_or_take_back(s, "solid.draft", ask(faces, angle)).map_err(|e| e.to_string())?;
        let held = within(s);
        if let Some(id) = feature.get("feature").and_then(Value::as_u64).or_else(|| s.doc.features.last().map(|f| f.id)) {
            let _ = run(s, "timeline.delete", json!({"feature": id}));
        }
        Ok(held)
    };
    let ways: Vec<f64> = match *same {
        Some(true) => vec![degrees],
        Some(false) => vec![-degrees],
        None => vec![degrees, -degrees],
    };
    let (mut refused, mut held_leant) = (None, Vec::new());
    let mut choose = |s: &mut Session, faces: &[[f64; 3]]| -> Option<f64> {
        let mut best: Option<(f64, f64)> = None;
        for &angle in &ways {
            match tried(s, faces, angle) {
                Ok(Some(held)) => {
                    held_leant.push(held);
                    if held > square && best.is_none_or(|(_, b)| held > b) {
                        best = Some((angle, held));
                    }
                }
                Ok(None) => {}
                Err(why) => refused = Some(why),
            }
        }
        best.map(|(angle, _)| angle)
    };
    let angle = choose(s, &faces);
    let Some(angle) = angle else {
        return Err(match (held_leant.is_empty(), refused) {
            (true, Some(why)) => format!("Draft refused: {why}"),
            _ => format!(
                "leant, the scan lies no nearer: {:.2} % within square, {} leant",
                100.0 * square,
                held_leant.iter().map(|h| format!("{:.2} %", 100.0 * h)).collect::<Vec<_>>().join(" and ")
            ),
        });
    };
    feature_or_take_back(s, "solid.draft", ask(&faces, angle)).map_err(|e| format!("Draft refused: {e}"))?;
    *same = Some(angle == degrees);
    Ok(())
}

/// The part built from `tracks` into `solid` (the first outline by `first`): outlines joined,
/// then the holes in them cut, then outlines inside those joined, and so on inward; then the
/// rounds. `None`, with everything it made taken out again, when the first outline or the join
/// of the outlines is refused: the part is then built as slabs.
#[allow(clippy::too_many_arguments)]
pub(super) fn build(
    s: &mut Session,
    view: &View,
    scan: &str,
    stack: &Stack,
    tracks: &Tracks,
    measures: &solidcraft_scan::budget::Measures,
    first: &Value,
    solid: &str,
) -> Result<Option<Tracked>> {
    let had: Vec<u64> = s.doc.features.iter().map(|f| f.id).collect();
    let params_before = user_parameters(s);
    let give_up = |s: &mut Session| {
        let made: Vec<u64> = s.doc.features.iter().map(|f| f.id).filter(|id| !had.contains(id)).collect();
        for id in made.into_iter().rev() {
            let _ = run(s, "timeline.delete", json!({"feature": id}));
        }
        for name in user_parameters(s).into_iter().filter(|n| !params_before.contains(n)) {
            let _ = run(s, "parameters.delete", json!({"name": name}));
        }
    };
    let before: Vec<String> = s.model.state().bodies.iter().map(|b| b.name.clone()).collect();
    // Pockets the scan reads alike in depth below their sketch plane (within the share of the
    // tolerance a size is snapped by, as Hole from Scan's) take one named depth, so that editing
    // it, or Fit Features to Scan, moves them together (the patterns rule: one value where the
    // scan holds them alike). Named when the first of them is built.
    let lowest = tracks.tracks.iter().map(|t| t.low).fold(f64::INFINITY, f64::min);
    let highest = tracks.tracks.iter().map(|t| t.high).fold(f64::NEG_INFINITY, f64::max);
    let through_of = |t: &Track| t.low <= lowest + stack.step || t.high >= highest - stack.step;
    let alike = pockets_alike(tracks, &through_of, solidcraft_scan::hole_form::SNAP_SHARE * measures.form);
    let mut depth_names: Vec<Option<String>> = vec![None; alike.depths.len()];
    let mut sharing: Vec<Vec<String>> = vec![Vec::new(); alike.depths.len()];
    let created = |feature: &Value| -> Vec<String> {
        feature
            .get("created_bodies")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect())
            .unwrap_or_default()
    };
    let (mut made, mut last, mut lines, mut arcs, mut depth) = (0usize, None, 0usize, 0usize, 0.0);
    let (mut outlines, mut pockets, mut holes, mut revolved) = (0usize, 0usize, 0usize, 0usize);
    let mut pieces: Vec<String> = Vec::new();
    let mut left: Vec<String> = Vec::new();
    // Drafted tracks built square, and why.
    let mut squared: Vec<(String, f64, String)> = Vec::new();
    let mut leaning = 0usize;
    let mut halved = 0usize;
    let mut refits: Vec<String> = Vec::new();
    // Which way a Draft's angle leans an outside wall and a hole's, once the scan has chosen.
    let mut same_way: [Option<bool>; 2] = [None, None];
    // Each track's outline where it was built, for its rounds.
    let mut drawn: Vec<(usize, Outline)> = Vec::new();
    // Each turned boss built: its track, axis and profile, for the ribs round it.
    let mut bosses: Vec<(usize, Vec3, Vec<(f64, f64)>)> = Vec::new();
    let join = |s: &mut Session, pieces: &mut Vec<String>| -> Result<Option<Value>> {
        if pieces.is_empty() {
            return Ok(None);
        }
        let tools = std::mem::take(pieces);
        run(s, "solid.combine", json!({"operation": "join", "target": solid, "tools": tools, "name": "Join from Scan"})).map(Some)
    };
    for (k, track) in tracks.tracks.iter().enumerate() {
        let through = through_of(track);
        let name = match (&track.form, track.hole()) {
            (Form::Turned { .. }, false) => format!("Revolve from Scan {}", k + 1),
            (Form::Turned { .. }, true) => format!("Bore from Scan {}", k + 1),
            (_, false) => format!("Extrude from Scan {}", k + 1),
            (_, true) if through => format!("Through Hole from Scan {}", k + 1),
            (_, true) => format!("Pocket from Scan {}", k + 1),
        };
        // The outlines stand as bodies of their own until the first cut, then are one body.
        let apart = track.depth == 0 && made > 0;
        if !apart && made > 0 {
            match join(s, &mut pieces) {
                Ok(Some(feature)) => last = Some(feature),
                Ok(None) => {}
                Err(_) => {
                    give_up(s);
                    return Ok(None);
                }
            }
        }
        let operation = if made == 0 {
            if track.hole() {
                continue;
            }
            first.clone()
        } else if apart {
            json!({"operation": "new", "body_name": format!("{solid} {name}")})
        } else if track.hole() {
            json!({"operation": "cut", "targets": [solid]})
        } else {
            json!({"operation": "join", "targets": [solid]})
        };
        let built = match &track.form {
            Form::Straight { slope } => {
                let group = alike.group[k];
                if let Some(g) = group
                    && depth_names[g].is_none()
                {
                    depth_names[g] = super::user_parameter(s, "pocket_depth", alike.depths[g]);
                }
                let depth_name = group.and_then(|g| depth_names[g].clone());
                let built = straight(s, view, scan, stack, track, *slope, measures, &name, &operation, depth_name.as_deref())?;
                if let (Some(g), Some(_), true) = (group, &depth_name, built.is_some()) {
                    sharing[g].push(name.clone());
                }
                built
            }
            Form::Turned { centre, profile } => turned(s, view, scan, stack, *centre, profile, measures.form, &name, &operation)?,
        };
        let Some(built) = built else {
            if made == 0 {
                give_up(s);
                return Ok(None);
            }
            left.push(name);
            continue;
        };
        if built.in_halves {
            halved += 1;
        }
        if let Some(said) = &built.refit {
            refits.push(format!("{name}, {said}"));
        }
        if let Some((degrees, why)) = built.square.clone() {
            // The walls leant by a Draft feature instead, about the plane they were sketched on.
            let body =
                if apart { created(&built.feature).into_iter().find(|b| b != solid).unwrap_or_else(|| solid.to_owned()) } else { solid.to_owned() };
            let same = &mut same_way[usize::from(track.hole())];
            let leant = match built.outline.as_ref() {
                Some(outline) => drafted(s, scan, &body, stack, track.middle, outline, degrees, &name, same),
                None => Err("no outline".into()),
            };
            match leant {
                Ok(()) => leaning += 1,
                Err(draft) => squared.push((name.clone(), degrees, format!("{why}; {draft}"))),
            }
        }
        if apart {
            pieces.extend(created(&built.feature).into_iter().filter(|b| b != solid));
        }
        match (&track.form, track.hole()) {
            (Form::Turned { .. }, _) => revolved += 1,
            (_, false) => outlines += 1,
            (_, true) if through => holes += 1,
            (_, true) => pockets += 1,
        }
        if !track.hole() {
            depth += track.high - track.low;
        }
        if let Some(outline) = built.outline {
            drawn.push((k, outline));
        }
        if let (Some(turn), false) = (built.turn, track.hole()) {
            bosses.push((k, turn.0, turn.1));
        }
        made += 1;
        lines += built.lines;
        arcs += built.arcs;
        last = Some((built.sketch, built.feature)).map(|(sketch, feature)| {
            // Kept as the reply's sketch and feature.
            json!({"sketch": sketch, "feature": feature})
        });
    }
    match join(s, &mut pieces) {
        Ok(Some(feature)) => last = Some(json!({"sketch": last.as_ref().and_then(|l| l.get("sketch")).cloned(), "feature": feature})),
        Ok(None) => {}
        Err(_) => {
            give_up(s);
            return Ok(None);
        }
    }
    // Bodies the outlines made that touch nothing of the part: said, not hidden.
    let loose: Vec<String> =
        s.model.state().bodies.iter().filter(|b| !before.contains(&b.name) && b.name != solid && !b.body.is_mesh()).map(|b| b.name.clone()).collect();

    // The rounds: at each end of a wall that ends in one, the edges of its loop there filleted
    // at the radius read, all at once, else piece by piece, each kept where the kernel builds it.
    let (mut rounded, mut sharp) = (0usize, 0usize);
    for (k, outline) in &drawn {
        let Some(track) = tracks.tracks.get(*k) else { continue };
        for (end, radius) in [(track.low, track.rounds[0]), (track.high, track.rounds[1])] {
            let Some(radius) = radius else { continue };
            let radius = ((radius.min(MOST_ROUND * (track.high - track.low))) * 100.0).round() / 100.0;
            if !(radius > 0.0) {
                continue;
            }
            let world = |p: Vec2| -> [f64; 3] {
                let v: Vec3 = stack.origin + stack.direction * end + stack.x * p.x + stack.y * p.y;
                at(v)
            };
            let points: Vec<[f64; 3]> = piece_middles(outline).into_iter().map(world).collect();
            let fillet = |s: &mut Session, edges: &[[f64; 3]], n: usize| {
                feature_or_take_back(
                    s,
                    "solid.fillet",
                    json!({"edges": edges, "radius": radius, "body": solid, "name": format!("Fillet from Scan {}.{n}", k + 1)}),
                )
            };
            if fillet(s, &points, 0).is_ok() {
                rounded += 1;
                continue;
            }
            let kept = points.iter().enumerate().filter(|(n, p)| fillet(s, std::slice::from_ref(*p), n + 1).is_ok()).count();
            if kept > 0 {
                rounded += 1;
            } else {
                sharp += 1;
            }
        }
    }

    // The ribs standing round each boss, built last: each kept only where the scan and the model
    // agree better both ways with it.
    let mut ribbed: Vec<String> = Vec::new();
    for (k, axis, profile) in &bosses {
        let built = ribs(s, view, scan, stack, *k, *axis, profile, measures.form, solid);
        if built > 0 {
            ribbed.push(format!("{built} round Revolve from Scan {}", k + 1));
        }
    }

    let Some(last) = last else {
        give_up(s);
        return Ok(None);
    };
    let Some(sketch) = last.get("sketch").and_then(Value::as_u64) else {
        give_up(s);
        return Ok(None);
    };
    let mut note = format!(
        "{made} features by loop ({}): {outlines} outline(s), {pockets} pocket(s), {holes} hole(s), {revolved} turned; the loops hold {:.0} % of the slices",
        solidcraft_scan::stack::describe(stack),
        100.0 * tracks.held
    );
    if rounded + sharp > 0 {
        note.push_str(&format!(". {rounded} rounded edge loop(s) filleted at the radius read; {sharp} the kernel would not round, left sharp"));
    }
    note.push_str(&format!(
        ". The loops read: {}",
        tracks.tracks.iter().enumerate().map(|(k, t)| format!("{}: {}", k + 1, t.describe())).collect::<Vec<_>>().join("; ")
    ));
    if !refits.is_empty() {
        note.push_str(&format!(". Turned: {}", refits.join("; ")));
    }
    if !ribbed.is_empty() {
        note.push_str(&format!(". Ribs lofted from their sections across: {}", ribbed.join(", ")));
    }
    if halved > 0 {
        note.push_str(&format!(
            ". {halved} drafted loop(s) the kernel would not extrude tapered both ways at once were built as two tapered extrudes from one sketch, one each way"
        ));
    }
    if leaning > 0 {
        note.push_str(&format!(
            ". {leaning} drafted loop(s) the kernel would not extrude tapered were extruded square and their walls leant by a Draft feature"
        ));
    }
    if !squared.is_empty() {
        note.push_str(&format!(
            ". Built square though drafted: {}",
            squared.iter().map(|(name, degrees, why)| format!("{name} ({degrees}°: {why})")).collect::<Vec<_>>().join(", ")
        ));
    }
    for ((name, value), pockets) in depth_names.iter().zip(&alike.depths).zip(&sharing) {
        if let (Some(name), true) = (name, pockets.len() > 1) {
            note.push_str(&format!(". {} share one depth, `{name}` ({value:.3} mm)", pockets.join(", ")));
        }
    }
    if !left.is_empty() {
        note.push_str(&format!(". Not built (no loop in the cut, or refused by the kernel): {}", left.join(", ")));
    }
    if !loose.is_empty() {
        note.push_str(&format!(". Apart from the body and kept: {}", loose.join(", ")));
    }
    Ok(Some(Tracked { sketch, feature: last.get("feature").cloned().unwrap_or(Value::Null), lines, arcs, depth, note }))
}

/// Pockets grouped by their depth below the sketch plane (`middle - low`).
struct Alike {
    /// Each track's group, `None` for a track that is no pocket or alike with no other.
    group: Vec<Option<usize>>,
    /// Each group's depth: its pockets' mean.
    depths: Vec<f64>,
}

/// The straight pockets (holes not through the part) of `tracks` whose depth below their sketch
/// plane differs from the group's least by at most `within`, in groups of two or more.
fn pockets_alike(tracks: &Tracks, through: &dyn Fn(&Track) -> bool, within: f64) -> Alike {
    let mut pockets: Vec<(usize, f64)> = tracks
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| matches!(t.form, Form::Straight { .. }) && t.hole() && !through(t))
        .map(|(k, t)| (k, t.middle - t.low))
        .filter(|(_, d)| d.is_finite() && *d > 1e-6)
        .collect();
    pockets.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut alike = Alike { group: vec![None; tracks.tracks.len()], depths: Vec::new() };
    let mut i = 0;
    while i < pockets.len() {
        let j = i + pockets[i..].iter().take_while(|(_, d)| *d - pockets[i].1 <= within).count();
        if j - i > 1 {
            let g = alike.depths.len();
            alike.depths.push(pockets[i..j].iter().map(|(_, d)| d).sum::<f64>() / (j - i) as f64);
            for (k, _) in &pockets[i..j] {
                alike.group[*k] = Some(g);
            }
        }
        i = j;
    }
    alike
}

/// The names of the design's user parameters.
fn user_parameters(s: &mut Session) -> Vec<String> {
    run(s, "parameters.list", json!({}))
        .ok()
        .and_then(|l| l.get("parameters").and_then(Value::as_array).cloned())
        .into_iter()
        .flatten()
        .filter(|p| p.get("source").and_then(Value::as_str) == Some("user"))
        .filter_map(|p| p.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

/// The ribs the scan has round the boss of track `k` (its axis crossing the stack's plane at
/// `axis`, built from `profile`), from whichever end of it they stand
/// ([`solidcraft_scan::turned_fit::ribs`]): each lofted through its sections across, as wide as
/// it reads, round across its top at the crown it reads, from below the floor its sides go down
/// to, from inside the boss's wall out to where its top comes down to the boss's foot; and kept
/// only where the scan and the model agree better both ways with it. How many were kept. A cast
/// bracket's seven ribs built as Rib features with flat tops held less of the model (0.1 point
/// each), and the kernel would round none of their crowns (2026-12-12).
#[allow(clippy::too_many_arguments)]
fn ribs(s: &mut Session, view: &View, scan: &str, stack: &Stack, k: usize, axis: Vec3, profile: &[(f64, f64)], tolerance: f64, solid: &str) -> usize {
    let (Some(&(low, at_low)), Some(&(high, at_high))) = (profile.first(), profile.last()) else { return 0 };
    let read = super::super::with_shown(s, scan, |pos, tri| {
        let scan = view.scan(pos, tri);
        let from_low = solidcraft_scan::turned_fit::ribs(&scan, axis, stack.direction, stack.x, at_low, low, high, tolerance);
        if from_low.is_empty() {
            (solidcraft_scan::turned_fit::ribs(&scan, axis, stack.direction, stack.x, at_high, high, low, tolerance), high, at_high)
        } else {
            (from_low, low, at_low)
        }
    });
    let Some((read, foot, at_foot)) = read else { return 0 };
    let shares = |s: &Session| super::super::step_fit::sample(s, scan, solid).and_then(|f| Some((f.within, f.model_on?)));
    let Some(mut now) = shares(s) else { return 0 };
    let failing = |s: &Session| s.model.results.iter().filter(|r| r.error.is_some()).count();
    let failed = failing(s);
    let mut kept = 0usize;
    for (n, rib) in read.iter().enumerate() {
        let out = stack.x * rib.angle.det_cos() + stack.y * rib.angle.det_sin();
        let side = stack.direction.cross(out);
        let name = format!("Rib from Scan {}.{}", k + 1, n + 1);
        let key = format!("rib_{}_{}", k + 1, n + 1);
        let Some(stations) = rib_stations(rib, foot, at_foot) else { continue };
        // Each station's section across the rib: its sides from below the floor, its top round
        // across at the crown read (flat where none), on the plane square to the rib there.
        let half = 0.5 * rib.width;
        let low_end = rib.floor - RIB_INTO;
        let drop = rib.crown.filter(|r| *r > half).map(|r| (r, r - (r * r - half * half).sqrt()));
        let mut sketches: Vec<u64> = Vec::new();
        for (j, station) in stations.iter().enumerate() {
            let plane = Plane { origin: axis + out * station.x + side * rib.offset, x: side, y: stack.direction };
            let Ok(sketch) = open_sketch(s, &plane, &format!("{name} Section {}", j + 1)) else { break };
            sketches.push(sketch);
            let top = station.y;
            let shoulder = top - drop.map_or(0.0, |(_, d)| d);
            // Its width and crown are values of the rib's own, named in its first section and
            // the same in the rest: one edit (by a person, or Fit Features to Scan) moves it all.
            let value = |what: &str, v: f64| if j == 0 { format!("{key}_{what} = {v:.3}") } else { format!("{key}_{what}") };
            let drawn = drawing(s, |s| {
                let bottom = curves(&run(s, "sketch.line", json!({"points": [[-half, low_end], [half, low_end]]}))?);
                run(s, "sketch.line", json!({"points": [[half, low_end], [half, shoulder]]}))?;
                match drop {
                    Some((radius, _)) => {
                        let arc = curves(&run(
                            s,
                            "sketch.arc.center_point",
                            json!({"center": [0.0, top - radius], "start": [half, shoulder], "end": [-half, shoulder], "clockwise": false}),
                        )?);
                        run(s, "sketch.dimension", json!({"entities": arc, "type": "radius", "value": value("crown", radius)}))?;
                    }
                    None => {
                        run(s, "sketch.line", json!({"points": [[half, shoulder], [-half, shoulder]]}))?;
                    }
                };
                run(s, "sketch.line", json!({"points": [[-half, shoulder], [-half, low_end]]}))?;
                run(s, "sketch.dimension", json!({"entities": bottom, "type": "length", "value": value("width", rib.width)}))?;
                Ok(())
            });
            if drawn.is_err() {
                break;
            }
        }
        let take_back = |s: &mut Session, ids: &[u64]| {
            for id in ids.iter().rev() {
                let _ = run(s, "timeline.delete", json!({"feature": id}));
            }
        };
        if sketches.len() != stations.len() {
            take_back(s, &sketches);
            continue;
        }
        // (A sketch finished by a nested command is evaluated by the next refresh only.)
        s.refresh();
        let sections: Vec<Value> = sketches.iter().map(|id| json!({"sketch": id})).collect();
        let lofted = feature_or_take_back(s, "solid.loft", json!({"sections": sections, "name": name, "operation": "join", "targets": [solid]}));
        let Ok(feature) = lofted else {
            take_back(s, &sketches);
            continue;
        };
        let mut made = sketches.clone();
        made.extend(feature.get("feature").and_then(Value::as_u64));
        match shares(s).filter(|_| failing(s) <= failed) {
            Some(after) if after.0 >= now.0 - FIT_NOISE && after.1 >= now.1 - FIT_NOISE && after.0 + after.1 >= now.0 + now.1 + 2.0 * FIT_NOISE => {
                now = after;
                kept += 1;
            }
            _ => take_back(s, &made),
        }
    }
    kept
}

/// A rib's top is carried on this far into the part at each end, mm.
const RIB_INTO: f64 = 0.5;

/// Where a rib's sections stand, as (out from the axis, its top along it): its top as read,
/// carried on in past the boss's wall (of radius `at_foot` at its foot) along the way it runs
/// there, and out to where it comes down to the boss's `foot`; at most [`RIB_STATIONS`], evenly
/// among the readings between. `None` when the top does not come down outwards.
fn rib_stations(rib: &solidcraft_scan::turned_fit::Rib, foot: f64, at_foot: f64) -> Option<Vec<Vec2>> {
    let (&a, &b) = (rib.top.first()?, rib.top.get(1)?);
    let (&y, &z) = (rib.top.get(rib.top.len().checked_sub(2)?)?, rib.top.last()?);
    let up = if a.y >= z.y { 1.0 } else { -1.0 };
    let inner = {
        let back = a - b;
        if !(back.x < 0.0) {
            return None;
        }
        a + back * (((a.x - (at_foot - RIB_INTO)) / -back.x).max(0.0))
    };
    let outer = {
        let on = z - y;
        let fall = up * (y.y - z.y);
        if !(fall > 0.0 && on.x > 0.0) {
            return None;
        }
        z + on * ((up * (z.y - foot)).max(0.0) / fall)
    };
    let between = rib.top.len().saturating_sub(2).min(RIB_STATIONS - 2);
    let mut stations = vec![inner];
    for j in 1..=between {
        stations.push(*rib.top.get(j * (rib.top.len() - 1) / (between + 1))?);
    }
    stations.push(outer);
    Some(stations)
}

/// A rib is lofted through at most this many sections.
const RIB_STATIONS: usize = 4;

/// A rib is kept when neither side loses more than this share and the two gain at least twice
/// it together: a sample's own scatter is about a ten-thousandth.
const FIT_NOISE: f64 = 1e-4;

/// Holes alike are within this share of each other's area ...
const ALIKE_AREA: f64 = 0.1;
/// ... and evenly round the axis when each step between neighbours is within this share of an
/// even one.
const EVEN_STEP: f64 = 0.1;
/// A slice of the hub at least every this share of its height.
const HUB_SLICES: f64 = 60.0;

/// The holes in a wheel's hub, cut into `solid`: the hole loops of the scan's slices square to
/// `axis` ([`solidcraft_scan::tracks`]) that lie inside `near` of it and off it (the bore is the
/// turned profile's own), each cut as Stacked Extrudes from Scan cuts a hole. Holes alike at one distance from the
/// axis and evenly round it are one cut and a pattern of it round the axis: a wheel's stud holes
/// are one hole and how many, not six holes. What to say of them in the note comes back, empty
/// when none was cut. Each group is kept only where the scan lies no
/// farther from the body with it. Revolve from Scan's wheel cut none: a tenth of a car rim's scan is
/// its hub, 45 % of that over 1 mm from a hub with no hole in it (2026-12-07).
pub(super) fn hub_holes(
    s: &mut Session,
    view: &View,
    scan: &str,
    solid: &str,
    axis: &solidcraft_scan::reconstruct::Axis,
    near: f64,
    measures: &solidcraft_scan::budget::Measures,
) -> Result<String> {
    let none = String::new();
    let Some(direction) = axis.direction.normalized() else { return Ok(none) };
    let Some(x) = direction.any_perp().normalized() else { return Ok(none) };
    let y = direction.cross(x);
    // The hub's own heights: where the scan lies nearer the axis than the windows begin.
    let span = super::super::with_shown(s, scan, |pos, _| {
        pos.iter()
            .map(|p| *p - axis.point)
            .filter(|v| (*v - direction * v.dot(direction)).len() < near)
            .map(|v| v.dot(direction))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), h| (lo.min(h), hi.max(h)))
    });
    let Some((low, high)) = span.filter(|(lo, hi)| hi > lo) else { return Ok(none) };
    let step = (2.0 * measures.step).max((high - low) / HUB_SLICES);
    let stack = Stack { origin: axis.point, direction, x, y, slabs: Vec::new(), step };
    let read = super::super::with_shown(s, scan, |pos, tri| solidcraft_scan::tracks::read(&view.scan(pos, tri), &stack, measures, Some((low, high))));
    let Some(Ok(read)) = read else { return Ok(none) };
    let tolerance = measures.form;
    // A hole of the hub: inside the windows' near edge all round, and not about the axis.
    let holes: Vec<&Track> = read
        .tracks
        .iter()
        .filter(|t| t.hole())
        .filter(|t| {
            let reach = t.centre.dist(Vec2::new(0.0, 0.0));
            let radius = (t.area / std::f64::consts::PI).sqrt();
            reach + radius < near && reach > radius
        })
        .collect();
    // Groups of holes alike: one size, one distance from the axis, one span along it.
    let mut groups: Vec<Vec<&Track>> = Vec::new();
    for hole in holes {
        let reach = |t: &Track| t.centre.dist(Vec2::new(0.0, 0.0));
        let alike = |g: &Vec<&Track>| {
            g.first().is_some_and(|f| {
                (hole.area / f.area - 1.0).abs() <= ALIKE_AREA
                    && (reach(hole) - reach(f)).abs() <= (2.0 * tolerance).max(0.01 * reach(f))
                    && (hole.low - f.low).abs() <= 1.5 * step
                    && (hole.high - f.high).abs() <= 1.5 * step
            })
        };
        match groups.iter_mut().find(|g| alike(g)) {
            Some(group) => group.push(hole),
            None => groups.push(vec![hole]),
        }
    }
    let about = json!({"origin": at(axis.point), "dir": at(direction)});
    let cut = json!({"operation": "cut", "targets": [solid]});
    let mut said = Vec::new();
    for (g, group) in groups.iter().enumerate() {
        let n = group.len();
        // Evenly round the axis: the holes' turns, sorted, each a full turn over their number on.
        let mut turns: Vec<(f64, &Track)> = group.iter().map(|t| (t.centre.angle(), *t)).collect();
        turns.sort_by(|a, b| a.0.total_cmp(&b.0));
        let even = std::f64::consts::TAU / n as f64;
        let patterned = n >= 3
            && (0..n).all(|k| {
                let gap = (turns[(k + 1) % n].0 - turns[k].0).rem_euclid(std::f64::consts::TAU);
                (gap - even).abs() <= EVEN_STEP * even
            });
        let before = super::super::step_fit::sample(s, scan, solid).map(|fit| fit.within);
        let had: Vec<u64> = s.doc.features.iter().map(|f| f.id).collect();
        let mut made = 0usize;
        let first_name = if patterned { format!("Hub Hole {}", g + 1) } else { String::new() };
        let to_cut: Vec<(&Track, String)> = if patterned {
            // The one nearest where an even ring through all of them puts it.
            let phase = turns.iter().enumerate().map(|(k, (a, _))| (a - even * k as f64).rem_euclid(even)).sum::<f64>() / n as f64;
            let off = |k: usize| ((turns[k].0 - even * k as f64).rem_euclid(even) - phase).abs();
            // Of those read with their seat (turned) where any is: the pattern repeats the one cut.
            let seated = |k: usize| matches!(turns[k].1.form, Form::Turned { .. });
            let any_seated = (0..n).any(seated);
            let best = (0..n).filter(|k| !any_seated || seated(*k)).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(0);
            vec![(turns[best].1, first_name.clone())]
        } else {
            group.iter().enumerate().map(|(k, t)| (*t, format!("Hub Hole {}.{}", g + 1, k + 1))).collect()
        };
        let mut built_name = None;
        for (track, name) in &to_cut {
            // A hole whose wall is in no line (a stud hole with its seat) is its own profile,
            // turned about its own middle.
            let built = match &track.form {
                Form::Straight { slope } => straight(s, view, scan, &stack, track, *slope, measures, name, &cut, None)?,
                Form::Turned { centre, profile } => turned(s, view, scan, &stack, *centre, profile, tolerance, name, &cut)?,
            };
            if let Some(built) = built {
                made += 1;
                built_name = built.feature.get("name").and_then(Value::as_str).map(str::to_owned);
            }
        }
        if patterned && made == 1 {
            let pattern = built_name.and_then(|name| {
                feature_or_take_back(
                    s,
                    "solid.pattern.circular",
                    json!({"features": [name], "axis": about, "count": n, "name": format!("Hub Holes {}", g + 1)}),
                )
                .ok()
            });
            made = if pattern.is_some() { n } else { 0 };
        }
        let after = super::super::step_fit::sample(s, scan, solid).map(|fit| fit.within);
        let holds = made > 0 && matches!((before, after), (Some(b), Some(a)) if a >= b - 0.002);
        if !holds {
            let added: Vec<u64> = s.doc.features.iter().map(|f| f.id).filter(|id| !had.contains(id)).collect();
            for id in added.into_iter().rev() {
                let _ = run(s, "timeline.delete", json!({"feature": id}));
            }
            continue;
        }
        let size = group.first().map_or(0.0, |t| 2.0 * (t.area / std::f64::consts::PI).sqrt());
        said.push(if patterned {
            format!("{n} holes about {size:.1} mm across, one cut and a pattern of it round the axis")
        } else {
            format!("{made} hole(s) about {size:.1} mm across")
        });
    }
    Ok(if said.is_empty() { String::new() } else { format!("; in its hub {}", said.join(", ")) })
}
