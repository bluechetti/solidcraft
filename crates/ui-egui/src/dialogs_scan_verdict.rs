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

/// Read the verdict as the dialog opens, unless one was read on the design as it is: false (and
/// nothing opens) when it cannot be read, such as with no scan or no model of it.
pub fn read_first(app: &mut SolveApp) -> bool {
    if kept(app).is_some() {
        return true;
    }
    match app.run_heavy("scan.verdict", json!({})) {
        Ok(_) => true,
        Err(why) => {
            app.set_status(why, true);
            false
        }
    }
}

pub fn rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut Verdict) -> bool {
    if app.computing_command() == Some("scan.verdict") {
        ui_kit::text(ui, tr("ui.scan_verdict_reading"), ui_kit::Text::Note("scan_verdict_reading"));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        return false;
    }
    let Some(r) = kept(app) else {
        ui_kit::text(ui, tr("ui.scan_verdict_changed"), ui_kit::Text::Note("scan_verdict_changed"));
        if ui_kit::row(ui, "", |ui| ui_kit::button(ui, tr("ui.scan_survey_read_again"), ui_kit::Button::Normal)).clicked() {
            k.again = true;
        }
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
    if let Some(place) = show {
        crate::agent_chat::look_at_place(app, &place);
    }
    if let Some((id, params)) = open {
        crate::dialogs::cancel(app);
        open_step(app, &id, &params);
    } else if again {
        read_first(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 40 × 20 × 10 mm box from the origin inserted as a scan, each face 16 × 16 squares.
    fn scan(h: &mut crate::scenario::Harness) {
        let (n, size) = (16u32, [40.0, 20.0, 10.0]);
        let mut stl = String::from("solid s\n");
        for (axis, high) in [(0, false), (0, true), (1, false), (1, true), (2, false), (2, true)] {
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
