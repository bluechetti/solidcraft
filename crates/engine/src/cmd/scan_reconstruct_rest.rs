//! Reconstruct the Rest: what the body Reconstruct built leaves of the scan unexplained, read and
//! built piece by piece. Each round selects the largest piece of the scan the body does not
//! explain yet (`scan.select {"unexplained"}`), reads it as a part of its own
//! (`scan.reconstruct_selection`) and runs the steps proposed for it, taking back each one that
//! leaves the body further from the scan; a piece that adds nothing is passed over for the next.
//! All of it is one undo step.

use serde_json::{Value, json};

use super::{built_name, reply, run};
use crate::params::bad;
use crate::schema::scan_reconstruct::{ScanLoss, ScanRestResult, ScanRestRound, ScanRestTakenBack, ScanSecondTry, ScanToCadResult, ScanToCadStep};
use crate::{Result, Session};

/// Rounds at most, and the default; pieces passed over in a row before it stops.
const MOST_ROUNDS: u64 = 20;
const ROUNDS: u64 = 6;
const TRIES: usize = 3;

pub(super) fn reconstruct_rest(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.reconstruct_rest";
    let scan = super::super::mesh_body_name(s, crate::params::str_(p, "body").filter(|b| !b.trim().is_empty()), cmd)?;
    let solid = built_name(&scan);
    if s.model.state().body(&solid).is_none() {
        return Err(bad(cmd, format!("there is no `{solid}` yet: build the part first with the steps Reconstruct proposes")));
    }
    let rounds = match p.get("rounds").filter(|v| !v.is_null()) {
        Some(v) => v.as_u64().filter(|n| (1..=MOST_ROUNDS).contains(n)).ok_or_else(|| bad(cmd, format!("`rounds` is 1 to {MOST_ROUNDS}")))?,
        None => ROUNDS,
    };
    let mut done = Vec::new();
    let mut kept_all = 0;
    let mut skip = 0usize;
    let mut stop = "rounds".to_string();
    for _ in 0..rounds {
        let selected = run(s, "scan.select", json!({"body": scan, "unexplained": {"body": solid, "piece": skip, "grow": 2}}));
        // A scan that cannot be read against the body (the body will not mesh, the scan is gone)
        // is a failure, said as one: it read as "nothing left the scan shows that the body does
        // not explain", a success (scan audit of 2026-12-02).
        let selected = match selected {
            Ok(selected) => selected,
            Err(e) => {
                stop = format!("the scan could not be read against the body: {e}");
                break;
            }
        };
        let pieces = selected.get("pieces").and_then(Value::as_array).cloned().unwrap_or_default();
        if pieces.is_empty() || selected.get("triangles").and_then(Value::as_u64).unwrap_or(0) == 0 {
            stop = "the body explains the scan".into();
            break;
        }
        let area = pieces.get(skip).and_then(|k| k.get("area")).and_then(Value::as_f64).unwrap_or(0.0);
        // Scan inside the body that the piece's own reading builds nothing from (a pocket the
        // body fills: its walls and floor face into its empty space, which reads as no prism) is
        // read again as the plug that would fill it, and that cut. A hole inside the body reads
        // as a hole as it is, and is cut as one.
        let side = pieces.get(skip).and_then(|k| k.get("side")).and_then(Value::as_str);
        let inside = side == Some("extra");
        // The scan out past the body (`missing`): only material added brings the body to it.
        let read = |s: &mut Session, plug: bool| match run(s, "scan.reconstruct_selection", json!({"body": scan, "plug": plug})) {
            Ok(read) => (
                read.get("proposals").and_then(Value::as_array).cloned().unwrap_or_default(),
                read.get("note").and_then(Value::as_str).map(str::to_owned),
            ),
            Err(e) => (Vec::new(), Some(e.to_string())),
        };
        let read_both = |s: &mut Session| {
            let (proposals, note) = read(s, false);
            if proposals.is_empty() && inside {
                let (plugged, plug_note) = read(s, true);
                if !plugged.is_empty() {
                    return (plugged, plug_note);
                }
            }
            (proposals, note)
        };
        let (mut proposals, mut note) = read_both(s);
        // Grown, the piece takes in a ring of the face it stands on, which reads as a floor its
        // prism cannot stand on: read again as it is.
        if proposals.is_empty() && run(s, "scan.select", json!({"body": scan, "unexplained": {"body": solid, "piece": skip, "grow": 0}})).is_ok() {
            (proposals, note) = read_both(s);
        }
        let mut round = ScanRestRound { piece: skip, area, proposed: Vec::new(), kept: Vec::new(), note, taken_back: Vec::new() };
        for step in proposals {
            let Some(command) = step.get("command").and_then(Value::as_str).map(str::to_owned) else { continue };
            tried(s, &mut round, command, step.get("params").cloned().unwrap_or(json!({})), side)?;
        }
        // Scan inside the body that nothing was built from: a flat face of the scan with the body
        // standing over it (a body 2 mm taller than its scan, a step in the part the body fills)
        // has no walls to read a prism or a plug from, and the rounds left it there (scan audit,
        // rank 6). The body is cut back to that face, over the piece as it is, not grown.
        if round.kept.is_empty()
            && inside
            && run(s, "scan.select", json!({"body": scan, "unexplained": {"body": solid, "piece": skip, "grow": 0}})).is_ok()
        {
            tried(s, &mut round, "scan.cut_back_it".to_owned(), json!({"body": scan}), side)?;
        }
        kept_all += round.kept.len();
        let added = !round.kept.is_empty();
        done.push(round);
        if added {
            skip = 0;
        } else {
            skip += 1;
            if skip >= TRIES || skip >= pieces.len() {
                stop = "the pieces left add nothing Reconstruct can build".into();
                break;
            }
        }
    }
    // The selection the rounds made is theirs, not the user's.
    let _ = run(s, "scan.select", json!({"body": scan, "none": true}));
    // Whether the body is done: an automatic route ends saying so, not with `ok` alone.
    let verdict = run(s, "scan.verdict", json!({"body": scan, "model": solid})).ok();
    let note = (kept_all == 0).then(|| nothing_kept(&done, &stop));
    reply(ScanRestResult { body: scan, solid, changed: kept_all > 0, note, rounds: done, kept: kept_all, stop, verdict, param_warnings: Vec::new() })
}

/// One step of a round, run and judged: kept when its fit is the first or better, else taken
/// back and said why.
fn tried(s: &mut Session, round: &mut ScanRestRound, command: String, params: Value, side: Option<&str>) -> Result<()> {
    round.proposed.push(command.clone());
    // A cut takes material away, and where the scan lies out past the body nothing taken
    // away comes nearer it: a block's pocket cut too deep read as a hole and was cut
    // again, the same fit, and taken back without a word (2026-11-29's Rebuild clip).
    if side == Some("missing") && CUTS.contains(&command.as_str()) {
        round
            .taken_back
            .push(ScanRestTakenBack { command, why: "not tried: a cut takes material away, and here the scan lies out past the body".into() });
        return Ok(());
    }
    let mark = s.checkpoint();
    let done = run(s, &command, params);
    let verdict = done.as_ref().ok().and_then(|r| r.get("fit").and_then(|f| f.get("verdict")).and_then(Value::as_str).map(str::to_owned));
    match done.as_ref().is_ok_and(|r| super::super::step_fit::keeps(r.get("fit"), false)) {
        true => round.kept.push(command),
        // Refused, or no closer: taken back, and said why.
        false => {
            s.restore_checkpoint(mark)?;
            let why = match (&done, verdict) {
                (Err(e), _) => format!("refused: {e}"),
                (Ok(_), Some(v)) => format!("no closer to the scan (the fit is {v})"),
                (Ok(_), None) => "built nothing to fit".into(),
            };
            round.taken_back.push(ScanRestTakenBack { command, why });
        }
    }
    Ok(())
}

/// What a run that kept nothing says: how many pieces were read, and why the first was not built
/// (each step's reason, else why nothing could be proposed), then why it stopped.
fn nothing_kept(rounds: &[ScanRestRound], stop: &str) -> String {
    let Some(first) = rounds.first() else { return format!("Reconstruct the Rest built nothing: {stop}") };
    let why = if first.taken_back.is_empty() {
        first.note.clone().unwrap_or_else(|| "nothing could be proposed for it".into())
    } else {
        first.taken_back.iter().map(|t| format!("{} {}", step_name(&t.command), t.why)).collect::<Vec<_>>().join("; ")
    };
    let pieces = if rounds.len() == 1 { "1 piece".to_string() } else { format!("{} pieces", rounds.len()) };
    format!("Reconstruct the Rest read {pieces} of the scan the body leaves out and built none (the largest, {:.0} mm²: {why}); {stop}", first.area)
}

/// A step's name as the Reconstruct dialog lists it.
fn step_name(command: &str) -> &str {
    match command {
        "scan.extrude_it" => "Extrude from Scan",
        "scan.cut_it" => "Cut Hole from Scan",
        "scan.cut_back_it" => "Cut Back from Scan",
        "scan.hole_it" => "Hole from Scan",
        "scan.revolve_it" => "Revolve from Scan",
        "scan.pattern_it" => "Pattern from Scan",
        "scan.fillet_it" => "Fillet All from Scan",
        other => other,
    }
}

/// The steps that only take material away.
const CUTS: [&str; 3] = ["scan.cut_it", "scan.hole_it", "scan.cut_back_it"];

/// A step that built nothing to fit: run (kept) or refused (`why`).
fn record(command: &str, kept: bool, why: Option<String>) -> ScanToCadStep {
    ScanToCadStep { command: command.to_owned(), kept, verdict: None, explained: None, why }
}

fn loss(code: &str, severity: &str, subject: impl Into<String>, message: impl Into<String>) -> ScanLoss {
    ScanLoss { code: code.to_owned(), severity: severity.to_owned(), subject: subject.into(), message: message.into(), area: None, at: None }
}

/// What a step builds, as a loss names it: `hole 2`, `prism 1`, or the command when it names nothing.
pub(super) fn subject_of(command: &str, params: &Value) -> String {
    let index = |key: &str| params.get(key).and_then(Value::as_u64);
    match command {
        "scan.hole_it" | "scan.cut_it" | "scan.pattern_it" => index("hole").map(|k| format!("hole {}", k + 1)),
        "scan.extrude_it" => index("prism").map(|k| format!("prism {}", k + 1)),
        _ => None,
    }
    .unwrap_or_else(|| command.to_owned())
}

/// The loss, when the tolerance every step and check read against is a large share of the part's size.
pub(super) fn coarse_tolerance(tolerance: f64, size: f64) -> Option<ScanLoss> {
    solidcraft_scan::verdict::coarse(tolerance, size).then(|| {
        loss(
            "coarse_tolerance",
            "note",
            "scan",
            format!(
                "the tolerance is {tolerance:.2} mm, {:.1} % of the part's {size:.0} mm across: a feature smaller than that is not seen by Find All or by any check, so the verdict cannot say it is missing; give the scanner's accuracy with scan.tolerance, or a smaller one, and run Scan to CAD again",
                100.0 * tolerance / size
            ),
        )
    })
}

/// The losses the rest rounds and the verdict show, as the verdict gives them whatever its target: each round that
/// proposed a step and kept none, a piece nothing could be proposed for, each issue that is a loss and each place
/// the scan and the model differ by a feature's width.
pub(super) fn losses_after(rest: Option<&Value>, verdict: Option<&Value>) -> Vec<ScanLoss> {
    let mut out = Vec::new();
    let names = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
    };
    for round in rest.and_then(|r| r.get("rounds")).and_then(Value::as_array).into_iter().flatten() {
        let (proposed, kept) = (names(round.get("proposed")), names(round.get("kept")));
        if !kept.is_empty() {
            continue;
        }
        let subject = round.get("piece").and_then(Value::as_u64).map_or_else(|| "piece".to_owned(), |k| format!("piece {}", k + 1));
        let mut one = if proposed.is_empty() {
            let note = round.get("note").and_then(Value::as_str).unwrap_or("nothing could be proposed for it");
            loss("unexplained_piece", "lost", subject, format!("a piece of the scan the model does not hold, and no step builds it: {note}"))
        } else {
            loss("rest_step_not_kept", "lost", subject, {
                let whys: Vec<String> = round
                    .get("taken_back")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|t| Some(format!("{} {}", t.get("command")?.as_str()?, t.get("why")?.as_str()?)))
                    .collect();
                if whys.is_empty() {
                    format!("a piece of the scan the model does not hold: {} proposed and none of it kept", proposed.join(", "))
                } else {
                    format!("a piece of the scan the model does not hold: none of the steps proposed kept ({})", whys.join("; "))
                }
            })
        };
        one.area = round.get("area").and_then(Value::as_f64);
        out.push(one);
    }
    let Some(verdict) = verdict else { return out };
    for issue in verdict.get("issues").and_then(Value::as_array).into_iter().flatten() {
        let (code, detail) =
            (issue.get("code").and_then(Value::as_str).unwrap_or_default(), issue.get("detail").and_then(Value::as_str).unwrap_or_default());
        let severity = match code {
            "out_of_tolerance" | "feature_failed" => "lost",
            "not_on_the_scan" => "degraded",
            _ => continue,
        };
        out.push(loss(code, severity, "model", detail));
    }
    for place in verdict.get("places").and_then(Value::as_array).into_iter().flatten() {
        let (Some(area), Some(depth)) = (place.get("area").and_then(Value::as_f64), place.get("depth").and_then(Value::as_f64)) else { continue };
        let at = place.get("at").and_then(Value::as_array).and_then(|a| Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?]));
        let missing = place.get("kind").and_then(Value::as_str) != Some("extra");
        let (code, severity, what) = if missing {
            ("missing_feature", "lost", "of the scan the model does not reach")
        } else {
            ("extra_material", "degraded", "of the model the scan does not have")
        };
        let mut one = loss(
            code,
            severity,
            "model",
            format!(
                "{area:.0} mm² {what}, {depth:.2} mm off{}",
                at.map_or(String::new(), |p| format!(", at [{:.1}, {:.1}, {:.1}]", p[0], p[1], p[2]))
            ),
        );
        (one.area, one.at) = (Some(area), at);
        out.push(one);
    }
    out
}

/// Fit Features to Scan's time in Scan to CAD: the build's own, at least the first and at most
/// the second (seconds).
const FIT_LEAST: f64 = 10.0;
const FIT_MOST: f64 = 120.0;

/// One route's model takes another's place (the stacked over the turned) only when it holds this
/// much more of the scan (a share, 0 to 1): under it the two are as good.
const SECOND_TRY_MARGIN: f64 = 0.02;

/// A verdict's fit ([`solidcraft_scan::verdict::Fit`]): how the model it judged holds the scan.
fn fit_of(verdict: &Value) -> Option<solidcraft_scan::verdict::Fit> {
    let num = |key: &str| verdict.get(key).and_then(Value::as_f64);
    Some(solidcraft_scan::verdict::Fit {
        scan_within: num("scan_within")?,
        model_within: num("model_within")?,
        target: num("target")?,
        feature_off: verdict
            .get("issues")
            .and_then(Value::as_array)
            .is_some_and(|issues| issues.iter().any(|i| i.get("code").and_then(Value::as_str) == Some("feature_off"))),
    })
}

/// The clean steps Survey may name that Scan to CAD runs, as the scripted benchmark does.
const CLEAN: [&str; 5] = ["scan.repair", "scan.remove_floating", "scan.fill_holes", "scan.tolerance", "scan.denoise"];

/// Scan to CAD: the automatic route in one command (Survey's clean steps, Find All, Reconstruct,
/// its proposals, the rest rounds, the verdict), one undo step. The scripted benchmark that
/// runs this route matched a real agent on 7 of 8 shape-family parts at 5 to 10 times its speed
/// (2026-11-18); an agent then starts from the body and its verdict instead of from the scan.
pub(super) fn to_cad(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.to_cad";
    let started = std::time::Instant::now();
    let named = crate::params::str_(p, "body").or_else(|| crate::params::str_(p, "scan")).filter(|b| !b.trim().is_empty());
    let scan = super::super::mesh_body_name(s, named, cmd)?;
    let solid = built_name(&scan);
    let rest = match p.get("rest").filter(|v| !v.is_null()) {
        Some(v) => v.as_u64().filter(|n| *n <= MOST_ROUNDS).ok_or_else(|| bad(cmd, format!("`rest` is 0 to {MOST_ROUNDS} rounds")))?,
        // Default 6: on the fast scorecard (2026-11-23) the rest rounds raised T-LESS-like 18 from
        // 0.21 to 0.84 and 27 from 0.49 to 0.60, lowered no task, and cost 3 to 17 s.
        None => ROUNDS,
    };
    let tolerance = match p.get("tolerance").filter(|v| !v.is_null()) {
        Some(v) => Some(v.as_f64().filter(|t| t.is_finite() && *t > 0.0).ok_or_else(|| bad(cmd, "`tolerance` must be a length in mm above 0"))?),
        None => None,
    };
    let second = match p.get("second_try").filter(|v| !v.is_null()) {
        Some(v) => Some(v.as_bool().ok_or_else(|| bad(cmd, "`second_try` is true or false"))?),
        None => None,
    };
    // The kind of model wanted: as asked here, else as the plan keeps it, else the best of the two.
    use solidcraft_doc::scan_plan::Want;
    let want = match super::super::plan::want_given(p, cmd)? {
        Some(asked) => asked,
        None => s.doc.scan_plans.get(&scan).and_then(|plan| plan.want),
    };
    if want == Some(Want::Exact) && second == Some(false) {
        return Err(bad(cmd, "`want: exact` wraps the scan and `second_try: false` forbids the wrap: give one"));
    }
    // Editable is the route's model alone; `second_try: false` says the same.
    let exact = want == Some(Want::Exact);
    let second = second.unwrap_or(true) && want != Some(Want::Editable);
    let mut steps: Vec<ScanToCadStep> = Vec::new();
    // What it is doing, for the status bar (Find All and Auto Surface report their own): a run on a
    // big scan takes minutes, and showed nothing (the industrial part, 367 s; RE-UX research
    // 2026-12-10).
    let stage = |name: &'static str| solidcraft_scan::progress::stage(name, 0, 1);
    stage("Scan to CAD: looking the scan over");
    let survey = run(s, "scan.survey", json!({"body": scan}))?;
    // Two scans the route must not build on: one in the wrong unit (a part a thousand times too
    // small reads as noise), and a wall or panel (Flat Template's, not Reconstruct's).
    let stop = |why: String| ScanToCadResult {
        body: scan.clone(),
        solid: None,
        steps: Vec::new(),
        kept: 0,
        rest: None,
        verdict: None,
        second_try: None,
        losses: vec![loss("nothing_built", "lost", "scan", why.clone())],
        next: why,
        param_warnings: Vec::new(),
    };
    if let Some(hint) = survey.get("units_hint").and_then(Value::as_str) {
        return reply(stop(format!(
            "nothing was built: the scan looks like it is in the wrong unit ({hint}); set it with mesh.units (scan.survey's next names it), then run scan.to_cad again"
        )));
    }
    if survey.get("sheet_like").and_then(Value::as_bool) == Some(true) {
        return reply(stop(
            "nothing was built: the scan is a wall or a panel, not a part; use scan.flat_template {\"outline\": \"scan\"} (or scan.panel_proposals)"
                .to_owned(),
        ));
    }
    if p.get("clean").and_then(Value::as_bool).unwrap_or(true) {
        for step in survey.get("next").and_then(Value::as_array).cloned().unwrap_or_default() {
            let Some(command) = step.get("command").and_then(Value::as_str) else { continue };
            // A tolerance given here wins over the one Survey suggests.
            if !CLEAN.contains(&command) || (command == "scan.tolerance" && tolerance.is_some()) {
                continue;
            }
            let mut params = step.get("params").cloned().filter(Value::is_object).unwrap_or(json!({}));
            if params.get("body").is_none() && params.get("scan").is_none() {
                params["body"] = json!(scan);
            }
            let done = run(s, command, params);
            steps.push(record(command, done.is_ok(), done.err().map(|e| e.to_string())));
        }
    }
    // Squared to the world first when nothing has placed it yet (no Move of it): a part built where
    // a scan happened to lie came out tilted, its sizes read as world positions (a plate's sketch
    // dimensioned 70.5 mm from the origin; RE-UX research 2026-12-10), where a reverse-engineering
    // user expects the part on its own axes. Align to Own Axes lays it on its largest flat face, longest
    // along X, over the origin, as its own step; a scan placed by hand or by a 3-2-1 is left.
    let square = match p.get("square").filter(|v| !v.is_null()) {
        Some(v) => v.as_bool().ok_or_else(|| bad(cmd, "`square` is true or false"))?,
        None => true,
    };
    let placed =
        s.doc.features.iter().any(|f| matches!(&f.kind, solidcraft_doc::FeatureKind::Move { bodies, .. } if bodies.iter().any(|b| *b == scan)));
    if square && !placed {
        stage("Scan to CAD: squaring the scan to the world");
        let done = run(s, "scan.quick_align", json!({"body": scan}));
        steps.push(record("scan.quick_align", done.is_ok(), done.err().map(|e| e.to_string())));
    }
    if let Some(t) = tolerance {
        run(s, "scan.tolerance", json!({"body": scan, "tolerance": t}))?;
        steps.push(record("scan.tolerance", true, None));
    }
    let mut find = json!({"body": scan});
    if let Some(t) = tolerance {
        find["tolerance"] = json!(t);
    }
    run(s, "scan.find_all", find)?;
    stage("Scan to CAD: reading what the shapes make");
    let read = run(s, "scan.reconstruct", json!({"body": scan}));
    let (proposals, note) = match read {
        Ok(read) => (
            read.get("proposals").and_then(Value::as_array).cloned().unwrap_or_default(),
            read.get("note").and_then(Value::as_str).map(str::to_owned),
        ),
        Err(e) => (Vec::new(), Some(e.to_string())),
    };
    let mut kept = 0;
    let mut route_wrap: Option<String> = None;
    let mut losses: Vec<ScanLoss> = Vec::new();
    // A turned body that holds less than the plan's target of the scan is not taken on the
    // reading's word: the part is stacked as well, and the one that holds more is kept.
    let target = s.doc.scan_plans.get(&scan).map_or_else(|| solidcraft_doc::scan_plan::ScanPlan::default().target(), |p| p.target());
    // The least of the scan within the tolerance of the body and the body of the scan, from a step's fit.
    let holds = |r: &Value| {
        let within = r.pointer("/fit/after/within").and_then(Value::as_f64)?;
        Some(r.pointer("/fit/after/model_on").and_then(Value::as_f64).map_or(within, |on| within.min(on)))
    };
    let planned = proposals.len();
    for (k, step) in proposals.into_iter().enumerate() {
        solidcraft_scan::progress::stage("Scan to CAD: building the features", k, planned);
        let Some(command) = step.get("command").and_then(Value::as_str).map(str::to_owned) else { continue };
        let mark = s.checkpoint();
        let subject = subject_of(&command, step.get("params").unwrap_or(&Value::Null));
        match run(s, &command, step.get("params").cloned().unwrap_or(json!({}))) {
            Ok(r) => {
                let fit = r.get("fit");
                let verdict = fit.and_then(|f| f.get("verdict")).and_then(Value::as_str).map(str::to_owned);
                let explained = fit.and_then(|f| f.pointer("/after/explained")).and_then(Value::as_f64);
                // Whether a part is turned is read from the share of its shapes that are round
                // about one axis, and a part near that line falls either side of it by how one
                // face was read (a cast bracket a third in shapes: 73 % round was stacked and held
                // 89 % of the scan, 77 % was revolved and held 31 %). So a turned body that holds
                // the scan badly is measured against the other editable route, the stack, and the
                // better of the two kept; the steps planned for the turned body go with it.
                let mut tried_other = None;
                if command == "scan.revolve_it"
                    && verdict.as_deref() == Some("first")
                    && let Some(turned) = holds(&r).filter(|h| *h < target)
                {
                    let revolved = s.doc.clone();
                    s.restore_checkpoint(mark)?;
                    let before_stack = s.checkpoint();
                    let stacked = run(s, "scan.stack_it", json!({"body": scan}));
                    let stack_holds = stacked.as_ref().ok().and_then(holds);
                    let percent = |x: f64| format!("{:.0}%", 100.0 * x);
                    if let (Ok(st), Some(stack)) = (&stacked, stack_holds.filter(|h| *h > turned + SECOND_TRY_MARGIN)) {
                        let why = format!(
                            "the turned body held {} of the scan within the tolerance, the stacked one {}: the part is stacked, and the steps planned for a turned body are left out",
                            percent(turned),
                            percent(stack)
                        );
                        losses.push(loss("route_changed", "note", subject, why.clone()));
                        steps.push(ScanToCadStep { command, kept: false, verdict, explained, why: Some(why) });
                        steps.push(ScanToCadStep {
                            command: "scan.stack_it".into(),
                            kept: true,
                            verdict: st.pointer("/fit/verdict").and_then(Value::as_str).map(str::to_owned),
                            explained: st.pointer("/fit/after/explained").and_then(Value::as_f64),
                            why: None,
                        });
                        kept += 1;
                        break;
                    }
                    s.restore_checkpoint(before_stack)?;
                    s.doc = revolved;
                    s.refresh();
                    let why = match (&stacked, stack_holds) {
                        (Err(e), _) => format!("tried in the turned body's place and refused: {e}"),
                        (_, Some(stack)) => {
                            format!("tried in the turned body's place: it held {} of the scan, the turned body {}", percent(stack), percent(turned))
                        }
                        _ => "tried in the turned body's place: its fit could not be read".to_owned(),
                    };
                    tried_other = Some(record("scan.stack_it", false, Some(why)));
                }
                // The one keep rule, for a step the reading proposed: taken back when it leaves
                // the body further from the scan, or no closer and as it was (it built nothing);
                // one with no fit to read (a step that builds no body) stays.
                let worse = !super::super::step_fit::keeps(r.get("fit"), true);
                let nothing = worse && verdict.as_deref() == Some("same");
                if nothing {
                    s.restore_checkpoint(mark)?;
                    losses.push(loss(
                        "step_taken_back",
                        "note",
                        subject,
                        format!("{command} left the model as it was (the same volume and faces), so it was taken back: what it was to build is already in the model, or was not built"),
                    ));
                } else if worse {
                    s.restore_checkpoint(mark)?;
                    // Only a note: a step that does not help is often one the model needs no more (a fillet the
                    // profile already holds); the verdict and the rest rounds say whether anything is missing.
                    losses.push(loss(
                        "step_taken_back",
                        "note",
                        subject,
                        format!("{command} left the model further from the scan, so it was taken back; if it was to build something the scan shows, that is not in the model"),
                    ));
                } else {
                    kept += 1;
                    if command == "scan.wrap_scan" {
                        route_wrap = r.get("surface").and_then(Value::as_str).map(str::to_owned);
                    }
                    if let Some(n) = r.get("set_aside").and_then(Value::as_u64).filter(|n| *n > 0) {
                        losses.push(loss(
                            "set_aside",
                            "degraded",
                            subject,
                            format!("{command} set {n} of what the scan shows aside: the kernel refused them"),
                        ));
                    }
                }
                steps.push(ScanToCadStep {
                    command,
                    kept: !worse,
                    verdict,
                    explained,
                    why: worse.then(|| if nothing { "changed nothing" } else { "worse" }.to_owned()),
                });
                steps.extend(tried_other);
            }
            Err(e) => {
                s.restore_checkpoint(mark)?;
                losses.push(loss("step_refused", "lost", subject, format!("{command} was refused: {e}")));
                steps.push(record(&command, false, Some(e.to_string())));
            }
        }
    }
    // Stacked Extrudes from Scan refused (or taken back) leaves no body: the freeform wrap, as before it was
    // proposed, so there is still a model to judge.
    if s.model.state().body(&solid).is_none() && steps.iter().any(|st| st.command == "scan.stack_it" && !st.kept) {
        let done = run(s, "scan.wrap_scan", json!({"body": scan}));
        route_wrap = done.as_ref().ok().and_then(|w| w.get("surface")).and_then(Value::as_str).map(str::to_owned);
        steps.push(record("scan.wrap_scan", done.is_ok(), done.err().map(|e| e.to_string())));
    }
    let built = s.model.state().body(&solid).is_some();
    // A wrap the route itself made is the model where it built no other: a freeform part's route
    // is the wrap alone, and was answered "nothing was built", with no model named and no
    // verdict, beside the wrap it had just kept (a water pump's housing, 2026-12-08).
    let route_wrap = route_wrap.filter(|w| !built && s.model.state().body(w).is_some());
    if built && rest > 0 {
        stage("Scan to CAD: building what is left");
    }
    let mut rest = (built && rest > 0)
        .then(|| run(s, "scan.reconstruct_rest", json!({"body": scan, "rounds": rest})).unwrap_or_else(|e| json!({"error": e.to_string()})));
    stage("Scan to CAD: checking the model against the scan");
    let mut verdict = built.then(|| run(s, "scan.verdict", json!({"body": scan, "model": solid})).ok()).flatten();
    // The features' values set again against the scan (Fit Features to Scan), where the verdict
    // names features holding the model off it: each builder reads a value once and never looks at
    // what it built. In about the time the build took, and nothing where none is named.
    let named = verdict.as_ref().and_then(|v| v.pointer("/form/model/features")).and_then(Value::as_array).is_some_and(|f| !f.is_empty());
    // Not where the closest copy is asked for: the wrap takes the model's place (a cast bracket's
    // copy spent 146 s fitting values the wrap then replaced, 2026-12-11).
    if built && named && !exact {
        stage("Scan to CAD: fitting the features' values to the scan");
        let seconds = started.elapsed().as_secs_f64().clamp(FIT_LEAST, FIT_MOST);
        let done = run(s, "scan.fit_features", json!({"scan": scan, "body": solid, "seconds": seconds}));
        let changed = done.as_ref().ok().and_then(|d| d.get("changed")).and_then(Value::as_array).map_or(0, Vec::len);
        steps.push(record("scan.fit_features", done.is_ok(), done.err().map(|e| e.to_string())));
        if changed > 0 {
            verdict = run(s, "scan.verdict", json!({"body": scan, "model": solid})).ok();
        }
    }
    if let Some(wrap) = &route_wrap {
        verdict = run(s, "scan.verdict", json!({"body": scan, "model": wrap})).ok();
        losses.push(loss(
            "freeform",
            "degraded",
            "scan",
            format!("the route built no features; its model is the wrap `{wrap}`. A wrap is a freeform body: its faces are not features to edit"),
        ));
    }
    // The second try. Someone running Scan to CAD came for CAD: where the route built a model of
    // features, that model is the result, shown, whatever share of the scan it holds; the verdict
    // and `next` say how far off it is, and point to the closest copy (`want: exact`). A
    // freeform wrap put in its place hid a draft to edit behind a body with no features
    // (block_s03: a solid holding 97 % replaced by a 503-face wrap; RE-UX research 2026-12-10).
    // The scan is wrapped only where nothing was built, or when the closest copy is asked for.
    // Short is the verdict's own fit: the least of the scan on the model and the model on the
    // scan under the target, or a place a feature wide off. (The model's share leaves out what
    // lies past the scan's open rim, so a model right where the scan has surface, on a scan with
    // surface missing, is not short.)
    let route_fit = verdict.as_ref().and_then(fit_of);
    let route_share = route_fit.map_or(0.0, |f| f.holds());
    let short = !built || route_fit.is_none_or(|f| !f.met());
    let wrapped_already = steps.iter().any(|st| st.command == "scan.wrap_scan");
    let mut model = built.then(|| solid.clone()).or_else(|| route_wrap.clone());
    let mut second_try = None;
    // Asked for the closest copy, the wrap is tried whatever the route's model holds.
    if second && (!built || exact) && !wrapped_already {
        let mark = s.checkpoint();
        let wrap = run(s, "scan.wrap_scan", json!({"body": scan}));
        steps.push(record("scan.wrap_scan", wrap.is_ok(), wrap.as_ref().err().map(|e| e.to_string())));
        let wrap_body = wrap.as_ref().ok().and_then(|w| w.get("surface")).and_then(Value::as_str).map(str::to_owned);
        let wrap_verdict = wrap_body.as_ref().and_then(|body| run(s, "scan.verdict", json!({"body": scan, "model": body})).ok());
        let wrap_share = wrap_verdict.as_ref().and_then(fit_of).map(|f| f.holds());
        // The wrap takes the route's place when it holds clearly more; asked for the closest
        // copy, when it holds no less.
        let takes = wrap_share.is_some_and(|w| if exact { w >= route_share } else { w > route_share + SECOND_TRY_MARGIN });
        // Both kept, the one that holds less of the scan hidden: the route's features stay to edit
        // (they were taken out unseen; scan audit, rank 21).
        let hide = |s: &mut Session, body: &str| run(s, "browser.visibility", json!({"visible": false, "items": [body]})).is_ok();
        let percent = |x: f64| format!("{:.0}%", 100.0 * x);
        if takes && (!built || hide(s, &solid)) {
            let body = wrap_body.clone().unwrap_or_default();
            verdict = run(s, "scan.verdict", json!({"body": scan, "model": body})).ok();
            kept = 1;
            // The rest rounds were the route's: with its model gone, so is what they left open.
            rest = None;
            model = Some(body.clone());
            let why = if built {
                format!(
                    "the route's model `{solid}` held {} of the scan within the tolerance; the wrap `{body}` holds {} (each the least of the scan on it and it on the scan), so the wrap is shown and `{solid}` hidden, its features kept to edit",
                    percent(route_share),
                    percent(wrap_share.unwrap_or(0.0))
                )
            } else {
                format!(
                    "the route built nothing; the wrap `{body}` holds {} of the scan within the tolerance, both ways",
                    percent(wrap_share.unwrap_or(0.0))
                )
            };
            losses.push(loss(
                "freeform",
                "degraded",
                "scan",
                format!("{why}. A wrap is a freeform body: its faces are not features to edit. The route's model is hidden, not gone; scan.to_cad {{\"second_try\": false}} builds without the wrap"),
            ));
            second_try = Some(ScanSecondTry {
                kept: "wrap".into(),
                route: route_share,
                wrap: wrap_share,
                route_body: built.then(|| solid.clone()),
                wrap_body,
                why,
            });
        } else {
            // The wrap kept hidden beside the route's model when it holds less; taken back when
            // it was refused or cannot be hidden.
            let kept_hidden = wrap_body.as_deref().is_some_and(|w| hide(s, w));
            if !kept_hidden {
                s.restore_checkpoint(mark)?;
            }
            // The verdict kept for the design as it is now: the route's again.
            if built {
                verdict = run(s, "scan.verdict", json!({"body": scan, "model": solid})).ok();
            }
            if let Some(last) = steps.last_mut() {
                last.kept = kept_hidden;
            }
            let why = match (wrap_share, wrap.as_ref()) {
                (Some(w), _) if takes => {
                    format!(
                        "the wrap holds {} of the scan against the route's {}, but the route's model could not be hidden, so it stays shown",
                        percent(w),
                        percent(route_share)
                    )
                }
                (Some(w), _) => format!(
                    "the wrap holds {} of the scan, no clear gain on the route's {}, so the route's model is shown and the wrap kept hidden beside it",
                    percent(w),
                    percent(route_share)
                ),
                (None, Err(e)) => format!("Auto Surface was refused: {e}"),
                (None, Ok(_)) => "the wrap could not be read against the scan".to_owned(),
            };
            second_try = Some(ScanSecondTry {
                kept: "route".into(),
                route: route_share,
                wrap: wrap_share,
                route_body: built.then(|| solid.clone()),
                wrap_body: wrap_body.filter(|_| kept_hidden),
                why,
            });
        }
    }
    let built = model.is_some();
    let solid = model.clone().unwrap_or(solid);
    let next = if !built {
        let why = note.unwrap_or_else(|| "Reconstruct read no prism, turned part or other route it can build".to_owned());
        format!(
            "nothing was built: {why}. For a freeform part try scan.wrap_scan {{}} or scan.fit_patches {{}}; for a part Reconstruct misreads, fit and model by hand (scan.fit_plane, scan.fit_cylinder, scan.section)"
        )
    } else if verdict.as_ref().and_then(|v| v.get("verdict")).and_then(Value::as_str) == Some("met") {
        format!("`{solid}` meets the plan's target")
    } else if short && second_try.is_none() && !wrapped_already {
        format!(
            "`{solid}` is built but not done: the verdict's issues, places and next say what is open; work on those places. For a freeform copy closer to the scan (no features to edit), scan.to_cad {{\"want\": \"exact\"}} or scan.wrap_scan {{}}"
        )
    } else {
        format!("`{solid}` is built but not done: the verdict's issues, places and next say what is open; work on those places")
    };
    if !built {
        losses.push(loss("nothing_built", "lost", "scan", next.clone()));
    }
    losses.extend(losses_after(rest.as_ref(), verdict.as_ref()));
    // The tolerance goes first when it is coarse: it can be why the rest is missing.
    let size =
        survey.get("own_size").and_then(Value::as_array).map_or(0.0, |a| a.iter().filter_map(Value::as_f64).map(|v| v * v).sum::<f64>().sqrt());
    if let Some(note) = coarse_tolerance(super::super::tolerance::of(s, &scan), size) {
        losses.insert(0, note);
    }
    reply(ScanToCadResult { body: scan, solid: model, steps, kept, rest, verdict, second_try, next, losses, param_warnings: Vec::new() })
}
