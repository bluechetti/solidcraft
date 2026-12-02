//! Hole Table (`inspect.hole_table`) in the view: each hole the table read is numbered where it
//! starts, with its diameters and whether it goes through, until the design changes or the button
//! is pressed again.

use crate::SolveApp;

/// The table, if one is shown and still stands for the design.
pub(crate) fn current(app: &SolveApp) -> Option<std::sync::Arc<solidcraft_engine::cmd::hole_table::HoleTable>> {
    app.session.hole_table.clone().filter(|t| t.current(&app.session))
}

/// Whether the numbers are shown: the Hole Table button shows pressed.
pub(crate) fn shown(app: &SolveApp) -> bool {
    current(app).is_some()
}

/// A table the design has moved on from is dropped, after each command and each frame: an undo
/// back to the design it was read from must not bring its numbers back (it stands for that design
/// only until the design changes; hiding and showing change only the view and keep it).
pub(crate) fn forget_stale(app: &mut SolveApp) {
    if app.session.hole_table.as_ref().is_some_and(|t| !t.current(&app.session)) {
        app.session.hole_table = None;
    }
}

/// What the status line says after a Hole Table that numbered no hole, so the pressed button with
/// nothing drawn is not left unexplained: on a design with a scan, that a scan has no exact holes
/// to read; else that the shown solids have none. Also the bodies it was asked for but skipped.
pub(crate) fn said(app: &SolveApp, reply: &serde_json::Value) -> Option<String> {
    use solidcraft_ui_text::{format, tr};
    if reply.get("shown").and_then(serde_json::Value::as_bool) != Some(true) {
        return None;
    }
    let none = reply.get("holes").and_then(serde_json::Value::as_array).is_none_or(Vec::is_empty);
    let skipped: Vec<&str> = reply
        .get("skipped")
        .and_then(serde_json::Value::as_array)
        .map(|s| s.iter().filter_map(|b| b.get("body").and_then(serde_json::Value::as_str)).collect())
        .unwrap_or_default();
    let scans = !skipped.is_empty() || app.session.model.state().bodies.iter().any(|b| b.body.is_mesh());
    match (none, scans) {
        (true, true) => Some(tr("ui.hole_table_none_on_scan").to_owned()),
        (true, false) => Some(tr("ui.hole_table_none").to_owned()),
        (false, _) if !skipped.is_empty() => Some(format("ui.hole_table_skipped", &[("bodies", &skipped.join(", "))])),
        (false, _) => None,
    }
}

/// A hole's tag: its number, its diameters from where it starts, and through, blind or closed.
fn label(app: &SolveApp, h: &solidcraft_engine::cmd::hole_table::ShownHole) -> String {
    let sizes: Vec<String> = h.diameters.iter().map(|d| format!("Ø{}", crate::prefs::show_mm(app, *d, 1))).collect();
    let kind = match h.kind {
        "through" => "ui.hole_table_through",
        "blind" => "ui.hole_table_blind",
        _ => "ui.hole_table_closed",
    };
    solidcraft_ui_text::format(
        "ui.hole_table_tag",
        &[("number", &h.number.to_string()), ("sizes", &sizes.join(" / ")), ("kind", solidcraft_ui_text::tr(kind))],
    )
}

/// The numbers over the view while the table is shown.
pub(crate) fn draw(app: &SolveApp, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    use egui::{Stroke, vec2};
    let Some(table) = current(app) else { return };
    let t = solidcraft_theme::Tokens::get();
    let font = egui::FontId::proportional(t.font_small);
    let mut tags = crate::view_tags::Tags::default();
    for h in &table.holes {
        let Some(at) = proj.to_screen(h.at) else { continue };
        let galley = painter.layout_no_wrap(label(app, h), font.clone(), t.text);
        let rect = tags.place(at, galley.size() + vec2(10.0, 6.0));
        painter.line_segment([at, rect.left_bottom()], Stroke::new(1.0, t.accent));
        painter.circle_filled(at, 3.0, t.accent);
        painter.rect_filled(rect, 3.0, t.panel);
        painter.rect_stroke(rect, 3.0, Stroke::new(1.0, t.accent), egui::StrokeKind::Inside);
        painter.galley(rect.min + vec2(5.0, 3.0), galley, t.text);
        // Where each hole's tag points, for the tests and the scan audit's tours.
        crate::scenario::publish_handle(&format!("hole_table:{}", h.number), at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A plate with a hole: the button numbers it, an edit takes the numbers away, and pressed
    /// while shown the button takes them away.
    #[test]
    fn the_button_numbers_the_holes_and_takes_them_away() {
        let mut h = crate::scenario::Harness::new();
        h.app.run("solid.box", json!({"body_name": "Plate", "operation": "new", "length": 40, "width": 20, "height": 5})).unwrap();
        h.app.run("solid.hole", json!({"position": [10, 10, 5], "diameter": 6})).unwrap();
        h.app.start("inspect.hole_table");
        let table = current(&h.app).expect("shown");
        assert_eq!(table.holes.len(), 1);
        let tag = label(&h.app, &table.holes[0]);
        assert!(tag.starts_with('1') && tag.contains("Ø6") && tag.contains("through"), "{tag}");
        assert!(crate::toolbar::shows_pressed(&h.app, "inspect.hole_table"));
        // Drawn in the view at the hole, not in a list aside (scan audit: label each hole in the
        // view, at the hole).
        h.frames(2);
        let tag = crate::scenario::handle_at("hole_table:1").expect("the hole's tag is drawn");
        let at = table.holes[0].at;
        let hole = h.at(&json!({"world": [at.x, at.y, at.z]})).unwrap();
        assert!((f64::from(tag.x) - hole[0]).abs() < 1.0 && (f64::from(tag.y) - hole[1]).abs() < 1.0, "{tag:?} against {hole:?}");
        // Hiding a body and showing it again change only the view: the numbers stay (a scan
        // hidden to see the part took them away).
        h.app.run("browser.visibility", json!({"items": ["Plate"], "visible": false})).unwrap();
        h.app.run("browser.visibility", json!({"items": ["Plate"], "visible": true})).unwrap();
        assert!(shown(&h.app), "the numbers stay through hiding and showing");
        h.app.start("inspect.hole_table");
        assert!(!shown(&h.app), "pressed again, the numbers go");
        h.app.start("inspect.hole_table");
        h.app.run("solid.box", json!({"body_name": "Other", "operation": "new", "length": 3, "width": 3, "height": 3, "x": 80})).unwrap();
        assert!(!shown(&h.app), "an edit makes the numbers stale");
        // Undone back to the design the numbers were read from, they do not come back.
        h.frames(1);
        h.app.run("edit.undo", json!({})).unwrap();
        h.frames(1);
        assert!(h.app.session.model.state().body("Other").is_none(), "the edit is undone");
        assert!(!shown(&h.app), "undo does not bring stale numbers back");
        assert!(!crate::toolbar::shows_pressed(&h.app, "inspect.hole_table"));
    }

    /// On a design with only a scan the button numbers nothing, and says why on the status line
    /// instead of showing pressed over an empty view (scan audit #7).
    #[test]
    fn on_a_scan_the_button_says_why_nothing_is_numbered() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("tetra.obj");
        std::fs::write(&path, "v 0 0 0\nv 10 0 0\nv 0 10 0\nv 0 0 10\nf 1 3 2\nf 1 2 4\nf 2 3 4\nf 1 4 3\n").unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.status = None;
        h.app.start("inspect.hole_table");
        let said = h.app.status.as_ref().map(|(text, _, _)| text.clone()).unwrap_or_default();
        assert!(said.contains("no exact holes") && said.contains("Bolt Pattern"), "{said:?}");
        assert!(current(&h.app).is_some_and(|t| t.holes.is_empty()), "nothing numbered");
        // A scan named outright is skipped, and named.
        let scan = h.app.session.model.state().bodies.iter().find(|b| b.body.is_mesh()).map(|b| b.name.clone()).unwrap();
        h.app.run("solid.box", json!({"body_name": "Plate", "operation": "new", "length": 40, "width": 20, "height": 5})).unwrap();
        h.app.run("solid.hole", json!({"position": [30, 10, 5], "diameter": 6})).unwrap();
        h.app.status = None;
        h.app.run("inspect.hole_table", json!({"bodies": ["Plate", scan]})).unwrap();
        let said = h.app.status.as_ref().map(|(text, _, _)| text.clone()).unwrap_or_default();
        assert!(said.contains(&scan) && current(&h.app).is_some_and(|t| t.holes.len() == 1), "{said:?}");
    }
}
