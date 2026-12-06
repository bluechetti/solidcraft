//! How each Reconstruct step changed the fit of the body it builds to the scan: the body is
//! measured against the scan both ways, by area, before and after the step, and the reply says
//! whether the step brought it closer. An agent (or a person reading the reply) keeps a step that
//! helps and undoes one that does not, without a deviation map or a picture.

use serde_json::Value;

use super::{mesh_name, tolerance};
use crate::params::str_;
use crate::schema::scan_reconstruct::{ScanFitSample, ScanStepFit};
use crate::{Result, Session};

/// The most places read on the scan, and on the body, for each measurement.
const SAMPLE: usize = 100_000;
/// A change in the share explained (less the change in the share added) smaller than this is no
/// change.
const EXPLAINED_STEP: f64 = 0.005;
/// A fall in the agreement at one tolerance (the scan's share within it of the body, plus the
/// body's share within it of the scan) larger than this is a loss: half a percent each way.
const AGREED_STEP: f64 = 0.01;
/// With the share explained the same, a change in rms smaller than this share is no change.
const RMS_STEP: f64 = 0.05;

/// Run `step`, a Reconstruct step building into a solid, and add `fit` to its reply: the solid
/// measured against the scan before and after. A step that fails fails as it would alone; a fit
/// that cannot be measured is left out.
pub(super) fn with_fit(s: &mut Session, p: &Value, cmd: &str, step: fn(&mut Session, &Value) -> Result<Value>) -> Result<Value> {
    let scan = mesh_name(s, p, "").ok();
    let target = scan
        .as_deref()
        .map(|scan| str_(p, "into").filter(|b| !b.trim().is_empty()).map_or_else(|| super::reconstruct::built_name(scan), str::to_owned));
    let before = match (&scan, &target) {
        (Some(scan), Some(target)) => sample(s, scan, target),
        _ => None,
    };
    let mut reply = step(s, p).map_err(|e| super::refusal::reconstruct_refusal(cmd, e))?;
    let Some(scan) = scan else { return Ok(reply) };
    let solid = reply.get("solid").and_then(Value::as_str).map(str::to_owned).or(target);
    let Some(solid) = solid else { return Ok(reply) };
    let gone = before.is_some() && s.model.state().body(&solid).is_none();
    let after = match sample(s, &scan, &solid) {
        Some(after) => after,
        // A cut that took the whole body away explains none of the scan.
        None if gone => ScanFitSample { within: 0.0, explained: 0.0, added: None, model_on: None, rms: 0.0, points: 0, volume: None, faces: None },
        None => return Ok(reply),
    };
    let verdict = if gone { "worse" } else { verdict(before.as_ref(), &after) };
    let changed = before.as_ref().and_then(|before| changed(before, &after));
    let note = if verdict == "worse" {
        Some(if gone {
            "this step took the whole body away: undo it (edit.undo)".to_owned()
        } else {
            "this step left the body farther from the scan: undo it (edit.undo) unless a later step needs it, or read the part a region at a time (scan.reconstruct_selection)"
                .to_owned()
        })
    } else {
        (verdict == "same" && changed == Some(false))
            .then(|| "this step left the body as it was (the same volume and faces): it built nothing, undo it (edit.undo)".to_owned())
    };
    let fit = ScanStepFit { solid, before, after, verdict: verdict.into(), changed, note };
    if let (Some(obj), Ok(fit)) = (reply.as_object_mut(), serde_json::to_value(fit)) {
        obj.insert("fit".into(), fit);
    }
    Ok(reply)
}

/// A change in volume smaller than this share of it is no change (a kernel rebuilding the same
/// body gives the same volume to rounding).
const VOLUME_STEP: f64 = 1e-6;

/// Whether the body is another body after the step: its faces or its volume changed. `None` when
/// neither sample could read them.
pub(super) fn changed(before: &ScanFitSample, after: &ScanFitSample) -> Option<bool> {
    let faces = before.faces.zip(after.faces).map(|(was, now)| was != now);
    let volume = match (before.volume, after.volume) {
        (Some(was), Some(now)) => Some((now - was).abs() > VOLUME_STEP * was.abs().max(now.abs()).max(1.0)),
        (None, None) => None,
        _ => Some(true),
    };
    match (faces, volume) {
        (None, None) => None,
        (f, v) => Some(f.unwrap_or(false) || v.unwrap_or(false)),
    }
}

/// Whether a step is kept, from its reply's `fit`: the one rule of every route that runs steps
/// by itself (Scan to CAD, the rest rounds, the bench). A step that made the body or brought it
/// closer is kept; one that left it farther is not. One no closer and no farther is kept only
/// where it was `planned` (a step the reading of the whole part proposed: a fillet the scan is
/// too coarse to bear out is still the part's) and it changed the body; a step that changed
/// nothing built nothing, and one tried on a guess (a rest round's) must earn its place.
pub(super) fn keeps(fit: Option<&Value>, planned: bool) -> bool {
    let Some(fit) = fit else { return planned };
    match fit.get("verdict").and_then(Value::as_str) {
        Some("first" | "better") => true,
        Some("same") => planned && fit.get("changed").and_then(Value::as_bool) != Some(false),
        Some(_) => false,
        None => planned,
    }
}

/// Whether the step brought the body closer: the share of the scan it explains, less the share of
/// its own surface the scan does not have, first; then the rms. Counted one way only, a step that
/// built a little more of the scan and much the scan does not have read as better (T-LESS 7: an
/// extrusion past the part). Before either: a step that loses agreement at the tolerance itself,
/// read both ways, is worse, whatever it explains at five tolerances (the verdict judges at one: a
/// step that moved a face 0.6 mm off at 0.2 mm explained as much as before and was kept). Only a
/// loss counts, so a step that approximates a shape, gaining a little, still passes.
pub(super) fn verdict(before: Option<&ScanFitSample>, after: &ScanFitSample) -> &'static str {
    let Some(before) = before else { return "first" };
    if let (Some(was), Some(now)) = (before.model_on, after.model_on)
        && (after.within - before.within) + (now - was) < -AGREED_STEP
    {
        return "worse";
    }
    let added = match (before.added, after.added) {
        (Some(was), Some(now)) => now - was,
        _ => 0.0,
    };
    let explained = after.explained - before.explained - added;
    if explained > EXPLAINED_STEP {
        "better"
    } else if explained < -EXPLAINED_STEP {
        "worse"
    } else if after.rms < before.rms * (1.0 - RMS_STEP) {
        "better"
    } else if after.rms > before.rms * (1.0 + RMS_STEP) {
        "worse"
    } else {
        "same"
    }
}

/// `solid` measured against `scan` both ways: at most [`SAMPLE`] places spread evenly over the
/// scan's surface, each standing for its share of the area (every k-th point instead weighed a CAD
/// mesh's long thin triangles as a tiny one's), and as many over the solid's, for the share the scan
/// does not have; `None` when either is missing, the solid is a mesh or cannot be meshed.
pub(super) fn sample(s: &Session, scan: &str, solid: &str) -> Option<ScanFitSample> {
    use solidcraft_scan::deviation;
    let budget = tolerance::budget(s, scan);
    let (tolerance, limit) = (budget.tolerance, budget.explained());
    let model = {
        let state = s.model.state();
        state.body(solid).filter(|b| !b.body.is_mesh())?.body.clone()
    };
    let scan_mesh = super::shown_mesh(s, scan)?;
    let (points, areas): (Vec<_>, Vec<f64>) = deviation::places(&scan_mesh, SAMPLE).into_iter().filter(|(p, _)| p.is_finite()).unzip();
    let total: f64 = areas.iter().sum();
    if points.is_empty() || !(total > 0.0) {
        return None;
    }
    let surface = model.mesh(&solidcraft_kernel::MeshTolerance::chord(budget.chord())).ok()?;
    let d = deviation::measure(&points, &surface, tolerance, budget.reach());
    let share =
        |most: f64| d.values.iter().zip(&areas).filter(|(v, _)| v.is_finite() && f64::from(v.abs()) <= most).map(|(_, a)| a).sum::<f64>() / total;
    let (squares, reached) = d.values.iter().zip(&areas).filter(|(v, _)| v.is_finite()).fold((0.0, 0.0), |(sq, ar), (v, a)| {
        let v = f64::from(*v);
        (sq + v * v * a, ar + a)
    });
    let rms = if reached > 0.0 { (squares / reached).sqrt() } else { 0.0 };
    // The other way: the solid's surface measured to the scan.
    let borne = {
        let places = deviation::places(&surface, SAMPLE);
        (!places.is_empty()).then(|| super::select::borne_out(&scan_mesh, &places, tolerance, limit, budget.reach()))
    };
    let (added, model_on) = (borne.as_ref().map(|b| b.beyond), borne.as_ref().map(|b| b.within));
    Some(ScanFitSample {
        within: share(tolerance),
        explained: share(limit),
        added,
        model_on,
        rms,
        points: points.len(),
        volume: model.volume_at(tolerance).filter(|v| v.is_finite()),
        faces: Some(model.face_count()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A step is another body when its faces or its volume changed, and the one keep rule: made
    /// or better is kept, worse is not, the same is kept only when planned and the body changed.
    #[test]
    fn a_step_that_changed_nothing_is_not_kept_and_a_planned_one_that_did_is() {
        let body = |volume: f64, faces: usize| ScanFitSample { volume: Some(volume), faces: Some(faces), ..at(0.9, 0.1) };
        assert_eq!(changed(&body(1000.0, 6), &body(1000.0, 6)), Some(false));
        assert_eq!(changed(&body(1000.0, 6), &body(1000.0 + 1e-5, 6)), Some(false), "rounding");
        assert_eq!(changed(&body(1000.0, 6), &body(990.0, 6)), Some(true));
        assert_eq!(changed(&body(1000.0, 6), &body(1000.0, 10)), Some(true), "a fillet of no volume to speak of");
        assert_eq!(changed(&at(0.9, 0.1), &at(0.9, 0.1)), None);
        let fit = |verdict: &str, changed: Option<bool>| serde_json::json!({"verdict": verdict, "changed": changed});
        for planned in [true, false] {
            assert!(keeps(Some(&fit("first", None)), planned) && keeps(Some(&fit("better", Some(true))), planned));
            assert!(!keeps(Some(&fit("worse", Some(true))), planned) && !keeps(Some(&fit("same", Some(false))), planned));
        }
        assert!(keeps(Some(&fit("same", Some(true))), true) && keeps(Some(&fit("same", None)), true));
        assert!(!keeps(Some(&fit("same", Some(true))), false), "a guess must bring the body closer");
        assert!(keeps(None, true) && !keeps(None, false), "a step with no fit to read builds no body");
    }

    fn at(explained: f64, rms: f64) -> ScanFitSample {
        ScanFitSample { within: 0.0, explained, added: None, model_on: None, rms, points: 10, volume: None, faces: None }
    }

    fn adding(explained: f64, added: f64) -> ScanFitSample {
        ScanFitSample { within: 0.0, explained, added: Some(added), model_on: None, rms: 0.2, points: 10, volume: None, faces: None }
    }

    /// A step that explains a little more of the scan but builds more the scan does not have is
    /// worse; one that takes away what the scan does not have, explaining as much, is better.
    #[test]
    fn a_step_that_builds_what_the_scan_does_not_have_is_worse() {
        assert_eq!(verdict(Some(&adding(0.80, 0.05)), &adding(0.81, 0.12)), "worse");
        assert_eq!(verdict(Some(&adding(0.80, 0.12)), &adding(0.80, 0.05)), "better");
        assert_eq!(verdict(Some(&adding(0.80, 0.05)), &adding(0.85, 0.05)), "better");
        assert_eq!(verdict(Some(&adding(0.80, 0.05)), &adding(0.80, 0.052)), "same");
    }

    /// A step that explains as much at five tolerances with a better rms, but leaves less of the
    /// scan and of the body within one tolerance of each other, is worse; a loss too small to
    /// read, or a sample without the body's side, is judged as before.
    #[test]
    fn a_step_that_loses_agreement_at_the_tolerance_is_worse() {
        let at = |within: f64, on: Option<f64>, rms: f64| ScanFitSample {
            within,
            explained: 0.99,
            added: Some(0.0),
            model_on: on,
            rms,
            points: 10,
            volume: None,
            faces: None,
        };
        assert_eq!(verdict(Some(&at(0.95, Some(0.95), 0.2)), &at(0.90, Some(0.93), 0.1)), "worse");
        assert_eq!(verdict(Some(&at(0.95, Some(0.95), 0.2)), &at(0.948, Some(0.948), 0.1)), "better");
        assert_eq!(verdict(Some(&at(0.95, None, 0.2)), &at(0.90, None, 0.1)), "better");
    }

    /// More of the scan explained is better whatever the rms; the same share is judged by rms.
    #[test]
    fn a_step_is_judged_by_the_share_explained_then_the_rms() {
        assert_eq!(verdict(None, &at(0.5, 1.0)), "first");
        assert_eq!(verdict(Some(&at(0.5, 0.2)), &at(0.6, 0.4)), "better");
        assert_eq!(verdict(Some(&at(0.6, 0.2)), &at(0.5, 0.1)), "worse");
        assert_eq!(verdict(Some(&at(0.6, 0.4)), &at(0.601, 0.2)), "better");
        assert_eq!(verdict(Some(&at(0.6, 0.2)), &at(0.601, 0.4)), "worse");
        assert_eq!(verdict(Some(&at(0.6, 0.2)), &at(0.601, 0.201)), "same");
    }
}
