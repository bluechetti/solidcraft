//! Fillet from Scan (`scan.fillet`): pick a model's edges; the round the scan shows along them is
//! measured as the edges, the search width and the rounding change (the radius, how well a round
//! fits against the sharp edge, and how it varies along the edges), and OK fillets the edges at
//! the radius measured.

use serde_json::{Value, json};
use solidcraft_engine::Sel;
use solidcraft_engine::cmd::scan::fillet::{self as measuring, REACH, STEP};

use crate::SolveApp;
use crate::dialogs::{Kind, form_row};
use crate::selection::{EDGES, SelInput, items};
use crate::ui_kit::{self, choice_row};

/// The rounding steps offered: exact, then to 0.1, 0.5 and 1 mm.
const STEPS: [f64; 4] = [0.0, 0.1, 0.5, 1.0];

/// The Fillet from Scan dialog's values (the edges are its selection input).
#[derive(Clone, Debug)]
pub struct FilletScan {
    pub reach: f64,
    /// Index into [`STEPS`].
    pub step: usize,
    shown: Option<Box<Shown>>,
    /// The round being measured beside the window (a large scan), the last one staying shown
    /// meanwhile.
    pending: Option<std::sync::Arc<crate::scan_job::Job<String, Result<Value, String>>>>,
}

impl Default for FilletScan {
    fn default() -> Self {
        FilletScan { reach: REACH, step: STEPS.iter().position(|s| *s == STEP).unwrap_or(2), shown: None, pending: None }
    }
}

#[derive(Clone, Debug)]
struct Shown {
    key: String,
    result: Result<Value, String>,
}

pub fn start(_app: &SolveApp, id: &str) -> Option<(Kind, Vec<SelInput>)> {
    (id == "scan.fillet").then(|| (Kind::ScanFillet(FilletScan::default()), vec![SelInput::new("Edges", EDGES, true)]))
}

fn tr(id: &'static str) -> &'static str {
    solidcraft_ui_text::tr(id)
}

/// What `scan.fillet` is sent, from the edges picked and the values.
fn params(k: &FilletScan, inputs: &[SelInput]) -> Option<Value> {
    let mut body = None;
    let mut edges = Vec::new();
    for x in items(inputs, 0) {
        if let Sel::Edge { body: b, point, .. } = x {
            body.get_or_insert_with(|| b.clone());
            edges.push(json!([point.x, point.y, point.z]));
        }
    }
    (!edges.is_empty()).then(|| json!({"edges": edges, "body": body, "reach": k.reach, "step": STEPS[k.step.min(STEPS.len() - 1)]}))
}

/// The round the scan shows along the edges `p` names, measured on `s`.
fn measure(s: &solidcraft_engine::Session, p: &Value) -> Result<Value, String> {
    measuring::measured(s, p, "scan.fillet").map_err(|e| e.to_string()).map(|(_, _, _, m)| {
        json!({"radius": m.radius, "fitted": m.fitted, "rms": m.rms, "sharp": m.sharp_rms, "low": m.station_low, "high": m.station_high, "on": m.on_round, "points": m.points})
    })
}

/// Measure again when the edges, the values or the design have changed: beside the window on a
/// large scan, the last measure staying shown until the new one is there.
fn look(app: &SolveApp, k: &mut FilletScan, inputs: &[SelInput]) {
    let Some(p) = params(k, inputs) else {
        k.shown = None;
        k.pending = None;
        return;
    };
    let key = format!("{p}|{}", app.session.revision);
    if k.shown.as_ref().is_some_and(|s| s.key == key) {
        k.pending = None;
        return;
    }
    let Some(result) = crate::scan_job::fetch(app, &mut k.pending, &key, move |s| measure(s, &p)) else { return };
    k.shown = Some(Box::new(Shown { key, result }));
}

/// The dialog's rows (after the edges).
/// The dialog's rows; `preview` is the dialog's own Preview switch (the rounded edges drawn on the
/// model while it is open, as OK makes them).
pub fn rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut FilletScan, inputs: &[SelInput], preview: &mut bool) -> bool {
    let (units, decimals) = (app.session.doc.units.clone(), app.preferences.length_decimals);
    form_row(ui, tr("ui.scan_fillet_reach"), |ui| ui_kit::length_field(ui, &mut k.reach, &units, decimals));
    k.reach = k.reach.max(0.1);
    let steps = [tr("ui.scan_fillet_exact"), "0.1", "0.5", "1"];
    choice_row(ui, tr("ui.scan_fillet_step"), "scan_fillet_step", &mut k.step, &steps);
    look(app, k, inputs);
    match k.shown.as_ref().map(|s| &s.result) {
        Some(Ok(m)) => {
            let n = |key: &str| m.get(key).and_then(Value::as_f64).unwrap_or(0.0);
            let line = solidcraft_ui_text::format(
                "ui.scan_fillet_found",
                &[
                    ("radius", &format!("{:.3}", n("radius"))),
                    ("fitted", &format!("{:.3}", n("fitted"))),
                    ("low", &format!("{:.3}", n("low"))),
                    ("high", &format!("{:.3}", n("high"))),
                    ("rms", &format!("{:.3}", n("rms"))),
                    ("sharp", &format!("{:.3}", n("sharp"))),
                    ("on", &format!("{}", n("on") as usize)),
                    ("points", &format!("{}", n("points") as usize)),
                ],
            );
            ui_kit::text(ui, &line, ui_kit::Text::Note("scan_fillet_found"));
        }
        Some(Err(why)) => {
            ui_kit::text(ui, &crate::dialogs::shown_error(why), ui_kit::Text::Report("scan_fillet_error", true));
        }
        None => {
            ui_kit::text(ui, tr("ui.scan_fillet_hint"), ui_kit::Text::Hint("scan_fillet_hint"));
        }
    }
    if k.pending.is_some() {
        crate::scan_job::refining_note(ui, "scan_fillet_refining");
    }
    let switch = ui_kit::preview_row(ui, solidcraft_ui_text::tr_label("Preview"), preview, None);
    crate::scenario::publish_handle("dialog:preview", switch.rect.center());
    false
}

/// What OK runs: the edges filleted at the radius measured.
pub fn commands(k: &FilletScan, inputs: &[SelInput]) -> Result<Vec<(String, Value)>, String> {
    let p = params(k, inputs).ok_or_else(|| tr("ui.scan_fillet_hint").to_owned())?;
    // The round shown is for edges or values since changed: OK waits for the one being measured.
    if k.pending.is_some() {
        return Err(tr("ui.scan_refining").into());
    }
    k.shown.as_ref().ok_or("still measuring")?.result.as_ref().map_err(Clone::clone)?;
    Ok(vec![("scan.fillet".into(), p)])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A block whose top front edge is rounded at 3 mm, meshed finely and written as an STL.
    fn rounded_stl(h: &mut crate::scenario::Harness) -> std::path::PathBuf {
        h.app.run("solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Rounded"})).unwrap();
        h.app.run("solid.fillet", json!({"edges": [[30, 0, 20]], "radius": 3, "body": "Rounded"})).unwrap();
        let mesh = {
            let state = h.app.session.model.state();
            let body = state.body("Rounded").unwrap();
            body.body.mesh(&solidcraft_engine::kernel::MeshTolerance { chord: 0.002, angle: Some(2f64.to_radians()) }).unwrap()
        };
        let mut out = String::from("solid r\n");
        for t in &mesh.triangles {
            out.push_str("facet normal 0 0 0\nouter loop\n");
            for &i in t {
                let p = mesh.positions[i as usize];
                out.push_str(&format!("vertex {} {} {}\n", p.x, p.y, p.z));
            }
            out.push_str("endloop\nendfacet\n");
        }
        out.push_str("endsolid r\n");
        h.app.run("edit.undo", json!({})).unwrap();
        h.app.run("edit.undo", json!({})).unwrap();
        let path = h.dir.join("rounded.stl");
        std::fs::write(&path, out).unwrap();
        path
    }

    /// Fillet itself measures the radius off the scan: with a scan in the design and the sharp
    /// model's edge picked, Measure Radius puts the 3 mm round the scan shows in Radius (RE-UX
    /// research 2026-12-10: a fillet's radius estimated from the mesh inside the fillet).
    #[test]
    fn fillet_measures_its_radius_off_the_scan() {
        let mut h = crate::scenario::Harness::new();
        let path = rounded_stl(&mut h);
        h.app.run("solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"})).unwrap();
        // A second scan elsewhere: the one round the edge picked is measured, not refused as one of two.
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        let other = h.app.session.model.state().bodies.iter().filter(|b| b.body.is_mesh()).map(|b| b.name.clone()).next_back().unwrap();
        h.app.run("solid.move", json!({"bodies": [other], "translate": [200, 0, 0]})).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
        h.app.start("solid.fillet");
        if let Some(d) = h.app.dialog.as_mut() {
            d.inputs[0].items.push(Sel::Edge { body: "Part".into(), index: 0, point: cad_values::Vec3::new(30.0, 0.0, 20.0) });
        }
        h.frames(2);
        h.step(&json!({"click": {"handle": "dialog:fillet_from_scan"}})).unwrap();
        h.frames(2);
        let radius = match h.app.dialog.as_ref().map(|d| &d.kind) {
            Some(Kind::Fillet { radius, .. }) => radius.clone(),
            other => panic!("the Fillet dialog: {other:?}"),
        };
        assert_eq!(radius, "3 mm");
    }

    /// The edge picked is measured at its 3 mm round before anything changes; OK fillets it.
    #[test]
    fn the_edge_picked_is_measured_and_ok_fillets_it() {
        let mut h = crate::scenario::Harness::new();
        let path = rounded_stl(&mut h);
        h.app.run("solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"})).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        let faces = h.app.session.model.state().body("Part").map(|b| b.body.face_count());
        h.app.run("select.clear", json!({})).unwrap();
        h.app.start("scan.fillet");
        if let Some(d) = h.app.dialog.as_mut() {
            d.inputs[0].items.push(Sel::Edge { body: "Part".into(), index: 0, point: cad_values::Vec3::new(30.0, 0.0, 20.0) });
        }
        h.frames(3);
        let Some(Kind::ScanFillet(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the Fillet from Scan dialog") };
        let measured = k.shown.as_ref().map(|s| s.result.clone()).expect("measured");
        let radius = measured.as_ref().ok().and_then(|m| m.get("radius")).and_then(Value::as_f64);
        assert_eq!(radius, Some(3.0), "{measured:?}");
        // While the dialog is open the round shows on the model, as OK makes it; the Preview
        // switch takes it away and brings it back (scan audit X1: nothing said the tool was on).
        let settle = |h: &mut crate::scenario::Harness| {
            for _ in 0..400 {
                h.frames(1);
                if !h.app.preview.busy {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        settle(&mut h);
        assert!(h.app.preview.active && h.app.preview.error.is_none(), "the round previewed: {:?}", h.app.preview.error);
        h.step(&json!({"click": {"handle": "dialog:preview"}})).unwrap();
        settle(&mut h);
        assert!(!h.app.dialog.as_ref().is_some_and(|d| d.preview_enabled) && !h.app.preview.active, "Preview off draws nothing");
        h.step(&json!({"click": {"handle": "dialog:preview"}})).unwrap();
        settle(&mut h);
        assert!(h.app.preview.active, "and on again");
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().map(|d| d.error.clone()));
        assert_eq!(h.app.session.model.state().body("Part").map(|b| b.body.face_count()), faces.map(|f| f + 1), "the round face");
    }

    /// On a large scan the round is measured beside the window: the frame after the search width
    /// changes still shows the last measure and says it is working, the model untouched; once the
    /// worker hands back, the measure is the one worked out here.
    #[test]
    fn on_a_large_scan_the_round_is_measured_beside_the_window() {
        let mut h = crate::scenario::Harness::new();
        let path = rounded_stl(&mut h);
        h.app.run("solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"})).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
        h.app.start("scan.fillet");
        if let Some(d) = h.app.dialog.as_mut() {
            d.inputs[0].items.push(Sel::Edge { body: "Part".into(), index: 0, point: cad_values::Vec3::new(30.0, 0.0, 20.0) });
        }
        h.frames(3);
        let shown = |h: &crate::scenario::Harness| match h.app.dialog.as_ref().map(|d| &d.kind) {
            Some(Kind::ScanFillet(k)) => (k.shown.as_ref().map(|s| (s.key.clone(), s.result.clone())), k.pending.is_some()),
            _ => panic!("the Fillet from Scan dialog"),
        };
        let (first, _) = shown(&h);
        let first = first.expect("measured");
        let (features, faces) = (h.app.session.doc.features.len(), h.app.session.model.state().body("Part").map(|b| b.body.face_count()));
        crate::scan_job::force(true);
        let gate = crate::scan_job::hold();
        if let Some(Kind::ScanFillet(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
            k.reach *= 1.5;
        }
        h.frames(2);
        let (now, working) = shown(&h);
        assert!(working, "measured beside the window");
        assert_eq!(now.map(|(key, _)| key), Some(first.0.clone()), "the last measure stays shown meanwhile");
        let inputs = h.app.dialog.as_ref().map(|d| d.inputs.clone()).unwrap();
        let Some(Kind::ScanFillet(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the dialog") };
        assert!(commands(k, &inputs).is_err(), "OK waits for the round being measured");
        assert_eq!(h.app.session.doc.features.len(), features, "nothing in the design changed");
        assert_eq!(h.app.session.model.state().body("Part").map(|b| b.body.face_count()), faces);
        gate.open();
        for _ in 0..1000 {
            h.frames(1);
            if !shown(&h).1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        crate::scan_job::force(false);
        let (now, working) = shown(&h);
        assert!(!working, "measured");
        let (key, result) = now.expect("a measure");
        assert_ne!(key, first.0, "for the new search width");
        let Some(Kind::ScanFillet(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the dialog") };
        let here = measure(&h.app.session, &params(k, &inputs).unwrap());
        assert_eq!(result, here, "as measured on the window thread");
        assert!(result.is_ok(), "{result:?}");
    }
}
