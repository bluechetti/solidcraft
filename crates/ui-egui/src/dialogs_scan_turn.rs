//! Turn Scan (`scan.turn`, rank 38): a scan laid the wrong way round turned by quarter turns about
//! X, Y or Z, each button one exact turn kept as a Move, the scan set back on the grid. Close only.
//! It is a tool in the Scan tab's ALIGN group, and it opens by itself after Align to Own Axes and
//! Stand on Base when a person started them here (the ribbon, Align's chooser, the dialog's OK), so
//! a scan laid upside down is one click from right. Quick Align stays one click; the same commands
//! run by a script or the agent open nothing.

use std::cell::{Cell, RefCell};

use serde_json::{Value, json};

use crate::SolveApp;
use crate::dialogs::Kind;
use crate::selection::SelInput;
use crate::ui_kit;

/// The Turn Scan panel's values.
#[derive(Clone, Debug, Default)]
pub struct TurnScan {
    /// The scan it turns: the one just placed, else the one selected or the largest.
    pub(crate) body: Option<String>,
    /// The turn a button asked for (the axis, quarters), run on the next frame.
    pub(crate) pending: Option<(&'static str, i32)>,
}

/// The commands after which the panel opens, started from the window.
const PLACING: [&str; 2] = ["scan.quick_align", "scan.stand_on_base"];

thread_local! {
    /// Align to Own Axes started from the window and not finished yet: its result opens the panel.
    static ARMED: Cell<bool> = const { Cell::new(false) };
    /// The scan a placing command last moved.
    static PLACED: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The panel to open once nothing else is open, on this scan (or the chosen one).
    static OPEN: RefCell<Option<Option<String>>> = const { RefCell::new(None) };
}

pub fn start(app: &SolveApp, id: &str) -> Option<(Kind, Vec<SelInput>)> {
    (id == "scan.turn").then(|| {
        let body = PLACED
            .with(|p| p.borrow().clone())
            .filter(|b| app.session.model.state().body(b).is_some())
            .or_else(|| crate::dialogs_scan::chosen_scan(app));
        (Kind::ScanTurn(TurnScan { body, pending: None }), Vec::new())
    })
}

/// Align to Own Axes is being started from the window: its result opens the panel.
pub(crate) fn arm() {
    ARMED.with(|a| a.set(true));
}

/// A command finished: a placing one remembers its scan, and the one armed opens the panel.
pub(crate) fn completed(id: &str, reply: &Result<Value, String>) {
    if !PLACING.contains(&id) {
        return;
    }
    let body = reply.as_ref().ok().and_then(|v| v["body"].as_str()).map(str::to_owned);
    if body.is_some() {
        PLACED.with(|p| *p.borrow_mut() = body.clone());
    }
    if id == "scan.quick_align" && ARMED.with(|a| a.replace(false)) && reply.is_ok() {
        OPEN.with(|o| *o.borrow_mut() = Some(body));
    }
}

/// Stand on Base's OK has stood the scan: the panel opens once its dialog has closed.
pub(crate) fn after_stand() {
    let body = PLACED.with(|p| p.borrow().clone());
    OPEN.with(|o| *o.borrow_mut() = Some(body));
}

/// Each button's quarters and its text (numbers and a degree sign: the same in every language).
const TURNS: [(i32, &str); 3] = [(-1, "−90°"), (1, "+90°"), (2, "180°")];

/// The panel's rows: the scan, then for each axis a button per turn.
pub fn rows(_app: &SolveApp, ui: &mut egui::Ui, k: &mut TurnScan) -> bool {
    match &k.body {
        Some(body) => {
            ui_kit::value_row(ui, &tr!("ui.scan_turn_scan").to_string(), &crate::i18n::tr_name(body));
        }
        None => {
            ui_kit::text(ui, &tr!("ui.scan_turn_no_scan").to_string(), ui_kit::Text::Report("scan_turn_no_scan", true));
            return false;
        }
    }
    for (axis, name) in [("x", "X"), ("y", "Y"), ("z", "Z")] {
        let label = tr!("ui.scan_turn_about", axis = name).to_string();
        let clicked = ui_kit::row(ui, &label, |ui| {
            let mut chosen = None;
            for (q, text) in TURNS {
                if ui_kit::button(ui, text, ui_kit::Button::Small).clicked() {
                    chosen = Some(q);
                }
            }
            chosen
        });
        if let Some(q) = clicked {
            k.pending = Some((axis, q));
        }
    }
    ui_kit::text(ui, &tr!("ui.scan_turn_hint").to_string(), ui_kit::Text::Hint("scan_turn_hint"));
    false
}

/// Each frame: forget an Align to Own Axes that ended without a result, open the panel when one is
/// due and nothing else is open, and run the turn a button asked for.
pub(crate) fn tick(app: &mut SolveApp) {
    if ARMED.with(Cell::get)
        && app.computing_command() != Some("scan.quick_align")
        && !app.deferred_queue.iter().any(|(id, _, _)| id == "scan.quick_align")
    {
        ARMED.with(|a| a.set(false));
    }
    if app.dialog.is_none() && app.tool.is_none() && app.deferred.is_none() {
        let due = OPEN.with(|o| o.borrow_mut().take());
        if let Some(body) = due {
            app.start("scan.turn");
            if let (Some(body), Some(Kind::ScanTurn(k))) = (body, app.dialog.as_mut().map(|d| &mut d.kind)) {
                k.body = Some(body);
            }
        }
    }
    let Some(Kind::ScanTurn(k)) = app.dialog.as_mut().map(|d| &mut d.kind) else { return };
    let Some((about, quarters)) = k.pending.take() else { return };
    let Some(body) = k.body.clone() else { return };
    if let Err(why) = app.run_heavy("scan.turn", json!({"body": body, "about": about, "quarters": quarters})) {
        app.set_status(why, true);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::dialogs::Kind;

    /// A slab 80 × 50 × 10 lying flat, off the origin.
    fn slab(h: &mut crate::scenario::Harness) -> String {
        let p = |i: u32| [if i & 1 == 0 { 10.0 } else { 90.0 }, if i & 2 == 0 { 5.0 } else { 55.0 }, if i & 4 == 0 { 3.0 } else { 13.0 }];
        let tris =
            [[0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]];
        let mut out = String::from("solid b\n");
        for t in tris {
            out.push_str("facet normal 0 0 0\nouter loop\n");
            for i in t {
                let [x, y, z] = p(i);
                out.push_str(&format!("vertex {x} {y} {z}\n"));
            }
            out.push_str("endloop\nendfacet\n");
        }
        out.push_str("endsolid b\n");
        let path = h.dir.join("slab.stl");
        std::fs::write(&path, out).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.session.model.state().bodies.first().map(|b| b.name.clone()).unwrap()
    }

    fn turn_open(h: &crate::scenario::Harness) -> bool {
        matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanTurn(_)))
    }

    /// The scan's lowest point and its height.
    fn height(h: &crate::scenario::Harness, body: &str) -> (f64, f64) {
        let state = h.app.session.model.state();
        let (p, _) = state.body(body).and_then(|b| b.body.triangle_mesh()).unwrap();
        let (lo, hi) = p.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| (lo.min(q.z), hi.max(q.z)));
        (lo, hi - lo)
    }

    /// Align to Own Axes run as a command opens nothing; started from the window it opens Turn
    /// Scan on the scan it laid, and a button there turns it a quarter, set back on the grid.
    #[test]
    fn turn_scan_opens_after_quick_align_from_the_window_only() {
        let mut h = crate::scenario::Harness::new();
        let body = slab(&mut h);
        h.app.run("select.clear", json!({})).unwrap();
        h.app.run("scan.quick_align", json!({})).unwrap();
        h.settle();
        h.frames(2);
        super::tick(&mut h.app);
        assert!(!turn_open(&h), "a command opens nothing: {:?}", h.app.dialog.as_ref().map(|d| &d.kind));
        // Moved off, so Align to Own Axes has something to do again.
        h.app.run("solid.move", json!({"bodies": [body], "translate": [5, 5, 5]})).unwrap();
        h.app.start("scan.quick_align");
        h.settle();
        h.frames(2);
        super::tick(&mut h.app);
        assert!(turn_open(&h), "Turn Scan opens: {:?} {:?}", h.app.dialog.as_ref().map(|d| &d.kind), h.app.status);
        assert!((height(&h, &body).1 - 10.0).abs() < 1e-4, "laid flat");
        let Some(Kind::ScanTurn(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) else { unreachable!() };
        assert_eq!(k.body.as_deref(), Some(body.as_str()));
        k.pending = Some(("x", 1));
        super::tick(&mut h.app);
        h.settle();
        h.frames(2);
        let (lo, high) = height(&h, &body);
        assert!((high - 50.0).abs() < 1e-4 && lo.abs() < 1e-9, "on its long edge, on the grid: {lo} {high} {:?}", h.app.status);
        assert!(turn_open(&h), "the panel stays for the next turn");
    }

    /// Stand on Base's OK opens Turn Scan once its dialog has closed; the tool is also in ALIGN.
    #[test]
    fn turn_scan_opens_after_stand_on_base_and_is_an_align_tool() {
        let mut h = crate::scenario::Harness::new();
        slab(&mut h);
        h.app.run("select.clear", json!({})).unwrap();
        h.app.start("scan.stand_on_base");
        h.frames(3);
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        h.frames(2);
        super::tick(&mut h.app);
        assert!(turn_open(&h), "Turn Scan opens: {:?} {:?}", h.app.dialog.as_ref().map(|d| &d.kind), h.app.status);
        let specs = solidcraft_engine::command_specs();
        let listed = crate::workspace::layout("SCAN", "ALIGN", &specs).map(|(c, _)| c.iter().map(|c| c.id).collect::<Vec<_>>());
        assert!(listed.unwrap_or_default().contains(&"scan.turn"));
    }
}
