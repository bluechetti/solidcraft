//! Radius from Scan (`scan.radius`) in the view: the button asks for taps on rounds of the scan;
//! each tap's round is labelled with its radius, whether it is an outside or an inside round and
//! the angle it turns, and when an edge of the model runs along it a confirmation offers to fillet
//! that edge at the radius. Pressing the button again ends it. With the pointer resting on the
//! scan, the round a tap there would read is labelled faintly first (scan audit X1: nothing showed
//! the tool was on, or what a tap would read).

use std::cell::RefCell;

use serde_json::json;
use solidcore_record::Vec3;

use crate::SolveApp;

/// A round a tap read.
#[derive(Clone, Debug, PartialEq)]
struct Round {
    scan: String,
    at: [f64; 3],
    radius: f64,
    convex: bool,
    swept: f64,
    middle: Vec3,
    /// The model the edge along the round is on, when one is.
    edge_on: Option<String>,
    /// Whether the fillet was offered and answered.
    answered: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum State {
    /// Waiting for a tap; the last round read, if any.
    Picking(Option<Round>),
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static HOVER: RefCell<Hover> = RefCell::new(Hover::default());
}

/// The round under the resting pointer: what a tap there would read.
#[derive(Default)]
struct Hover {
    /// Where the pointer is, and since when it has rested there.
    at: Option<(egui::Pos2, std::time::Instant)>,
    /// Where the round shown (or being read) was read.
    read_at: Option<egui::Pos2>,
    pending: Option<std::sync::Arc<crate::scan_job::Job<[u64; 2], Option<Round>>>>,
    round: Option<Round>,
}

/// How long the pointer rests before the round under it is read, and how far it may drift.
const REST: std::time::Duration = std::time::Duration::from_millis(250);
const DRIFT: f32 = 4.0;

fn state() -> Option<State> {
    STATE.with(|s| s.borrow().clone())
}

fn set(next: Option<State>) {
    STATE.with(|s| *s.borrow_mut() = next);
}

fn round() -> Option<Round> {
    match state() {
        Some(State::Picking(r)) => r,
        None => None,
    }
}

/// The button: starts asking for taps, or ends it. False: the button runs nothing more.
pub(crate) fn toggle(_app: &mut SolveApp) -> bool {
    set(if state().is_some() { None } else { Some(State::Picking(None)) });
    false
}

/// Ends asking for taps. Whether it was asking.
pub(crate) fn end(_app: &mut SolveApp) -> bool {
    let was = state().is_some();
    set(None);
    was
}

/// Whether a click on the scan reads a round now (the button shows pressed).
pub(crate) fn picking(_app: &SolveApp) -> bool {
    state().is_some()
}

/// A tap: the round under it read from the scan, changing nothing.
pub(crate) fn click(app: &mut SolveApp, proj: &crate::viewport::Proj, at: egui::Pos2) {
    // The scan itself, through the model: a model's sharp edge built over the scan covers its round.
    let Some((scan, q)) = crate::scan_snap::scan_under(app, proj, at) else { return };
    let at = [q.x, q.y, q.z];
    let Ok(reply) = app.run("scan.radius", json!({"scan": scan, "at": at})) else {
        set(Some(State::Picking(None)));
        return;
    };
    if let Some(round) = round_of(scan, at, &reply) {
        set(Some(State::Picking(Some(round))));
    }
}

/// The round `scan.radius` read at `at` on `scan`, from its reply.
fn round_of(scan: String, at: [f64; 3], reply: &serde_json::Value) -> Option<Round> {
    let middle = reply["middle"].as_array().and_then(|m| Some(Vec3::new(m.first()?.as_f64()?, m.get(1)?.as_f64()?, m.get(2)?.as_f64()?)))?;
    Some(Round {
        scan,
        at,
        radius: reply["radius"].as_f64()?,
        convex: reply["convex"].as_bool().unwrap_or(true),
        swept: reply["swept"].as_f64().unwrap_or(0.0),
        middle,
        edge_on: reply["edge"]["body"].as_str().map(str::to_owned),
        answered: false,
    })
}

/// The pointer over the view while tapping (`None` off it, or while the view moves): once it has
/// rested [`REST`] on the scan, the round under it is read (beside the window on a large scan),
/// and shown until the pointer moves on.
pub(crate) fn track(app: &SolveApp, proj: &crate::viewport::Proj, pointer: Option<egui::Pos2>) {
    if !picking(app) {
        HOVER.with(|h| *h.borrow_mut() = Hover::default());
        return;
    }
    let _ = hover_read(app, proj, pointer);
}

/// How soon the view should draw again for the hover: while the pointer rests unread or a read
/// is being worked out (a resting pointer sends no events of its own).
pub(crate) fn repaint_after() -> Option<std::time::Duration> {
    HOVER.with(|h| {
        let h = h.borrow();
        (h.pending.is_some() || (h.at.is_some() && h.read_at.is_none())).then_some(std::time::Duration::from_millis(50))
    })
}

fn hover_read(app: &SolveApp, proj: &crate::viewport::Proj, pointer: Option<egui::Pos2>) -> Option<()> {
    let now = std::time::Instant::now();
    let read = HOVER.with(|h| {
        let mut h = h.borrow_mut();
        if let Some(job) = h.pending.clone() {
            match job.poll() {
                crate::scan_job::Poll::Working => {}
                crate::scan_job::Poll::Done(round) => (h.round, h.pending) = (round, None),
                crate::scan_job::Poll::Lost => h.pending = None,
            }
        }
        let Some(p) = pointer else {
            h.at = None;
            h.round = None;
            return None;
        };
        if h.at.is_none_or(|(at, _)| solidcraft_ui_kit::pointer::moved(at, p, DRIFT)) {
            h.at = Some((p, now));
        }
        if h.read_at.is_some_and(|r| solidcraft_ui_kit::pointer::moved(r, p, DRIFT)) {
            (h.read_at, h.round) = (None, None);
        }
        let rested = h.at.is_some_and(|(_, since)| now.duration_since(since) >= REST);
        (rested && h.read_at.is_none() && h.pending.is_none()).then_some(p)
    })?;
    let (scan, q) = crate::scan_snap::scan_under(app, proj, read)?;
    let at = [q.x, q.y, q.z];
    let params = json!({"scan": scan, "at": at});
    let key = [read.x.to_bits() as u64, read.y.to_bits() as u64];
    let job = crate::scan_job::beside_window(app)
        .then(|| {
            let (scan, params) = (scan.clone(), params.clone());
            crate::scan_job::spawn(app, key, move |s| {
                let mut copy = s.scratch();
                copy.execute("scan.radius", &params).ok().and_then(|reply| round_of(scan, at, &reply))
            })
        })
        .flatten();
    HOVER.with(|h| {
        let mut h = h.borrow_mut();
        h.read_at = Some(read);
        match job {
            Some(job) => h.pending = Some(std::sync::Arc::new(job)),
            None => {
                let mut copy = app.session.scratch();
                h.round = copy.execute("scan.radius", &params).ok().and_then(|reply| round_of(scan, at, &reply));
            }
        }
    });
    Some(())
}

/// A round's tag: its radius, outside or inside, and the angle it turns.
fn label(app: &SolveApp, r: &Round) -> String {
    let kind = solidcraft_ui_text::tr(if r.convex { "ui.scan_radius_outside" } else { "ui.scan_radius_inside" });
    solidcraft_ui_text::format(
        "ui.scan_radius_tag",
        &[("radius", &crate::prefs::show_mm(app, r.radius, 1)), ("kind", kind), ("angle", &format!("{:.0}", r.swept))],
    )
}

/// The hint while waiting for a tap, and the last round's tag.
pub(crate) fn draw(app: &SolveApp, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    use egui::{Stroke, vec2};
    let Some(State::Picking(last)) = state() else { return };
    let t = solidcraft_theme::Tokens::get();
    let font = egui::FontId::proportional(t.font_small);
    let hint = painter.clip_rect().center_top() + vec2(0.0, 24.0);
    painter.text(hint, egui::Align2::CENTER_TOP, solidcraft_ui_text::tr("ui.scan_radius_pick"), font.clone(), t.text);
    let mut tags = crate::view_tags::Tags::default();
    // The round under the resting pointer, faint (a tap keeps it), unless it is the one tapped.
    let hovered = HOVER.with(|h| h.borrow().round.clone()).filter(|h| last.as_ref().is_none_or(|l| l.at != h.at));
    let rounds = last.iter().map(|r| (r, t.accent, t.text)).chain(hovered.iter().map(|r| (r, t.text_dim, t.text_dim)));
    for (r, line, ink) in rounds {
        let Some(at) = proj.to_screen(r.middle) else { continue };
        let galley = painter.layout_no_wrap(label(app, r), font.clone(), ink);
        let rect = tags.place(at, galley.size() + vec2(10.0, 6.0));
        painter.line_segment([at, rect.left_bottom()], Stroke::new(1.0, line));
        painter.circle_filled(at, 3.0, line);
        painter.rect_filled(rect, 3.0, t.panel);
        painter.rect_stroke(rect, 3.0, Stroke::new(1.0, line), egui::StrokeKind::Inside);
        painter.galley(rect.min + vec2(5.0, 3.0), galley, ink);
    }
}

/// The offer once a tap's round runs along an edge of the model: OK fillets that edge.
pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(r) = round().filter(|r| !r.answered) else { return };
    let Some(body) = r.edge_on.clone() else { return };
    let title = solidcraft_ui_text::tr("cmd.scan_radius");
    let message = solidcraft_ui_text::format("ui.scan_radius_edge", &[("radius", &crate::prefs::show_mm(app, r.radius, 1)), ("body", &body)]);
    let (closed, action) = crate::ui_kit::Confirm::new(egui::Id::unique("sc_scan_radius"), "fillet", title).show(ctx, true, |ui| {
        crate::ui_kit::text(ui, &message, crate::ui_kit::Text::Report("radius", false));
    });
    // OK and Cancel answer it without `closed`, which is only the close button and Escape.
    if action == crate::ui_kit::Action::None && !closed {
        return;
    }
    set(Some(State::Picking(Some(Round { answered: true, ..r.clone() }))));
    if action == crate::ui_kit::Action::Ok
        && let Err(e) = app.run("scan.radius", json!({"scan": r.scan, "at": r.at, "body": body, "apply": true}))
    {
        app.set_status(e, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The button turns tapping on and off; a round read is offered for its edge once.
    #[test]
    fn the_button_taps_then_ends() {
        let mut h = crate::scenario::Harness::new();
        assert!(!picking(&h.app));
        h.app.start("scan.radius");
        assert!(picking(&h.app) && crate::toolbar::shows_pressed(&h.app, "scan.radius"));
        h.app.start("scan.radius");
        assert!(!picking(&h.app), "pressed again, it ends");
        let r =
            Round { scan: "Scan".into(), at: [0.0; 3], radius: 3.0, convex: true, swept: 90.0, middle: Vec3::ZERO, edge_on: None, answered: false };
        set(Some(State::Picking(Some(r.clone()))));
        assert!(label(&h.app, &r).contains('3'));
        assert!(!label(&h.app, &r).contains('²'), "a radius is a length: {}", label(&h.app, &r));
        set(None);
    }

    /// One click tool at a time, and nothing leaves one on unseen: Length on Scan ends Radius from
    /// Scan (one click fired both), Esc ends it, another tool ends it, and leaving the Scan
    /// workspace ends it (scan audit, rank 26).
    #[test]
    fn one_click_tool_at_a_time_and_each_way_out_ends_it() {
        let mut h = crate::scenario::Harness::new();
        crate::scan_workspace::enter(&mut h.app, true).unwrap();
        h.app.start("scan.radius");
        h.app.start("scan.measure_line");
        assert!(!picking(&h.app) && crate::scan_line::picking(&h.app), "Length on Scan ended Radius");
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        h.frame_with(vec![esc]);
        assert!(!crate::scan_line::picking(&h.app), "Esc ended it");
        h.app.start("scan.radius");
        h.app.start("inspect.check_add");
        assert!(!picking(&h.app) && crate::inspection_plan::adding(&h.app), "another tool ended it");
        h.app.start("inspect.check_add");
        h.app.start("scan.radius");
        h.frames(1);
        assert!(picking(&h.app), "still on in the Scan workspace");
        crate::scan_workspace::enter(&mut h.app, false).unwrap();
        h.frames(1);
        assert!(!picking(&h.app), "leaving the Scan workspace ended it");
    }

    /// With the pointer resting on a round of the scan, the round a tap there would read is read
    /// and shown before any tap (scan audit X1: nothing showed the tool was on, or what a tap
    /// would read); moved off the scan, it goes.
    #[test]
    fn the_round_under_the_resting_pointer_is_read_before_a_tap() {
        let mut h = crate::scenario::Harness::new();
        let dir = std::env::temp_dir().join(format!("solidcraft-scan-radius-hover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("rounded.stl");
        h.app.run("solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Rounded"})).unwrap();
        h.app.run("solid.fillet", json!({"edges": [[30, 0, 20]], "radius": 5, "body": "Rounded"})).unwrap();
        h.app.run("file.export_stl", json!({"path": stl, "bodies": ["Rounded"], "quality": "finest"})).unwrap();
        h.app.run("edit.undo", json!({})).unwrap();
        h.app.run("edit.undo", json!({})).unwrap();
        h.app.run("file.insert_mesh", json!({"path": stl})).unwrap();
        h.step(&json!({"view_anim": "iso"})).unwrap();
        h.app.start("scan.radius");
        let c = 5.0 * std::f64::consts::FRAC_PI_4.cos();
        h.step(&json!({"move": {"world": [30.0, 5.0 - c, 15.0 + c]}})).unwrap();
        let mut read = None;
        for _ in 0..200 {
            h.frames(1);
            read = HOVER.with(|v| v.borrow().round.as_ref().map(|r| r.radius));
            if read.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(read.is_some_and(|r| (r - 5.0).abs() < 0.2), "the 5 mm round read under the pointer: {read:?}");
        assert!(round().is_none(), "nothing tapped");
        h.step(&json!({"move": [5.0, 5.0]})).unwrap();
        h.frames(2);
        assert!(HOVER.with(|v| v.borrow().round.is_none()), "moved off, it goes");
        set(None);
    }

    /// OK on the offer fillets the model's edge along the round (OK answers without `closed`).
    #[test]
    fn ok_fillets_the_edge_along_the_round() {
        let mut h = crate::scenario::Harness::new();
        let dir = std::env::temp_dir().join(format!("solidcraft-scan-radius-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("rounded.stl");
        h.app.run("solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Rounded"})).unwrap();
        h.app.run("solid.fillet", json!({"edges": [[30, 0, 20]], "radius": 5, "body": "Rounded"})).unwrap();
        h.app.run("file.export_stl", json!({"path": stl, "bodies": ["Rounded"], "quality": "finest"})).unwrap();
        h.app.run("edit.undo", json!({})).unwrap();
        h.app.run("edit.undo", json!({})).unwrap();
        h.app.run("solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"})).unwrap();
        let scan = h.app.run("file.insert_mesh", json!({"path": stl})).unwrap()["bodies"][0].as_str().unwrap().to_owned();
        let c = 5.0 * std::f64::consts::FRAC_PI_4.cos();
        let at = [30.0, 5.0 - c, 15.0 + c];
        let middle = Vec3::new(at[0], at[1], at[2]);
        let r = Round { scan, at, radius: 5.0, convex: true, swept: 90.0, middle, edge_on: Some("Part".into()), answered: false };
        set(Some(State::Picking(Some(r))));
        h.frames(3);
        let ok = crate::scenario::handle_at("dialog:ok").expect("the fillet is offered");
        h.call("ui.click", json!({"x": ok.x, "y": ok.y}));
        h.frames(3);
        let volume = h.app.session.model.state().body("Part").and_then(|b| b.body.volume_at(0.01));
        set(None);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(volume.is_some_and(|v| v < 48_000.0 - 100.0), "Part filleted: {volume:?}");
    }
}
