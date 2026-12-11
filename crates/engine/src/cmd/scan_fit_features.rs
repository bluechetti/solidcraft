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

fn better(after: ScanFitShares, before: ScanFitShares) -> bool {
    after.scan >= before.scan - NOISE && after.model >= before.model - NOISE && after.scan + after.model >= before.scan + before.model + 2.0 * NOISE
}

/// A feature value: its parameter, its value, and whether it is an angle (degrees) or a length.
struct Trial {
    feature: String,
    name: String,
    value: f64,
    angle: bool,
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
    for prm in listed.get("parameters").and_then(Value::as_array).into_iter().flatten() {
        let (Some(name), Some(value)) = (prm.get("name").and_then(Value::as_str), prm.get("value").and_then(Value::as_f64)) else { continue };
        if prm.get("source").and_then(Value::as_str) != Some("feature") || !value.is_finite() {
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
        // Every feature of that name (a builder's sketch is named as its feature is), and Stack
        // It's rounds of the same loop ("Stack Round 4.2" rounds an edge of "Stack Outline 4").
        let rounds = name.rsplit(' ').next().filter(|k| k.parse::<u32>().is_ok()).map(|k| format!("Stack Round {k}."));
        for f in s.doc.features.iter().filter(|f| f.name == *name || rounds.as_ref().is_some_and(|r| f.name.starts_with(r.as_str()))) {
            for param in &f.param_names {
                if let Some(&(value, angle)) = values.get(param) {
                    trials.push(Trial { feature: f.name.clone(), name: param.clone(), value, angle });
                }
            }
        }
    }
    let expression = |v: f64, angle: bool| if angle { format!("{v} deg") } else { format!("{v} mm") };
    let (mut now, mut changed, mut tried) = (before, Vec::new(), 0usize);
    'values: for t in &trials {
        let step = if t.angle { ANGLE_STEP } else { LENGTH_STEP * tolerance };
        let mut kept = t.value;
        for way in [1.0, -1.0] {
            for _ in 0..MOST_STEPS {
                if started.elapsed().as_secs_f64() > seconds {
                    break 'values;
                }
                let next = kept + way * step;
                // A length the feature holds positive (a depth, a radius) stays positive.
                if !t.angle && t.value > 0.0 && next <= 0.0 {
                    break;
                }
                tried += 1;
                let moved = run(s, "parameters.change", json!({"name": t.name, "expression": expression(next, t.angle)}));
                let measured = moved.ok().and_then(|_| shares(s, &scan, &body));
                match measured {
                    Some(after) if better(after, now) => {
                        (kept, now) = (next, after);
                        // Said as soon as it is kept: the time can run out at the next try.
                        match changed.iter_mut().find(|c: &&mut ScanFitChange| c.parameter == t.name) {
                            Some(c) => c.to = kept,
                            None => changed.push(ScanFitChange { feature: t.feature.clone(), parameter: t.name.clone(), from: t.value, to: kept }),
                        }
                    }
                    _ => {
                        run(s, "parameters.change", json!({"name": t.name, "expression": expression(kept, t.angle)}))?;
                        break;
                    }
                }
            }
            // Moved this way: the other way is not tried.
            if kept != t.value {
                break;
            }
        }
    }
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
    );
    serde_json::to_value(ScanFitFeaturesResult { scan, body, before, after: now, changed, tried, seconds: started.elapsed().as_secs_f64(), note })
        .map_err(|e| EngineError::Other(e.to_string()))
}
