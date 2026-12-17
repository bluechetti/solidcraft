//! Radius from Scan (`scan.radius`) in the view: the button asks for taps on rounds of the scan.
//! The round read is drawn on the scan as the arc that was fitted, and its radius, side, angle and
//! fit are read out in Quick Measure's corner, as any measurement is (a click there copies them).
//! With the pointer resting on the scan, the round a tap there would read is drawn faintly and read
//! out first, or "No round here" (scan audit X1 and #16: nothing showed what a tap would read, and
//! a floating tag in jargon vanished as the pointer moved). When an edge of the model runs along a
//! tapped round, a confirmation offers to fillet that edge at the radius. Pressing the button
//! again ends it.

// Some of the calls are in its tests alone.
#[cfg_attr(not(test), allow(unused_imports))]
use cad_geom::det::DetMath as _;
use std::cell::RefCell;

use cad_values::Vec3;
use serde_json::json;

use crate::SolveApp;

/// A round a tap read.
#[derive(Clone, Debug, PartialEq)]
struct Round {
    scan: String,
    at: [f64; 3],
    radius: f64,
    convex: bool,
    swept: f64,
    /// The round's axis, the point on it level with the middle, and the middle, on the round.
    axis: Vec3,
    centre: Vec3,
    middle: Vec3,
    /// How far the scan lies off the round, root mean square.
    rms: f64,
    /// Round a circular edge (a pipe's bend): the radius of the circle the round runs round.
    along_circle: Option<f64>,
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
    let Some((scan, q)) = crate::scan_snap::scan_under_or_hint(app, proj, at) else { return };
    let at = [q.x, q.y, q.z];
    let reply = match app.run("scan.radius", json!({"scan": scan, "at": at})) {
        Ok(reply) => reply,
        Err(error) => {
            set(Some(State::Picking(None)));
            app.set_tool_hint(error);
            return;
        }
    };
    if let Some(round) = round_of(scan, at, &reply) {
        set(Some(State::Picking(Some(round))));
    }
}

/// The round `scan.radius` read at `at` on `scan`, from its reply.
fn round_of(scan: String, at: [f64; 3], reply: &serde_json::Value) -> Option<Round> {
    let point = |key: &str| reply[key].as_array().and_then(|m| Some(Vec3::new(m.first()?.as_f64()?, m.get(1)?.as_f64()?, m.get(2)?.as_f64()?)));
    let middle = point("middle")?;
    Some(Round {
        scan,
        at,
        radius: reply["radius"].as_f64()?,
        convex: reply["convex"].as_bool().unwrap_or(true),
        swept: reply["swept"].as_f64().unwrap_or(0.0),
        axis: point("axis").unwrap_or(Vec3::ZERO),
        centre: point("centre").unwrap_or(middle),
        middle,
        rms: reply["rms"].as_f64().unwrap_or(0.0),
        along_circle: reply["along_circle"].as_f64(),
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

/// The key a read beside the window is made for: the screen point the pointer rested at.
fn key_of(at: egui::Pos2) -> [u64; 2] {
    [u64::from(at.x.to_bits()), u64::from(at.y.to_bits())]
}

fn hover_read(app: &SolveApp, proj: &crate::viewport::Proj, pointer: Option<egui::Pos2>) -> Option<()> {
    let now = std::time::Instant::now();
    let read = HOVER.with(|h| {
        let mut h = h.borrow_mut();
        // Moved on from where the round was read (or off the view): what was read there, or is
        // still being read, is for a place the pointer has left.
        if h.read_at.is_some_and(|r| pointer.is_none_or(|p| solidcraft_ui_kit::pointer::moved(r, p, DRIFT))) {
            (h.read_at, h.round, h.pending) = (None, None, None);
        }
        if let Some(job) = h.pending.clone() {
            match job.poll() {
                crate::scan_job::Poll::Working => {}
                // Only the read for where the pointer rests now is shown.
                crate::scan_job::Poll::Done(round) => {
                    h.pending = None;
                    if h.read_at.map(key_of) == Some(job.key) {
                        h.round = round;
                    }
                }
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
        let rested = h.at.is_some_and(|(_, since)| now.duration_since(since) >= REST);
        (rested && h.read_at.is_none() && h.pending.is_none()).then_some(p)
    })?;
    let (scan, q) = crate::scan_snap::scan_under(app, proj, read)?;
    let at = [q.x, q.y, q.z];
    let params = json!({"scan": scan, "at": at});
    let key = key_of(read);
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

/// What the readout shows: the round under the resting pointer (or that there is none there)
/// while it rests on the scan, else the round last tapped. `None`: nothing to read out.
enum Shown {
    Round(Round),
    NoRound,
}

fn shown() -> Option<Shown> {
    let tapped = round();
    let (hovered, missed) = HOVER.with(|h| {
        let h = h.borrow();
        (h.round.clone(), h.read_at.is_some() && h.pending.is_none() && h.round.is_none())
    });
    match (hovered, tapped) {
        (Some(h), _) => Some(Shown::Round(h)),
        (None, None) if missed => Some(Shown::NoRound),
        (None, t) => t.map(Shown::Round),
    }
}

/// The rows Quick Measure's corner shows while tapping (as "label  value", the way it lays out a
/// measurement): R and Ø, which side the round is on, the angle it turns, a bend's radius, and how
/// closely the scan fits it. `None` when the tool is off.
pub(crate) fn readout(app: &SolveApp) -> Option<Vec<(String, String)>> {
    use solidcraft_ui_text::{tr, tr_label};
    state()?;
    let mm = |v: f64| crate::prefs::show_mm(app, v, 1);
    Some(match shown() {
        None => Vec::new(),
        Some(Shown::NoRound) => vec![(String::new(), tr("ui.scan_radius_none").to_owned())],
        Some(Shown::Round(r)) => {
            let mut rows = vec![
                ("R".to_owned(), mm(r.radius)),
                ("Ø".to_owned(), mm(2.0 * r.radius)),
                (tr("ui.scan_radius_side").to_owned(), tr(if r.convex { "ui.scan_radius_convex" } else { "ui.scan_radius_concave" }).to_owned()),
                (tr_label("Angle").to_owned(), format!("{:.0}°", r.swept)),
            ];
            if let Some(bend) = r.along_circle {
                rows.push((tr("ui.scan_radius_bend").to_owned(), mm(bend)));
            }
            rows.push((tr("ui.scan_radius_fit").to_owned(), format!("± {}", mm(r.rms))));
            rows
        }
    })
}

/// The arc of `r` as the view draws it (worked out by the scan crate).
fn arc(r: &Round) -> Vec<Vec3> {
    solidcraft_engine::cmd::scan::round_arc(r.axis, r.centre, r.middle, r.swept)
}

/// The hint while waiting for a tap, and the rounds read drawn on the scan: the tapped one in the
/// accent, the one under the resting pointer faintly, each as its fitted arc with its middle.
pub(crate) fn draw(_app: &SolveApp, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    use egui::{Stroke, vec2};
    let Some(State::Picking(last)) = state() else { return };
    let t = solidcraft_theme::Tokens::get();
    let font = egui::FontId::proportional(t.font_small);
    let hint = painter.clip_rect().center_top() + vec2(0.0, 24.0);
    painter.text(hint, egui::Align2::CENTER_TOP, solidcraft_ui_text::tr("ui.scan_radius_pick"), font, t.text);
    let hovered = HOVER.with(|h| h.borrow().round.clone()).filter(|h| last.as_ref().is_none_or(|l| l.at != h.at));
    for (r, ink) in last.iter().map(|r| (r, t.accent)).chain(hovered.iter().map(|r| (r, t.text_dim))) {
        let line: Vec<egui::Pos2> = arc(r).into_iter().filter_map(|p| proj.to_screen(p)).collect();
        if line.len() >= 2 {
            painter.add(egui::Shape::line(line, Stroke::new(2.0, ink)));
        }
        if let Some(at) = proj.to_screen(r.middle) {
            painter.circle_filled(at, 3.0, ink);
        }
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
    use solidcraft_engine::geom::Vec3Geom as _;

    /// An outside round of `radius` turning 90° about an axis along X, its middle at `middle`.
    fn round_at(middle: Vec3, radius: f64) -> Round {
        let c = radius * std::f64::consts::FRAC_1_SQRT_2;
        Round {
            scan: "Scan".into(),
            at: [middle.x, middle.y, middle.z],
            radius,
            convex: true,
            swept: 90.0,
            axis: Vec3::new(1.0, 0.0, 0.0),
            centre: middle + Vec3::new(0.0, c, -c),
            middle,
            rms: 0.02,
            along_circle: None,
            edge_on: None,
            answered: false,
        }
    }

    /// The arc drawn for a round lies on it: every point its radius from the axis, the middle
    /// one at the round's middle, spanning the angle it turns.
    #[test]
    fn the_arc_drawn_is_the_round_fitted() {
        let r = round_at(Vec3::new(30.0, 1.5, 18.5), 5.0);
        let pts = arc(&r);
        assert!(pts.len() > 3);
        for p in &pts {
            assert!(((*p - r.centre).len() - 5.0).abs() < 1e-9, "on the round: {p:?}");
        }
        assert!((pts[pts.len() / 2] - r.middle).len() < 1e-9, "centred on the middle");
        let (a, b) = (pts[0] - r.centre, pts[pts.len() - 1] - r.centre);
        assert!((a.dot(b) / 25.0).det_acos().to_degrees().round() == 90.0, "spans the angle it turns");
    }

    /// The button turns tapping on and off; a round read is offered for its edge once.
    #[test]
    fn the_button_taps_then_ends() {
        let mut h = crate::scenario::Harness::new();
        assert!(!picking(&h.app));
        h.app.start("scan.radius");
        assert!(picking(&h.app) && crate::toolbar::shows_pressed(&h.app, "scan.radius"));
        h.app.start("scan.radius");
        assert!(!picking(&h.app), "pressed again, it ends");
        let r = round_at(Vec3::ZERO, 3.0);
        set(Some(State::Picking(Some(r.clone()))));
        let rows = readout(&h.app).expect("read out while tapping");
        assert!(rows.iter().any(|(l, v)| l == "R" && v.contains('3')), "{rows:?}");
        assert!(rows.iter().all(|(_, v)| !v.contains('²')), "a radius is a length: {rows:?}");
        set(None);
        assert!(readout(&h.app).is_none(), "nothing once it ends");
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
        let c = 5.0 * std::f64::consts::FRAC_PI_4.det_cos();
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
        let rows = readout(&h.app).unwrap_or_default();
        assert!(rows.iter().any(|(l, v)| l == "R" && v.starts_with('5')), "read out in Quick Measure's corner: {rows:?}");
        h.frames(2);
        assert!(crate::scenario::rect_of("measure:quick").is_some(), "the corner shows it");
        h.step(&json!({"move": [5.0, 5.0]})).unwrap();
        h.frames(2);
        assert!(HOVER.with(|v| v.borrow().round.is_none()), "moved off, it goes");
        set(None);
    }

    /// On a large scan the round is read beside the window: a pointer that moves on while it is
    /// read lets that read go, and the round of the place it left is never shown at the new one
    /// (scan audit #8: the worker's round was taken whatever its key).
    #[test]
    fn a_round_read_beside_the_window_is_shown_only_where_the_pointer_rests() {
        let mut h = crate::scenario::Harness::new();
        let dir = std::env::temp_dir().join(format!("solidcraft-scan-radius-moved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("rounded.stl");
        h.app.run("solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Rounded"})).unwrap();
        h.app.run("solid.fillet", json!({"edges": [[30, 0, 20]], "radius": 5, "body": "Rounded"})).unwrap();
        h.app.run("file.export_stl", json!({"path": stl, "bodies": ["Rounded"], "quality": "finest"})).unwrap();
        h.app.run("edit.undo", json!({})).unwrap();
        h.app.run("edit.undo", json!({})).unwrap();
        h.app.run("file.insert_mesh", json!({"path": stl})).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        h.step(&json!({"view_anim": "iso"})).unwrap();
        h.app.start("scan.radius");
        crate::scan_job::force(true);
        let gate = crate::scan_job::hold();
        let c = 5.0 * std::f64::consts::FRAC_PI_4.det_cos();
        h.step(&json!({"move": {"world": [30.0, 5.0 - c, 15.0 + c]}})).unwrap();
        let mut first = None;
        for _ in 0..200 {
            h.frames(1);
            first = HOVER.with(|v| v.borrow().pending.as_ref().map(|j| j.flags()));
            if first.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let first = first.expect("the round under the resting pointer is read beside the window");
        // On to the flat top while the round is still being read.
        h.step(&json!({"move": {"world": [30.0, 30.0, 20.0]}})).unwrap();
        h.frames(1);
        assert!(first.superseded(), "the read for the place left is let go");
        gate.open();
        let mut shown = Vec::new();
        for _ in 0..100 {
            h.frames(1);
            shown.push(HOVER.with(|v| v.borrow().round.as_ref().map(|r| r.radius)));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        crate::scan_job::force(false);
        set(None);
        for _ in 0..2000 {
            if first.finished() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(first.finished(), "the read for the place left ends");
        assert!(!first.delivered(), "the read for the place left handed nothing back");
        assert!(shown.iter().all(|r| r.is_none_or(|r| (r - 5.0).abs() > 0.5)), "the round left behind is not shown on the flat top: {shown:?}");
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
        let c = 5.0 * std::f64::consts::FRAC_PI_4.det_cos();
        let at = [30.0, 5.0 - c, 15.0 + c];
        let middle = Vec3::new(at[0], at[1], at[2]);
        let r = Round { scan, at, edge_on: Some("Part".into()), ..round_at(middle, 5.0) };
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
