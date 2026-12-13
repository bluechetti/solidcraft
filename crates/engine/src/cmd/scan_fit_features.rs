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
use crate::params::{bad, num, str_};
use crate::schema::scan_fit_features::{ScanFitChange, ScanFitFeaturesParams, ScanFitFeaturesResult, ScanFitShares};
use crate::schema::{TypedContract, output_schema_for};
use crate::doc::FeatureKind;
use crate::{EngineError, Result, Session};

const CONTRACT: TypedContract<ScanFitFeaturesParams> = TypedContract::new();

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new("scan.fit_features", "Fit Features to Scan", crate::checked!("scan.fit_features", fit_features))
    .at("SCAN", "RECONSTRUCT")
    .icon("curvature_map")
    .contract(&CONTRACT)
    .output(output_schema_for::<ScanFitFeaturesResult>)
    .params("scan?: mesh body (default: the selected or only one); body?: the model built from it (default: the only solid body); seconds?: number (default 120: the most spent trying values; it stops between tries); features?: integer (default 12: the most features tried, those holding the most of the model off the scan first): each value of those features (depths, drafts, radii) moved a step each way, again while it helps, and kept only where the scan and the model agree better both ways at the scan's tolerance → scan, body, before {scan, model}, after {scan, model}, changed [{feature, parameter, from, to}], tried, seconds, note")];

/// Most seconds spent, and most features tried, when not given.
const SECONDS: f64 = 120.0;
const FEATURES: usize = 12;
/// A length is moved by this many of the scan's tolerances at a time, an angle by this many
/// degrees.
const LENGTH_STEP: f64 = 1.0;
const ANGLE_STEP: f64 = 0.5;
/// Most steps one way from where a value stood.
const MOST_STEPS: usize = 4;
/// The search stops once a try has taken more than this share of the seconds: a part that takes
/// that long to build again gets too few tries to gain (a car rim's 121 features, 80 s a try of
/// 120, two tries in 167 s, none kept, 2026-12-12).
const MOST_A_TRY: f64 = 0.25;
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

/// The search over values: each stepped each way while it helps, a step kept only where both
/// sides agree better.
struct Search<'a> {
    scan: &'a str,
    body: &'a str,
    tolerance: f64,
    started: std::time::Instant,
    seconds: f64,
    tried: usize,
    /// The longest a try has taken, seconds.
    longest: f64,
    /// Features failing before any change: a change that makes more fail is never kept.
    failing: usize,
    changed: Vec<ScanFitChange>,
    /// Which changed values are angles, by parameter.
    angles: BTreeMap<String, bool>,
}

impl Search<'_> {
    /// A try has taken more than [`MOST_A_TRY`] of the time.
    fn too_slow(&self) -> bool {
        self.longest > MOST_A_TRY * self.seconds
    }

    /// `trials` searched from `now` (the shares as the design stands); the shares it leaves.
    fn values(&mut self, s: &mut Session, trials: &[&Trial], mut now: ScanFitShares) -> ScanFitShares {
        for t in trials {
            let mut out_of_time = false;
            let step = if t.angle { ANGLE_STEP } else { LENGTH_STEP * self.tolerance };
            // Where an earlier pass left it.
            let at = self.changed.iter().find(|c| c.parameter == t.name).map_or(t.value, |c| c.to);
            let (mut kept, mut set) = (at, at);
            for way in [1.0, -1.0] {
                for _ in 0..MOST_STEPS {
                    // No try begun that would end past the time, or once one has taken too long.
                    if self.started.elapsed().as_secs_f64() + self.longest > self.seconds || self.too_slow() {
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
                            // Said as soon as it is kept: the time can run out at the next try.
                            match self.changed.iter_mut().find(|c| c.parameter == t.name) {
                                Some(c) => c.to = kept,
                                None => {
                                    self.changed.push(ScanFitChange { feature: t.feature.clone(), parameter: t.name.clone(), from: t.value, to: kept });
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
                let _ = run(s, "parameters.change", json!({"name": t.name, "expression": expression(kept, t.angle)}));
            }
            if out_of_time {
                break;
            }
        }
        now
    }

    /// The values changed put back one at a time, the last first, until no more features fail
    /// than before and both sides agree better than `before`: the shares then, or `None` once
    /// all are put back. Each try builds the whole design again.
    fn mend(&mut self, s: &mut Session, before: ScanFitShares) -> Option<ScanFitShares> {
        while let Some(c) = self.changed.pop() {
            // Out of time: each step back is a rebuild; the rest are put back at once.
            if self.started.elapsed().as_secs_f64() > self.seconds {
                self.changed.push(c);
                return None;
            }
            let angle = self.angles.get(&c.parameter).copied().unwrap_or(false);
            if run(s, "parameters.change", json!({"name": c.parameter, "expression": expression(c.from, angle)})).is_err() {
                continue;
            }
            if self.changed.is_empty() {
                return None;
            }
            if failing(s) <= self.failing
                && let Some(after) = shares(s, self.scan, self.body).filter(|after| better(*after, before))
            {
                return Some(after);
            }
        }
        None
    }

    /// Every value changed put back as it was, in one change, and forgotten.
    fn put_back(&mut self, s: &mut Session) -> Result<()> {
        if self.changed.is_empty() {
            return Ok(());
        }
        let changes: serde_json::Map<String, Value> = self
            .changed
            .iter()
            .map(|c| (c.parameter.clone(), Value::String(expression(c.from, self.angles.get(&c.parameter).copied().unwrap_or(false)))))
            .collect();
        self.changed.clear();
        run(s, "parameters.change", json!({"changes": changes})).map(|_| ())
    }
}

fn fit_features(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.fit_features";
    let started = std::time::Instant::now();
    let seconds = num(p, "seconds").filter(|v| v.is_finite() && *v > 0.0).unwrap_or(SECONDS);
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
    let original = s.doc.clone();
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
                && loop_number.as_ref().is_some_and(|k| f.name.rfind(k.as_str()).is_some_and(|at| f.name.get(at + k.len()..).is_some_and(|n| n.parse::<u32>().is_ok())))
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
    let mut search = Search { scan: &scan, body: &body, tolerance, started, seconds, tried: 0, longest: 0.0, failing: failing(s), changed: Vec::new(), angles: BTreeMap::new() };
    // The values before the rounds first, with the timeline rolled back to just before the first
    // round after them: a value there rebuilt the bracket's 35 rounds on every try (9 s of 11).
    // Then all of it built again and judged as a whole: kept only where both sides agree better
    // than before, with the rounds, else every value put back.
    let (shapes, blends): (Vec<&Trial>, Vec<&Trial>) = trials.iter().partition(|t| !t.blend);
    // (Those built after the rounds, a boss's ribs, wait for the pass with every feature built.)
    let first = shapes.iter().map(|t| t.at).min();
    let first_round = first.and_then(|first| {
        s.doc.features.iter().enumerate().skip(first + 1).find(|(_, f)| matches!(f.kind, FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. })).map(|(k, _)| k)
    });
    let early: Vec<&Trial> = shapes.iter().copied().filter(|t| first_round.is_none_or(|k| t.at < k)).collect();
    let mut now = before;
    let mut first_pass = String::new();
    let mut rolled_any = false;
    if !shapes.is_empty() {
        // (A marker moved by a nested command is evaluated by the next edit only: refreshed here.)
        let rolled = first_round.is_some_and(|k| run(s, "timeline.roll_to", json!({"position": k})).is_ok());
        if rolled {
            s.refresh();
            rolled_any = true;
        }
        let searched = shares(s, &scan, &body).map(|at_start| search.values(s, &early, at_start));
        if rolled {
            run(s, "timeline.roll_to", json!({}))?;
            s.refresh();
        }
        if let Some(rolled_to) = searched {
            let found = search.changed.len();
            let broke = failing(s) > search.failing;
            match shares(s, &scan, &body) {
                // Better with the rounds, but a round now fails: the values put back the last
                // first, until none does.
                Some(after) if rolled && broke && better(after, now) => match search.mend(s, now) {
                    Some(mended) => {
                        first_pass = format!("; before the rounds {found} value(s) moved, {} kept: a round the rest left failing", search.changed.len());
                        now = mended;
                    }
                    None => {
                        search.put_back(s)?;
                        first_pass = format!("; before the rounds {found} value(s) moved, put back: each left a round failing");
                    }
                },
                Some(after) if rolled && (broke || !better(after, now)) => {
                    search.put_back(s)?;
                    first_pass = format!(
                        "; before the rounds {found} value(s) moved (the scan {:.1} %, the model {:.1} % without the rounds), put back: with the rounds the scan {:.1} %, the model {:.1} %{}",
                        100.0 * rolled_to.scan,
                        100.0 * rolled_to.model,
                        100.0 * after.scan,
                        100.0 * after.model,
                        if broke { ", a round failing" } else { "" }
                    );
                }
                Some(after) => now = after,
                None => search.put_back(s)?,
            }
        }
    }
    // Then, as time allows, the same values again with every feature built: without its rounds a
    // part's edges stand sharp where the scan is round, and a value judged so stops short.
    if rolled_any {
        now = search.values(s, &shapes, now);
    }
    if !blends.is_empty() {
        now = search.values(s, &blends, now);
    }
    // Built again from the design as it came with only the values kept, in one change: putting
    // each tried value back by its number left a design that rebuilt otherwise than it had (a
    // round re-picked on a changed body failed on the next full rebuild, the bracket's Fillet
    // from Scan 14.5, 2026-12-12). Where a feature then fails, the design is left as it came.
    let mut rebuilt = String::new();
    {
        let kept: serde_json::Map<String, Value> = search
            .changed
            .iter()
            .map(|c| (c.parameter.clone(), Value::String(expression(c.to, search.angles.get(&c.parameter).copied().unwrap_or(false)))))
            .collect();
        s.doc = original.clone();
        let applied = if kept.is_empty() {
            s.refresh();
            Ok(())
        } else {
            run(s, "parameters.change", json!({"changes": kept})).map(|_| ())
        };
        if applied.is_err() || failing(s) > search.failing {
            s.doc = original.clone();
            s.refresh();
            if !search.changed.is_empty() {
                rebuilt = format!("; the {} value(s) kept put back: built again from the design as it came, a feature failed with them", search.changed.len());
            }
            search.changed.clear();
            now = before;
        } else if !kept.is_empty() {
            now = shares(s, &scan, &body).unwrap_or(now);
        }
    }
    let stalled = if search.too_slow() { format!("; stopped: a try took {:.0} s, too long to try more", search.longest) } else { String::new() };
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
        + rebuilt.as_str();
    serde_json::to_value(ScanFitFeaturesResult { scan: scan.clone(), body: body.clone(), before, after: now, changed, tried, seconds: started.elapsed().as_secs_f64(), note })
        .map_err(|e| EngineError::Other(e.to_string()))
}
