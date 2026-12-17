//! Model vs Scan Check (`scan.verdict`): whether the model of the scan is done, as a card on the Scan
//! tab. The button reads the verdict (beside the window: it measures the scan and the model each
//! against the other) and the dialog shows it: done or not, the shares against the target, what is
//! open, the worst places (Show turns the view to one), and the next steps, each a button that
//! opens that tool. Scan to CAD opens it on the verdict it read last, so the automatic route ends
//! on what is done and what is not. It changes nothing; Close closes it.

use serde_json::{Value, json};

use crate::SolveApp;
use crate::dialogs::Kind;
use crate::ui_kit;

/// The dialog's values: a next step's tool asked for, a place to turn the view to, and whether
/// the verdict should be read again (the design changed since).
#[derive(Clone, Debug, Default)]
pub struct Verdict {
    /// A next step's tool and the parameters the verdict gave it.
    open: Option<(String, Value)>,
    show: Option<Value>,
    again: bool,
    target: Option<Value>,
    failure: Option<String>,
}

pub fn start(_app: &SolveApp, id: &str) -> Option<(Kind, Vec<crate::selection::SelInput>)> {
    (id == "scan.verdict").then(|| (Kind::ScanVerdict(Verdict::default()), Vec::new()))
}

fn tr(id: &'static str) -> &'static str {
    solidcraft_ui_text::tr(id)
}

/// The verdict read on the design as it is now, if one was (by this dialog, Scan to CAD or an
/// agent).
fn kept(app: &SolveApp) -> Option<Value> {
    app.session.scan_verdict.as_ref().filter(|k| k.current(&app.session)).map(|k| k.reply.clone())
}

/// Open the card on the result of a Scan command, regardless of the current selection.
pub(crate) fn open_for(app: &mut SolveApp, scan: String, mut models: Vec<String>) {
    let state = app.session.model.state();
    models.retain(|name| name != &scan && state.body(name).is_some());
    if !state.body(&scan).is_some_and(|b| b.body.is_mesh()) || models.is_empty() {
        return;
    }
    models.sort_unstable();
    models.dedup();
    let target = json!({"scan": scan, "models": models});
    let Some(mut dialog) = crate::dialogs::Dialog::for_command(app, "scan.verdict") else { return };
    let Kind::ScanVerdict(k) = &mut dialog.kind else { return };
    k.target = Some(target.clone());
    let current = kept(app).is_some_and(|reply| matches_target(&reply, &target));
    if !current {
        let status = app.status.clone();
        if let Err(error) = app.run_heavy("scan.verdict", target) {
            k.failure = Some(error);
        } else if status.is_some() {
            app.status = status;
        }
    }
    app.dialog = Some(dialog);
}

fn matches_target(reply: &Value, target: &Value) -> bool {
    let models = reply.get("models").cloned().unwrap_or_else(|| json!([reply["model"]]));
    reply["scan"] == target["scan"] && models == target["models"]
}

pub(crate) fn deferred_error(app: &mut SolveApp, id: &str, error: &str) {
    if id == "scan.verdict"
        && let Some(Kind::ScanVerdict(k)) = app.dialog.as_mut().map(|d| &mut d.kind)
    {
        k.failure = Some(crate::friendly_error(id, error));
    }
}

/// Read the verdict as the dialog opens, unless one was read on the design as it is: false (and
/// nothing opens) when it cannot be read, such as with no scan or no model of it.
pub fn read_first(app: &mut SolveApp) -> bool {
    if let Some(reply) = kept(app)
        && let Some(scan) = reply["scan"].as_str()
    {
        let chosen = solidcraft_engine::cmd::scan::plan::selected_models(&app.session, scan);
        let previous: Vec<&str> = match reply["models"].as_array() {
            Some(models) => models.iter().filter_map(Value::as_str).collect(),
            None => reply["model"].as_str().into_iter().collect(),
        };
        let same_scan = solidcraft_engine::cmd::scan::mesh_body_name(&app.session, None, "scan.verdict").ok().is_none_or(|name| name == scan);
        if same_scan && (chosen.is_empty() || chosen.iter().map(String::as_str).eq(previous)) {
            return true;
        }
    }
    read_now(app)
}

fn read_now(app: &mut SolveApp) -> bool {
    let scan = solidcraft_engine::cmd::scan::mesh_body_name(&app.session, None, "scan.verdict")
        .ok()
        .or_else(|| kept(app).and_then(|reply| reply["scan"].as_str().map(str::to_owned)));
    match app.run_heavy("scan.verdict", json!({"scan": scan})) {
        Ok(_) => true,
        Err(why) => {
            app.set_status(why, true);
            false
        }
    }
}

pub fn rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut Verdict) -> bool {
    if app.has_pending_command("scan.verdict") {
        ui_kit::text(ui, tr("ui.scan_verdict_reading"), ui_kit::Text::Note("scan_verdict_reading"));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        return false;
    }
    if k.target.is_none() {
        crate::tool_form::render(ui, [crate::tool_form::Field::hint("scan_verdict_choose_models", tr("ui.scan_verdict_choose_models"))]);
    }
    if ui_kit::row(ui, "", |ui| ui_kit::button(ui, tr("ui.scan_survey_read_again"), ui_kit::Button::Normal)).clicked() {
        k.again = true;
    }
    if let Some(error) = &k.failure {
        use crate::tool_form::{Content, Field, Report};
        crate::tool_form::render(ui, [Field::content("scan_verdict_error", Content::Report(&[Report::Error(error.clone())]))]);
        return false;
    }
    let Some(r) = kept(app).filter(|r| k.target.as_ref().is_none_or(|t| matches_target(r, t))) else {
        ui_kit::text(ui, tr("ui.scan_verdict_changed"), ui_kit::Text::Note("scan_verdict_changed"));
        return false;
    };
    if let Some(crate::scan_verdict_card::PlaceAction::Show(place)) = crate::scan_verdict_card::card(ui, "scan_verdict", &r, true, false) {
        k.show = Some(place);
    }
    ui_kit::text(ui, tr("ui.scan_survey_next"), ui_kit::Text::Heading("scan_verdict_next"));
    let steps = r["next"].as_array().cloned().unwrap_or_default();
    if steps.is_empty() {
        ui_kit::text(ui, tr("ui.scan_verdict_nothing_next"), ui_kit::Text::Note("scan_verdict_nothing_next"));
    }
    for (i, step) in steps.iter().enumerate() {
        let Some(id) = step["command"].as_str() else { continue };
        let label = solidcraft_ui_text::tr_label(crate::command_label(id));
        let button = ui_kit::row(ui, "", |ui| ui_kit::button(ui, label, ui_kit::Button::Normal));
        solidcraft_ui_registry::publish_handle(&format!("scan_verdict:next:{i}"), button.rect.center());
        if button.clicked() {
            k.open = Some((id.to_owned(), step["params"].clone()));
        }
        if let Some(why) = step["why"].as_str() {
            ui_kit::text(ui, why, ui_kit::Text::Hint("scan_verdict_why"));
        }
    }
    false
}

/// A next step of the Verdict or Scan Health: its tool opened on what the step names, as an agent
/// following the step's `params` would run it (controls audit 2026-12-10, problem 7: the buttons
/// opened the tool bare). A tool with a dialog opens with the bodies the step names (`body`,
/// `scan`, `bodies`) selected, which it takes as its picks; one without runs with the parameters.
pub(crate) fn open_step(app: &mut SolveApp, id: &str, params: &Value) {
    if !app.starts_its_own_way(id) {
        if let Err(why) = app.run(id, params.clone()) {
            app.set_status(why, true);
        }
        return;
    }
    let names: Vec<&str> = ["body", "scan"]
        .into_iter()
        .filter_map(|key| params.get(key).and_then(Value::as_str))
        .chain(params.get("bodies").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str))
        .chain(params.get("models").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str))
        .collect();
    let state = app.session.model.state();
    let items: Vec<Value> = names
        .into_iter()
        .filter(|n| state.body(n).is_some())
        .filter_map(|n| serde_json::to_value(solidcraft_engine::Sel::Body { name: n.to_owned() }).ok())
        .collect();
    drop(state);
    if !items.is_empty() {
        let _ = app.run("select.set", json!({ "items": items }));
    }
    app.start(id);
}

/// Each frame: turn the view to a place, open the tool a next step asked for (the verdict
/// closes), or read the verdict again.
pub(crate) fn tick(app: &mut SolveApp) {
    let Some(d) = app.dialog.as_mut() else { return };
    let Kind::ScanVerdict(k) = &mut d.kind else { return };
    let (open, show, again) = (k.open.take(), k.show.take(), std::mem::take(&mut k.again));
    let target = again.then(|| k.target.clone()).flatten();
    if again {
        k.failure = None;
    }
    if let Some(place) = show {
        crate::agent_chat::look_at_place(app, &place);
    }
    if let Some((id, params)) = open {
        crate::dialogs::cancel(app);
        open_step(app, &id, &params);
    } else if let Some(target) = target {
        if let Err(error) = app.run_heavy("scan.verdict", target) {
            deferred_error(app, "scan.verdict", &error);
        }
    } else if again {
        read_now(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 40 × 20 × 10 mm box from the origin inserted as a scan, each face 16 × 16 squares.
    fn scan(h: &mut crate::scenario::Harness) {
        scan_parts(h, &[(0.0, true)]);
    }

    fn scan_parts(h: &mut crate::scenario::Harness, parts: &[(f64, bool)]) {
        let (n, size) = (16u32, [40.0, 20.0, 10.0]);
        let mut stl = String::from("solid s\n");
        for &(offset, closed) in parts {
            for (axis, high) in [(0, false), (0, true), (1, false), (1, true), (2, false), (2, true)] {
                if !closed && (axis, high) != (2, true) {
                    continue;
                }
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                for j in 0..n {
                    for i in 0..n {
                        let corner = |di: u32, dj: u32| {
                            let mut p = [0.0; 3];
                            if high {
                                p[axis] += size[axis];
                            }
                            p[u] += size[u] * f64::from(i + di) / f64::from(n);
                            p[v] += size[v] * f64::from(j + dj) / f64::from(n);
                            p[0] += offset;
                            p
                        };
                        let quad = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)];
                        for tri in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                            let tri = if high { tri } else { [tri[0], tri[2], tri[1]] };
                            stl += "facet normal 0 0 0\nouter loop\n";
                            for [x, y, z] in tri {
                                stl += &format!("vertex {x} {y} {z}\n");
                            }
                            stl += "endloop\nendfacet\n";
                        }
                    }
                }
            }
        }
        let path = h.dir.join("box.stl");
        std::fs::write(&path, stl + "endsolid s\n").unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
    }

    /// The button reads the verdict on the scan and its model (a box where the scan is) and the
    /// dialog opens on it; it changes nothing in the design; a next step's button closes it and
    /// opens that tool.
    #[test]
    fn verdict_reads_and_opens_on_its_card() {
        let mut h = crate::scenario::Harness::new();
        scan(&mut h);
        h.app.run("solid.box", json!({"length": 40, "width": 20, "height": 10})).unwrap();
        let features = h.app.session.doc.features.len();
        h.app.start("scan.verdict");
        assert!(matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanVerdict(_))), "the dialog is open");
        let r = kept(&h.app).expect("read");
        assert!(r["verdict"].is_string(), "{r}");
        assert_eq!(h.app.session.doc.features.len(), features, "nothing was built");
        let next = r["next"].as_array().and_then(|n| n.first()).and_then(|s| s["command"].as_str()).map(str::to_owned).expect("a next step: no plan");
        if let Some(Kind::ScanVerdict(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
            k.open = Some((next, Value::Null));
        }
        tick(&mut h.app);
        assert!(!matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanVerdict(_))), "the verdict closed");
    }

    #[test]
    fn selecting_two_model_bodies_refreshes_the_single_body_verdict() {
        let mut h = crate::scenario::Harness::new();
        scan_parts(&mut h, &[(0.0, true), (60.0, false)]);
        let scan = h.app.session.model.state().bodies[0].name.clone();
        h.app.run("solid.box", json!({"length": 40, "width": 20, "height": 10, "body_name": "Left"})).unwrap();
        let fitted = h.app.run("scan.fit_plane", json!({"body": scan, "point": [80, 10, 10], "make": "face"})).unwrap();
        let right = fitted["face"]["surface"].as_str().expect("the fitted face");
        let one = h.app.run("scan.verdict", json!({"scan": scan, "model": "Left"})).unwrap();
        assert!((one["scan_within"].as_f64().unwrap() - 2800.0 / 3600.0).abs() < 0.01, "{one}");
        let pick = |name: &str| json!({"type": "body", "name": name});
        h.app.run("select.set", json!({"items": [pick(&scan), pick(right), pick("Left")]})).unwrap();
        h.app.start("scan.verdict");
        h.settle();
        let both = kept(&h.app).expect("the new verdict");
        let mut names = ["Left", right];
        names.sort_unstable();
        assert_eq!(both["models"], json!(names));
        assert_eq!(both["verdict"], "met", "{both}");
        assert!(both["scan_within"].as_f64().unwrap() > 0.99 && both["model_within"].as_f64().unwrap() > 0.99, "{both}");
        let explicit = h.app.run("scan.verdict", json!({"scan": scan, "models": [right, "Left", "Left"]})).unwrap();
        assert_eq!(explicit["scan_within"], both["scan_within"]);
        assert_eq!(explicit["model_within"], both["model_within"]);
        assert_eq!(h.app.session.model.state().bodies.len(), 3, "the model bodies remain separate");
    }

    #[test]
    fn reconstruct_rest_opens_the_verdict_for_its_solid_and_fitted_face() {
        let mut h = crate::scenario::Harness::new();
        scan_parts(&mut h, &[(0.0, true), (60.0, false)]);
        let scan = h.app.session.model.state().bodies[0].name.clone();
        h.app.run("solid.box", json!({"length": 40, "width": 20, "height": 10, "body_name": "Left"})).unwrap();
        let fitted = h.app.run("scan.fit_plane", json!({"body": scan, "point": [80, 10, 10], "make": "face"})).unwrap();
        let right = fitted["face"]["surface"].as_str().unwrap();
        let picked = |name: &str| json!({"type": "body", "name": name});
        h.app.run("select.set", json!({"items": [picked(&scan), picked("Left"), picked(right)]})).unwrap();
        h.app.start("scan.reconstruct_rest");
        h.frames(2);
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        let Some(Kind::ScanVerdict(k)) = h.app.dialog.as_ref().map(|d| &d.kind) else { panic!("the Verdict handoff") };
        let mut models = ["Left", right];
        models.sort_unstable();
        assert_eq!(k.target, Some(json!({"scan": scan, "models": models})));
        let verdict = kept(&h.app).unwrap();
        assert_eq!(verdict["models"], json!(models));
        assert_eq!(verdict["verdict"], "met");
    }

    /// With no scan in the design nothing opens and the status says why.
    #[test]
    fn verdict_without_a_scan_opens_nothing() {
        let mut h = crate::scenario::Harness::new();
        h.app.start("scan.verdict");
        assert!(!matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanVerdict(_))));
        assert!(h.app.status.as_ref().is_some_and(|s| s.2), "an error is shown");
    }

    /// An agent's `scan.to_cad` opens no dialog; Scan to CAD's OK in its dialog builds the model
    /// and opens Model vs Scan Check on the verdict it read.
    #[test]
    fn scan_to_cad_ends_on_the_verdict_card() {
        let mut h = crate::scenario::Harness::new();
        scan(&mut h);
        h.app.run("scan.to_cad", json!({})).unwrap();
        assert!(h.app.dialog.is_none(), "a command run opens no dialog");
        h.app.run("edit.undo", json!({})).unwrap();
        h.app.start("scan.to_cad");
        assert!(matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanRun(_))), "Scan to CAD's dialog is open");
        h.frames(2);
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanVerdict(_))), "the verdict card opened");
        assert!(kept(&h.app).is_some(), "on the verdict Scan to CAD read");
        assert!(h.app.session.model.state().bodies.iter().any(|b| b.name.ends_with("Reconstructed")), "the model was built");
    }
}
