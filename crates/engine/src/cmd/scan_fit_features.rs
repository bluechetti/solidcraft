//! Fit Features to Scan (`scan.fit_features`): the values of the features a model was built with
//! from a scan (an extrude's depth, a draft, a fillet's radius) set again, one at a time, against
//! the scan. A builder reads each value once, off a slice or a share of the scan, and never looks
//! at the body it built; here the body is judged as the verdict judges it, both ways (the scan
//! within the tolerance of the model, and the model of the scan), and a value is moved only where
//! both agree better. The features that hold the most of the model off the scan are tried first.
//! It changes values only: no feature is added or taken away. One undo step.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::CommandSpec;
use crate::doc::FeatureKind;
use crate::params::{bad, num, str_};
use crate::schema::scan_fit_features::{ScanFitChange, ScanFitFeaturesParams, ScanFitFeaturesResult, ScanFitShares};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session};

const CONTRACT: TypedContract<ScanFitFeaturesParams> = TypedContract::new();

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new("scan.fit_features", "Fit Features to Scan", crate::checked!("scan.fit_features", fit_features))
    .at("SCAN", "RECONSTRUCT")
    .icon("curvature_map")
    .contract(&CONTRACT)
    .output(output_schema_for::<ScanFitFeaturesResult>)
    .params("scan?: mesh body (default: the selected or only one); body?: the model built from it (default: the only solid body); tries?: integer (default 20: the most values tried, the same on every machine); seconds?: number (default 120: a cap on the time spent trying values; it stops between tries); features?: integer (default 12: the most features tried, those holding the most of the model off the scan first): each value of those features (depths, drafts, radii) moved a step each way, again while it helps, and kept only where the scan and the model agree better both ways at the scan's tolerance → scan, body, before {scan, model}, after {scan, model}, changed [{feature, parameter, from, to}], tried, seconds, note")];

/// Most seconds spent, and most features tried, when not given.
const SECONDS: f64 = 120.0;
/// Most tries when not given: what makes the search the same on every machine (the time, a cap
/// past it, is not: a busy machine got through fewer tries and kept other values, the bracket 308
/// faces one run and 283 another, 2026-12-13). 20: on the bracket 40 tries gained 0.003 points
/// of the model for 36 s more, 60 nothing more (2026-12-13).
const TRIES: usize = 20;
const FEATURES: usize = 12;
/// A length is moved by this many of the scan's tolerances at a time, an angle by this many
/// degrees.
const LENGTH_STEP: f64 = 1.0;
const ANGLE_STEP: f64 = 0.5;
/// Most steps one way from where a value stood.
const MOST_STEPS: usize = 4;
/// A value is not tried where each try would build more than this many features again (those
/// from its feature to the end of the timeline, or to where it is rolled back to): a count, not
/// a time, so a slower machine tries the same values. A car rim's revolve has 118 after it, 33 to
/// 80 s a try, and none kept in 167 s (2026-12-12); the bracket's tries build at most 39 rolled
/// back and 75 for a round's radius (2026-12-13).
const MOST_REBUILT: usize = 80;
/// While no value has gained, a value is not tried where each try would build more than this many
/// edges on a spline or a traced curve again ([`freeform_rebuilt`]): booleans on freeform faces
/// are where a rebuild's time goes. A car rim's barrel builds 7,233 to 8,743 such edges again (its
/// hub-hole cuts and patterns on the lofted spokes), 26 to 90 s a try, none kept; the bracket's
/// tries build at most 2,258, about 1 s, several kept (2026-12-13). Half way, on a log scale,
/// between the two.
const MOST_FREEFORM_REBUILT: usize = 4000;
/// A change is kept when neither side loses more than this share and the two gain at least
/// twice it together: a sample's own scatter is about a ten-thousandth.
const NOISE: f64 = 1e-4;

fn run(s: &mut Session, id: &str, p: Value) -> Result<Value> {
    super::super::find_command(id).ok_or_else(|| EngineError::UnknownCommand(id.into()))?.run_nested(s, &p)
}

/// The scan's and the model's shares within the tolerance of each other, from the same sample the
/// Scan to CAD steps are judged by.
fn shares(s: &Session, scan: &str, body: &str) -> Option<ScanFitShares> {
    let sample = super::step_fit::sample(s, scan, body)?;
    Some(ScanFitShares { scan: sample.within, model: sample.model_on? })
}

/// How many of the timeline's features fail as the design stands.
fn failing(s: &Session) -> usize {
    s.model.results.iter().filter(|r| r.error.is_some()).count()
}

fn better(after: ScanFitShares, before: ScanFitShares) -> bool {
    after.scan >= before.scan - NOISE && after.model >= before.model - NOISE && after.scan + after.model >= before.scan + before.model + 2.0 * NOISE
}

/// A feature value: its parameter, its value, and whether it is an angle (degrees) or a length.
struct Trial {
    feature: String,
    name: String,
    value: f64,
    angle: bool,
    /// The feature's place in the timeline, and whether it is a round or chamfer.
    at: usize,
    blend: bool,
}

fn expression(v: f64, angle: bool) -> String {
    if angle { format!("{v} deg") } else { format!("{v} mm") }
}

/// The edges on a spline or a traced curve that building again from feature `at` makes: each
/// feature from there that changes a solid counts every such edge of the solid it leaves. A
/// count, read from the design as it stands, not a time.
pub(crate) fn freeform_rebuilt(s: &Session, at: usize) -> usize {
    let results = &s.model.results;
    let mut edges = 0;
    for (k, r) in results.iter().enumerate().skip(at) {
        let before = k.checked_sub(1).and_then(|j| results.get(j));
        for b in r.state.bodies.iter().filter(|b| !b.body.is_mesh()) {
            if before.is_some_and(|p| p.state.bodies.iter().any(|q| q.body.same(&b.body))) {
                continue;
            }
            edges += (0..b.body.edge_count())
                .filter(|&e| matches!(b.body.edge_curve_kind(e), solidcraft_kernel::EdgeCurveKind::Spline | solidcraft_kernel::EdgeCurveKind::Other))
                .count();
        }
    }
    edges
}

/// The search over values: each stepped each way while it helps, a step kept only where both
/// sides agree better.
struct Search<'a> {
    scan: &'a str,
    body: &'a str,
    tolerance: f64,
    started: std::time::Instant,
    seconds: f64,
    tried: usize,
    /// The most tries in all.
    most_tries: usize,
    /// The longest a try has taken, seconds.
    longest: f64,
    /// The values not tried: each try would build too many features again ([`MOST_REBUILT`]).
    too_big: std::collections::BTreeSet<String>,
    /// The values not tried while none had gained, by feature: each try would build too many
    /// freeform edges again ([`MOST_FREEFORM_REBUILT`]), with the most it would build.
    costly: BTreeMap<String, (usize, usize)>,
    /// Features failing before any change: a change that makes more fail is never kept.
    failing: usize,
    changed: Vec<ScanFitChange>,
    /// Which changed values are angles, by parameter.
    angles: BTreeMap<String, bool>,
}

impl Search<'_> {
    /// `trials` searched from `now` (the shares as the design stands); the shares it leaves.
    fn values(&mut self, s: &mut Session, trials: &[&Trial], mut now: ScanFitShares) -> ScanFitShares {
        for t in trials {
            if s.doc.marker.unwrap_or(s.doc.features.len()).saturating_sub(t.at) > MOST_REBUILT {
                self.too_big.insert(t.name.clone());
                continue;
            }
            if self.changed.is_empty() {
                let freeform = freeform_rebuilt(s, t.at);
                if freeform > MOST_FREEFORM_REBUILT {
                    let entry = self.costly.entry(t.feature.clone()).or_insert((0, 0));
                    *entry = (entry.0 + 1, entry.1.max(freeform));
                    continue;
                }
            }
            let mut out_of_time = false;
            let step = if t.angle { ANGLE_STEP } else { LENGTH_STEP * self.tolerance };
            // Where an earlier pass left it.
            let at = self.changed.iter().find(|c| c.parameter == t.name).map_or(t.value, |c| c.to);
            let (mut kept, mut set) = (at, at);
            // The design at the kept value, with its evaluation: a try that is not kept goes back
            // to it as it was, its results taken as they were. Setting the value again was an
            // edit of its own, which built every feature after it again (a car rim's last value
            // put back: 138 s).
            let mut at_kept = s.keep_design();
            for way in [1.0, -1.0] {
                for _ in 0..MOST_STEPS {
                    // The tries are the budget, so the same design and scan give the same values on
                    // any machine however busy; the time is only a cap past them (no try begun that
                    // would end past it).
                    if self.tried >= self.most_tries || self.started.elapsed().as_secs_f64() + self.longest > self.seconds {
                        out_of_time = true;
                        break;
                    }
                    let next = kept + way * step;
                    // A length the feature holds positive (a depth, a radius) stays positive.
                    if !t.angle && at > 0.0 && next <= 0.0 {
                        break;
                    }
                    self.tried += 1;
                    let begun = std::time::Instant::now();
                    // Straight from where the design stands: a step back to the kept value and on
                    // the other way would build it twice.
                    let measured = run(s, "parameters.change", json!({"name": t.name, "expression": expression(next, t.angle)}))
                        .ok()
                        .filter(|_| failing(s) <= self.failing)
                        .and_then(|_| shares(s, self.scan, self.body));
                    set = next;
                    self.longest = self.longest.max(begun.elapsed().as_secs_f64());
                    match measured {
                        Some(after) if better(after, now) => {
                            (kept, now) = (next, after);
                            at_kept = s.keep_design();
                            // Said as soon as it is kept: the time can run out at the next try.
                            match self.changed.iter_mut().find(|c| c.parameter == t.name) {
                                Some(c) => c.to = kept,
                                None => {
                                    self.changed.push(ScanFitChange {
                                        feature: t.feature.clone(),
                                        parameter: t.name.clone(),
                                        from: t.value,
                                        to: kept,
                                    });
                                    self.angles.insert(t.name.clone(), t.angle);
                                }
                            }
                        }
                        _ => break,
                    }
                }
                // Moved this way, or out of time: the other way is not tried.
                if kept != at || out_of_time {
                    break;
                }
            }
            if set != kept {
                s.put_back_design(&at_kept);
            }
            if out_of_time {
                break;
            }
        }
        now
    }
}

/// The design built again from `original` (as it came) with only the values `changed` keeps, in
/// one change: one rebuild, which also rolls a rolled-back timeline forward. Putting each tried
/// value back by its number left a design that rebuilt otherwise than it had (a round re-picked
/// on a changed body failed on the next full rebuild, the bracket's Fillet from Scan 14.5,
/// 2026-12-12). Whether it held (no more features failing than `failing`; else the design is left
/// as it came), and how many seconds it took.
fn settle(s: &mut Session, original: &crate::KeptDesign, changed: &[ScanFitChange], angles: &BTreeMap<String, bool>, failing0: usize) -> (bool, f64) {
    let started = std::time::Instant::now();
    let kept: serde_json::Map<String, Value> =
        changed.iter().map(|c| (c.parameter.clone(), Value::String(expression(c.to, angles.get(&c.parameter).copied().unwrap_or(false))))).collect();
    // The design as it came, its results taken as they were ([`Session::put_back_design`]),
    // then the values kept in one change.
    s.put_back_design(original);
    let applied = if kept.is_empty() { Ok(()) } else { run(s, "parameters.change", json!({"changes": kept})).map(|_| ()) };
    let held = applied.is_ok() && failing(s) <= failing0;
    if !held {
        s.put_back_design(original);
    }
    (held, started.elapsed().as_secs_f64())
}

/// The values the pass before the rounds moved are built again with the last left out at most
/// this many times more (each a rebuild of the whole design) before all are put back.
const MOST_MENDS: usize = 3;

/// The pass before the rounds leaves this share of the time for the design to be built again
/// after it: the bracket's rebuild took 22 to 28 s of a 60 s budget (2026-12-13).
const SETTLE_SHARE: f64 = 0.4;

fn fit_features(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.fit_features";
    let started = std::time::Instant::now();
    let seconds = num(p, "seconds").filter(|v| v.is_finite() && *v > 0.0).unwrap_or(SECONDS);
    let most_tries = p.get("tries").and_then(Value::as_u64).map_or(TRIES, |n| n as usize);
    let most = p.get("features").and_then(Value::as_u64).map_or(FEATURES, |n| n as usize);
    let (scan, body) = {
        let state = s.model.state();
        let scan = match str_(p, "scan").filter(|n| !n.trim().is_empty()) {
            Some(n) => n.to_owned(),
            None => {
                let scans: Vec<&str> = state.bodies.iter().filter(|b| b.body.is_mesh()).map(|b| b.name.as_str()).collect();
                match scans.as_slice() {
                    [one] => (*one).to_owned(),
                    _ => return Err(bad(cmd, "name the scan (`scan`): there is not exactly one")),
                }
            }
        };
        let body = match str_(p, "body").filter(|n| !n.trim().is_empty()) {
            Some(n) => n.to_owned(),
            None => {
                let solids: Vec<&str> = state.bodies.iter().filter(|b| !b.body.is_mesh()).map(|b| b.name.as_str()).collect();
                match solids.as_slice() {
                    [one] => (*one).to_owned(),
                    _ => return Err(bad(cmd, "name the model (`body`): there is not exactly one solid body")),
                }
            }
        };
        if state.body(&scan).is_none_or(|b| !b.body.is_mesh()) {
            return Err(bad(cmd, format!("`{scan}` is not a scan")));
        }
        if state.body(&body).is_none_or(|b| b.body.is_mesh()) {
            return Err(bad(cmd, format!("`{body}` is not a solid body")));
        }
        (scan, body)
    };
    let before = shares(s, &scan, &body).ok_or_else(|| bad(cmd, "the model cannot be measured against the scan"))?;
    // The design as it came: what is built again at the end with only the values kept.
    let original = s.keep_design();
    let tolerance = super::tolerance::budget(s, &scan).tolerance;
    // The features holding the most of the model off the scan, from the verdict's own reading.
    let verdict = run(s, "scan.verdict", json!({"scan": scan, "model": body, "form": true}))?;
    let ranked: Vec<String> = verdict
        .pointer("/form/model/features")
        .and_then(Value::as_array)
        .map(|fs| fs.iter().filter_map(|f| f.get("feature").and_then(Value::as_str).map(str::to_owned)).collect())
        .unwrap_or_default();
    // Each one's values: its own parameters that hold a length or an angle.
    let listed = run(s, "parameters.list", json!({}))?;
    let mut values: BTreeMap<String, (f64, bool)> = BTreeMap::new();
    // A design's own named values (a rib's width), and which feature value names one alone.
    let mut named: BTreeMap<String, (f64, bool)> = BTreeMap::new();
    let mut names_one: BTreeMap<String, String> = BTreeMap::new();
    for prm in listed.get("parameters").and_then(Value::as_array).into_iter().flatten() {
        let (Some(name), Some(value)) = (prm.get("name").and_then(Value::as_str), prm.get("value").and_then(Value::as_f64)) else { continue };
        let source = prm.get("source").and_then(Value::as_str);
        if source == Some("feature")
            && let Some(expression) = prm.get("expression").and_then(Value::as_str)
            && !expression.is_empty()
            && expression.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && expression.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        {
            names_one.insert(name.to_owned(), expression.to_owned());
        }
        if source == Some("user") && value.is_finite() {
            match prm.get("unit").and_then(Value::as_str).unwrap_or_default() {
                "deg" => {
                    named.insert(name.to_owned(), (value, true));
                }
                "mm" | "" => {
                    named.insert(name.to_owned(), (value, false));
                }
                _ => {}
            }
        }
        if source != Some("feature") || !value.is_finite() {
            continue;
        }
        let unit = prm.get("unit").and_then(Value::as_str).unwrap_or_default();
        match unit {
            "deg" => {
                values.insert(name.to_owned(), (value, true));
            }
            "mm" | "" => {
                values.insert(name.to_owned(), (value, false));
            }
            _ => {}
        }
    }
    let mut trials: Vec<Trial> = Vec::new();
    for name in ranked.iter().take(most) {
        // Every feature of that name (a builder's sketch is named as its feature is), and the rounds
        // Stack It made on the same loop: a fillet or chamfer named for the loop's number and its
        // own ("Fillet from Scan 4.2" rounds an edge of "Extrude from Scan 4").
        let loop_number = name.rsplit(' ').next().filter(|k| k.parse::<u32>().is_ok()).map(|k| format!(" {k}."));
        let its_round = |f: &solidcraft_doc::Feature| {
            matches!(f.kind, FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. })
                && loop_number
                    .as_ref()
                    .is_some_and(|k| f.name.rfind(k.as_str()).is_some_and(|at| f.name.get(at + k.len()..).is_some_and(|n| n.parse::<u32>().is_ok())))
        };
        // A feature lofted through sections of its own ("Rib from Scan 5.1 Section 1"): the values
        // they name (its width, its crown), not each point's own dimension.
        let its_section = |f: &solidcraft_doc::Feature| f.name.strip_prefix(name.as_str()).is_some_and(|rest| rest.starts_with(" Section "));
        for (at, f) in s.doc.features.iter().enumerate().filter(|(_, f)| f.name == *name || its_round(f) || its_section(f)) {
            let blend = matches!(f.kind, FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. });
            let section = f.name != *name && its_section(f);
            for param in &f.param_names {
                // A section's dimension that is the rib's own named value: that value, once.
                if let Some(own) = names_one.get(param).filter(|own| named.contains_key(*own)) {
                    if let (Some(&(value, angle)), false) = (named.get(own), trials.iter().any(|t| t.name == *own)) {
                        trials.push(Trial { feature: f.name.clone(), name: own.clone(), value, angle, at, blend });
                    }
                    continue;
                }
                if section {
                    continue;
                }
                if let Some(&(value, angle)) = values.get(param) {
                    trials.push(Trial { feature: f.name.clone(), name: param.clone(), value, angle, at, blend });
                }
            }
        }
    }
    let mut search = Search {
        scan: &scan,
        body: &body,
        tolerance,
        started,
        seconds,
        tried: 0,
        most_tries,
        longest: 0.0,
        too_big: std::collections::BTreeSet::new(),
        costly: BTreeMap::new(),
        failing: failing(s),
        changed: Vec::new(),
        angles: BTreeMap::new(),
    };
    // The values before the rounds first, with the timeline rolled back to just before the first
    // round after them: a value there rebuilt the bracket's 35 rounds on every try (9 s of 11).
    // Then all of it built again and judged as a whole: kept only where both sides agree better
    // than before, with the rounds, else every value put back.
    let (shapes, blends): (Vec<&Trial>, Vec<&Trial>) = trials.iter().partition(|t| !t.blend);
    // (Those built after the rounds, a boss's ribs, wait for the pass with every feature built.)
    let first = shapes.iter().map(|t| t.at).min();
    let first_round = first.and_then(|first| {
        s.doc
            .features
            .iter()
            .enumerate()
            .skip(first + 1)
            .find(|(_, f)| matches!(f.kind, FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. }))
            .map(|(k, _)| k)
    });
    let early: Vec<&Trial> = shapes.iter().copied().filter(|t| first_round.is_none_or(|k| t.at < k)).collect();
    let mut now = before;
    let mut first_pass = String::new();
    let mut rolled_any = false;
    let mut rebuilt = String::new();
    // How long building the design again takes: what each pass leaves time for after it.
    let mut rebuild = 0.0;
    if !shapes.is_empty() {
        // (A marker moved by a nested command is evaluated by the next edit only: refreshed here.)
        let rolled = first_round.is_some_and(|k| run(s, "timeline.roll_to", json!({"position": k})).is_ok());
        if rolled {
            s.refresh();
            rolled_any = true;
        }
        // The rolled pass leaves a share of the time for the design to be built again after it.
        let whole = search.seconds;
        search.seconds = whole * (1.0 - SETTLE_SHARE);
        let searched = shares(s, &scan, &body).map(|at_start| search.values(s, &early, at_start));
        search.seconds = whole;
        // Built again as it came with the values kept: the timeline rolled forward in the same
        // rebuild.
        let found = search.changed.len();
        let (mut held, took) = settle(s, &original, &search.changed, &search.angles, search.failing);
        rebuild = took;
        let mut after = if held { shares(s, &scan, &body) } else { None };
        // Where all of them together fail with the rounds, or fit worse, the last moved left out,
        // one more each time, up to [`MOST_MENDS`] times: on the bracket 40 tries moved 4 values
        // that together left it worse, where 20 tries moved 2 that held (2026-12-13).
        let fits = |held: bool, after: Option<ScanFitShares>, now: ScanFitShares| held && after.is_some_and(|a| found == 0 || better(a, now));
        let mut kept = found;
        let mut mends = 0;
        while !fits(held, after, now) && kept > 1 && mends < MOST_MENDS {
            kept -= 1;
            mends += 1;
            held = settle(s, &original, search.changed.get(..kept).unwrap_or_default(), &search.angles, search.failing).0;
            after = if held { shares(s, &scan, &body) } else { None };
        }
        if let Some(rolled_to) = searched {
            match after.filter(|_| fits(held, after, now)) {
                Some(fitted) => {
                    search.changed.truncate(kept);
                    now = fitted;
                    if kept < found {
                        first_pass = format!(
                            "; before the rounds {found} value(s) moved, {kept} kept: with the rest the design fitted worse or a feature failed"
                        );
                    }
                }
                None => {
                    if held {
                        s.put_back_design(&original);
                    }
                    search.changed.clear();
                    first_pass = match after.filter(|_| held) {
                        Some(after) => format!(
                            "; before the rounds {found} value(s) moved (the scan {:.1} %, the model {:.1} % without the rounds), put back: with the rounds the scan {:.1} %, the model {:.1} %",
                            100.0 * rolled_to.scan,
                            100.0 * rolled_to.model,
                            100.0 * after.scan,
                            100.0 * after.model
                        ),
                        None => format!("; before the rounds {found} value(s) moved, put back: a feature failed with them"),
                    };
                }
            }
        }
    }
    // Then, as time allows, the same values again with every feature built (without its rounds a
    // part's edges stand sharp where the scan is round, and a value judged so stops short), and
    // the rounds' radii; time left for one more rebuild after them.
    search.seconds = (search.seconds - rebuild).max(0.0);
    let tried_before = search.tried;
    // Only what the rolled pass could not reach (built after the rounds) and the values it moved
    // (judged without the rounds, a value stops short of where it fits with them), each try
    // counted as long as building the design again took: a try with every round built took 22 s
    // on the bracket, one with the timeline rolled back 3 s (2026-12-13).
    let moved: Vec<String> = search.changed.iter().map(|c| c.parameter.clone()).collect();
    let late: Vec<&Trial> =
        shapes.iter().copied().filter(|t| !rolled_any || first_round.is_some_and(|k| t.at >= k) || moved.contains(&t.name)).collect();
    let rolled_longest = search.longest;
    search.longest = search.longest.max(rebuild);
    if !late.is_empty() {
        now = search.values(s, &late, now);
    }
    // A round's radius rebuilds only from the round on: its tries are timed as they go.
    search.longest = rolled_longest;
    if !blends.is_empty() {
        now = search.values(s, &blends, now);
    }
    if search.tried > tried_before {
        let kept = search.changed.len();
        let (held, _) = settle(s, &original, &search.changed, &search.angles, search.failing);
        if held {
            now = shares(s, &scan, &body).unwrap_or(now);
        } else {
            if kept > 0 {
                rebuilt = format!("; the {kept} value(s) kept put back: built again from the design as it came, a feature failed with them");
            }
            search.changed.clear();
            now = before;
        }
    }
    let stalled = if search.too_big.is_empty() {
        String::new()
    } else {
        format!("; {} value(s) not tried: each try would build more than {MOST_REBUILT} features again", search.too_big.len())
    };
    let costly: String = search
        .costly
        .iter()
        .map(|(feature, (values, edges))| {
            format!("; {values} value(s) of {feature} not tried while none had gained: each try would build {edges} edges on a spline or traced curve again (more than {MOST_FREEFORM_REBUILT})")
        })
        .collect();
    let (changed, tried) = (search.changed, search.tried);
    let note = format!(
        "{} of {} values tried changed ({} tries in {:.0} s): the scan within the tolerance {:.1} % to {:.1} %, the model {:.1} % to {:.1} %",
        changed.len(),
        trials.len(),
        tried,
        started.elapsed().as_secs_f64(),
        100.0 * before.scan,
        100.0 * now.scan,
        100.0 * before.model,
        100.0 * now.model
    ) + first_pass.as_str()
        + stalled.as_str()
        + costly.as_str()
        + rebuilt.as_str();
    serde_json::to_value(ScanFitFeaturesResult {
        scan: scan.clone(),
        body: body.clone(),
        before,
        after: now,
        changed,
        tried,
        seconds: started.elapsed().as_secs_f64(),
        note,
    })
    .map_err(|e| EngineError::Other(e.to_string()))
}
