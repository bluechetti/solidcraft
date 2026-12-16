//! The rows the scan tools share, as fields: on a host with no desktop kit they say the same words
//! and take the same edits as the kit's rows beside them, and on the desktop they draw, with the
//! card's buttons under the same handles.

use std::cell::Cell;
use std::time::Duration;

use serde_json::json;
use solidcraft_engine::Session;
use solidcraft_ui_intent::form::{Content, Control, Element, Field, Numeric, ResultSeverity, validate};

use crate::dialogs::tool_body::{Picks, ToolBody, describe};
use crate::dialogs::{Dialog, Kind};
use crate::scan_area::{self, Area};
use crate::scan_detail::{self, Detail};
use crate::scan_fidelity::{self, Stats};
use crate::scan_verdict_card::{self, PlaceAction};
use crate::{Services, SolveApp, scenario, ui_kit};

/// What the user does to one field.
enum Do {
    /// An option of a choice, or a whole number typed.
    Pick(usize),
    Type(f64),
    Press,
}

/// A host that writes down each field it is given, as one line, and does one thing to one of them.
#[derive(Default)]
struct Host {
    act: Option<(&'static str, Do)>,
    acted: bool,
    lines: Vec<String>,
    again: Cell<Option<Duration>>,
}

impl Host {
    fn doing(id: &'static str, act: Do) -> Self {
        Self { act: Some((id, act)), ..Self::default() }
    }

    fn has(&self, id: &str) -> bool {
        self.lines.iter().any(|l| l.split(' ').next() == Some(id))
    }
}

impl ToolBody for Host {
    fn picks(&mut self, _: Picks<'_>) {}

    fn fields(&mut self, fields: Vec<Field<'_>>) {
        validate(&fields).unwrap();
        for field in fields {
            let id = field.id;
            let act = self.act.as_ref().filter(|(at, _)| *at == id).map(|(_, act)| act);
            let said = match field.element {
                Element::Value(label, text) => format!("value {label}: {text}"),
                Element::Hint(text) => format!("hint {text}"),
                Element::Status(text, severity) => format!(
                    "{} {text}",
                    match severity {
                        ResultSeverity::Normal => "status",
                        ResultSeverity::Warning => "warning",
                        ResultSeverity::Error => "error",
                    }
                ),
                Element::Content(Content::Note(text)) => format!("note {text}"),
                Element::Content(Content::Error(text)) => format!("error {text}"),
                Element::Toggle(label, on) => {
                    let said = format!("toggle {label}: {on}");
                    if let Some(Do::Press) = act {
                        (*on, self.acted) = (!*on, true);
                    }
                    said
                }
                Element::Choice { label, selected, options, targets, .. } => {
                    let said = format!("choice {label}: {} of {options:?} as {:?}", options[*selected], targets.unwrap_or_default());
                    if let Some(Do::Pick(at)) = act {
                        (*selected, self.acted) = (*at, true);
                    }
                    said
                }
                Element::Numeric(Numeric::BoundedLength(label, value, units, decimals, range, _)) => {
                    let said = format!("length {label}: {value} {units} .{decimals} in {range:?}");
                    if let Some(Do::Type(typed)) = act {
                        (*value, self.acted) = (*typed, true);
                    }
                    said
                }
                Element::Numeric(Numeric::Unsigned(label, value, range, _, suffix)) => {
                    let said = format!("count {label}: {value}{suffix} in {range:?}");
                    if let Some(Do::Pick(typed)) = act {
                        (*value, self.acted) = (u32::try_from(*typed).unwrap(), true);
                    }
                    said
                }
                Element::Action { label, enabled, clicked, .. } => {
                    if let Some(Do::Press) = act {
                        (*clicked, self.acted) = (true, true);
                    }
                    format!("button {label}{}", if enabled { "" } else { " (off)" })
                }
                Element::Control(Control::Actions { buttons }) => {
                    let mut said = String::from("buttons");
                    for (target, label, _, clicked) in buttons {
                        said += &format!(" {target}={label}");
                        if let Some((at, Do::Press)) = &self.act
                            && *at == target
                        {
                            (*clicked, self.acted) = (true, true);
                        }
                    }
                    said
                }
                _ => "another kind of field".into(),
            };
            let help = field.help.map(|h| format!(" ? {h}")).unwrap_or_default();
            self.lines.push(format!("{id} {said}{help}"));
        }
    }

    fn request_frame_after(&self, delay: Duration) {
        self.again.set(Some(delay));
    }
}

fn app() -> SolveApp {
    crate::test_support::host_data();
    SolveApp::new(Session::default(), Services::default())
}

#[test]
fn the_area_offers_its_ways_and_its_radius() {
    let app = app();
    let show = |host: &mut Host, area: &mut Area| scan_area::show(&app, host, "a_area", area);
    let mut area = Area::default();
    let mut host = Host::default();
    show(&mut host, &mut area);
    let names = [tr!("ui.scan_area_piece"), tr!("ui.scan_area_grow"), tr!("ui.scan_fit_area_round"), tr!("ui.scan_area_selected")];
    let choice = format!("a_area choice {}: {} of {names:?} as []", tr!("ui.scan_fit_area"), names[0]);
    assert_eq!(host.lines, [choice], "one choice, and no radius until it counts");
    for (at, way) in [(1, scan_area::GROW), (2, scan_area::ROUND), (3, scan_area::SELECTED), (0, scan_area::PIECE)] {
        let mut host = Host::doing("a_area", Do::Pick(at));
        show(&mut host, &mut area);
        assert!(host.acted);
        assert_eq!(area.way, way, "option {at}");
        assert_eq!(host.has("a_area_radius"), way == scan_area::ROUND, "the radius shows for a ball round the click only: {:?}", host.lines);
    }
    area.way = scan_area::ROUND;
    let mut host = Host::doing("a_area_radius", Do::Type(7.5));
    show(&mut host, &mut area);
    assert!(host.acted);
    assert!((area.radius - 7.5).abs() < 1e-12, "{}", area.radius);
    assert!(host.lines[1].ends_with("in 0.0..=inf"), "no radius below 0: {}", host.lines[1]);

    // Only the ways the tool offers, in its order; the one that grows by its own name.
    let ways = [scan_area::GROW, scan_area::PIECE];
    let mut area = Area { way: scan_area::PIECE, ..Area::default() };
    let mut host = Host::doing("b_area", Do::Pick(0));
    scan_area::show_of(&app, &mut host, "b_area", &mut area, &ways, "ui.scan_fit_area_shape");
    assert_eq!(area.way, scan_area::GROW, "the first way offered, not the first there is");
    assert!(host.lines[0].contains(tr!("ui.scan_fit_area_shape")), "{:?}", host.lines);
}

#[test]
fn fit_within_takes_any_number_and_says_what_it_is() {
    let app = app();
    let mut value = 0.25;
    let mut host = Host::doing("fit_within", Do::Type(0.0));
    scan_fidelity::fit_within(&app, &mut host, &mut value);
    let decimals = app.preferences.length_decimals.max(3);
    assert_eq!(
        host.lines,
        [format!(
            "fit_within length {}: 0.25 {} .{decimals} in -inf..=inf ? {}",
            tr!("ui.fit_within"),
            app.session.doc.units,
            tr!("ui.fit_within_tip")
        )]
    );
    assert!(host.acted && value == 0.0, "0 is kept for the tools that take it for the scan's own: {value}");
}

/// The share within the tolerance in the row, the whole line as its help, and a fit that fails said
/// in words too: the kit's row says that in red.
#[test]
fn a_fit_that_fails_says_so() {
    let app = app();
    let within = |within: f64| Stats { rms: 0.05, mean: 0.0, max_above: 0.2, max_below: -0.2, within, count: 100 };
    let rows = |s: &Stats, also: Option<&str>| {
        let mut host = Host::default();
        scan_fidelity::show_readout(&app, &mut host, "fit", s, 0.1, also);
        host.lines
    };
    let good = rows(&within(1.0), None);
    assert_eq!(good.len(), 1, "{good:?}");
    assert!(good[0].starts_with(&format!("fit value {}: ", tr!("ui.scan_fit_result"))) && good[0].contains("100 %"), "{good:?}");
    let bad = rows(&within(0.4), Some("Crossed the seam."));
    assert_eq!(bad.len(), 2, "{bad:?}");
    assert!(bad[0].contains("40 %") && bad[0].contains(" ? Crossed the seam.\n"), "what the tool says comes first: {bad:?}");
    let why = scan_fidelity::verdict(0.4, solidcraft_engine::cmd::scan::SURFACE_FIT_SHARE);
    assert_eq!(bad[1], format!("fit_fails error {why}"));
}

#[test]
fn each_kind_of_detail_is_one_detail_row_with_its_count() {
    crate::test_support::host_data();
    let tip = tr!("ui.scan_detail_tip");
    let label = tr!("ui.scan_fit_detail");
    // Typed (New Free Form), and the count the fit went to when more.
    let mut count = 6;
    let mut host = Host::doing("d", Do::Pick(9));
    scan_detail::show(&mut host, "d", Detail::Count { count: &mut count, range: 4..=12, used: None });
    assert_eq!(host.lines, [format!("d count {label}: 6 in 4..=12 ? {tip}")]);
    assert_eq!(count, 9);
    let mut host = Host::default();
    scan_detail::show(&mut host, "d", Detail::Count { count: &mut count, range: 4..=12, used: Some(12) });
    assert!(host.lines[1].starts_with("d_made value : → 12 ? "), "{:?}", host.lines);
    let mut host = Host::default();
    scan_detail::show(&mut host, "d", Detail::Count { count: &mut count, range: 4..=12, used: Some(9) });
    assert_eq!(host.lines.len(), 1, "nothing to add when it used what was asked: {:?}", host.lines);

    // Automatic or Set (Fit Surface, Fit Patches): the count it came to, or the one to set.
    let (mut way, mut count) = (scan_detail::AUTO, 8);
    let ways = [tr!("ui.scan_fit_detail_auto"), tr!("ui.scan_fit_detail_set")];
    let mut host = Host::default();
    scan_detail::show(&mut host, "d", Detail::AutoOrSet { way: &mut way, count: &mut count, range: 4..=30, chosen: Some(17) });
    assert_eq!(host.lines, [format!(r#"d choice {label}: {} of {ways:?} as ["d:0", "d:1"] ? {tip}"#, ways[0]), "d_made value : 17".into()]);
    let mut host = Host::doing("d", Do::Pick(scan_detail::SET));
    scan_detail::show(&mut host, "d", Detail::AutoOrSet { way: &mut way, count: &mut count, range: 4..=30, chosen: Some(17) });
    assert_eq!(way, scan_detail::SET);
    assert!(host.has("d_count") && !host.has("d_made"), "the count to set, in the frame it is picked: {:?}", host.lines);
    let mut host = Host::doing("d_count", Do::Pick(21));
    scan_detail::show(&mut host, "d", Detail::AutoOrSet { way: &mut way, count: &mut count, range: 4..=30, chosen: None });
    assert_eq!(count, 21);

    // Low, Medium or Fine (Wrap Surface), and the net it made.
    let mut level = 0;
    let mut host = Host::doing("d", Do::Pick(2));
    scan_detail::show(&mut host, "d", Detail::Levels { level: &mut level, net: Some([8, 12]) });
    assert_eq!(level, 2);
    assert!(host.lines[0].ends_with(&format!(r#"as ["d:0", "d:1", "d:2"] ? {tip}"#)), "{:?}", host.lines);
    assert_eq!(host.lines[1], "d_made value : 8 × 12");
}

#[test]
fn a_preview_being_worked_out_says_so_and_looks_again() {
    crate::test_support::host_data();
    let mut host = Host::default();
    crate::scan_job::refining(&mut host, "x_refining");
    assert_eq!(host.lines, [format!("x_refining hint {}", tr!("ui.scan_refining"))]);
    assert_eq!(host.again.get(), Some(Duration::from_millis(100)));
}

/// A verdict not met, with more issues and places than the card shows.
fn verdict() -> serde_json::Value {
    let place = |k: i32| json!({"kind": if k % 2 == 0 { "missing" } else { "extra" }, "at": [k, 0, 0], "depth": 1.5, "area": 20.0});
    json!({
        "verdict": "not_met", "scan": "Tube", "model": "Body1", "scan_within": 0.91, "model_within": 0.88, "tolerance": 0.1, "target": 0.95,
        "issues": (0..4).map(|k| json!({"detail": format!("Issue {k}")})).collect::<Vec<_>>(),
        "places": (0..5).map(place).collect::<Vec<_>>(),
    })
}

#[test]
fn the_verdict_card_says_the_verdict_and_its_worst_places() {
    crate::test_support::host_data();
    let reply = verdict();
    let mut host = Host::default();
    assert!(scan_verdict_card::show(&mut host, "v", &reply, true, true).is_none());
    let ids: Vec<&str> = host.lines.iter().map(|l| l.split(' ').next().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "v:title",
            "v:compared",
            "v:shares",
            "v:issue:0",
            "v:issue:1",
            "v:issue:2",
            "v:more_issues",
            "v:place:0",
            "v:actions:0",
            "v:place:1",
            "v:actions:1",
            "v:place:2",
            "v:actions:2",
            "v:more_places"
        ]
    );
    assert_eq!(host.lines[0], format!("v:title warning {}", tr!("ui.agent_chat_verdict_not_done")));
    assert!(host.lines[1].contains("Tube") && host.lines[1].contains("Body1"), "which scan against which model: {}", host.lines[1]);
    assert!(host.lines[2].contains("91 %") && host.lines[2].contains("88 %") && host.lines[2].contains("95 %"), "{}", host.lines[2]);
    assert!(host.lines[6].contains('1') && host.lines[13].contains('2'), "what is left out is counted: {:?}", host.lines);
    assert!(host.lines[8].contains("v:show:0=") && host.lines[8].contains("v:fix:0="), "{}", host.lines[8]);

    // Each button answers with its own place.
    let mut host = Host::doing("v:show:1", Do::Press);
    let Some(PlaceAction::Show(place)) = scan_verdict_card::show(&mut host, "v", &reply, true, true) else { panic!("Show") };
    assert_eq!(place, reply["places"][1]);
    let mut host = Host::doing("v:fix:2", Do::Press);
    let Some(PlaceAction::Fix(place)) = scan_verdict_card::show(&mut host, "v", &reply, true, true) else { panic!("Fix") };
    assert_eq!(place, reply["places"][2]);

    // Read before the last change: it says so and offers no Fix. Nor does a card that has none.
    let mut host = Host::default();
    scan_verdict_card::show(&mut host, "v", &reply, false, true);
    assert!(host.has("v:stale") && !host.lines.iter().any(|l| l.contains("v:fix:")), "{:?}", host.lines);
    let mut host = Host::default();
    scan_verdict_card::show(&mut host, "v", &reply, true, false);
    assert!(!host.has("v:stale") && !host.lines.iter().any(|l| l.contains("v:fix:")), "{:?}", host.lines);

    // Met, and nothing left over.
    let mut host = Host::default();
    scan_verdict_card::show(&mut host, "v", &json!({"verdict": "met"}), true, true);
    assert_eq!(host.lines.len(), 2, "{:?}", host.lines);
    assert_eq!(host.lines[0], format!("v:title status {}", tr!("ui.agent_chat_verdict_met")));
}

/// A few frames of `rows` on the desktop with a click on `click` in the last two, and whether
/// `rows` ever answered true.
fn desktop(click: Option<&str>, mut rows: impl FnMut(&mut egui::Ui) -> bool) -> bool {
    let ctx = crate::fonts::test_context();
    let mut answered = false;
    for frame in 0..4 {
        let mut events = Vec::new();
        if let Some(at) = click.filter(|_| frame > 1) {
            let pos = scenario::handle_at(at).unwrap_or_else(|| panic!("no {at} on the desktop"));
            events.push(egui::Event::PointerMoved(pos));
            events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: frame == 2, modifiers: Default::default() });
        }
        solidcraft_ui_registry::clear_handles();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 900.0))),
            time: Some(f64::from(frame) / 60.0),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| ui_kit::scope(ui, |ui| answered |= rows(ui)));
        output.textures_delta.clear();
    }
    answered
}

/// On the desktop the card as fields has the kit card's buttons under the same handles, and they
/// do the same.
#[test]
fn the_verdict_card_keeps_its_handles_on_the_desktop() {
    let reply = verdict();
    for handle in ["v:show:0", "v:show:2", "v:fix:1"] {
        let pressed = |action: Option<PlaceAction>| {
            let i: usize = handle[handle.len() - 1..].parse().unwrap();
            match action {
                Some(PlaceAction::Show(p)) => handle.contains("show") && p == reply["places"][i],
                Some(PlaceAction::Fix(p)) => handle.contains("fix") && p == reply["places"][i],
                None => false,
            }
        };
        assert!(desktop(Some(handle), |ui| pressed(scan_verdict_card::card(ui, "v", &reply, true, true))), "the kit's card: {handle}");
        assert!(desktop(Some(handle), |ui| pressed(scan_verdict_card::show(ui, "v", &reply, true, true))), "as fields: {handle}");
    }
}

/// The Detail row as fields draws its segments under the names they have in the kit's row.
#[test]
fn the_detail_row_keeps_its_segments_on_the_desktop() {
    for segment in ["d:0", "d:1", "d:2"] {
        let want: usize = segment[2..].parse().unwrap();
        let (mut kit, mut fields) = (1, 1);
        desktop(Some(segment), |ui| {
            scan_detail::row(ui, "d", Detail::Levels { level: &mut kit, net: None });
            false
        });
        desktop(Some(segment), |ui| {
            scan_detail::show(ui, "d", Detail::Levels { level: &mut fields, net: None });
            false
        });
        assert_eq!((kit, fields), (want, want), "{segment}");
    }
}

fn described(app: &mut SolveApp, kind: &str, host: &mut Host) -> Dialog {
    app.start(kind);
    let mut dialog = app.dialog.take().unwrap_or_else(|| panic!("{kind} opens"));
    describe(app, &mut dialog, host);
    dialog
}

/// Curve on Scan and Section to Sketch show their rows on a host with no desktop kit, and take its
/// edits: the window draws from the same fields.
#[test]
fn the_ported_panels_describe_themselves_without_the_desktop_kit() {
    let mut h = scenario::Harness::new();
    let path = h.dir.join("wedge.obj");
    std::fs::write(&path, "v 0 0 0\nv 20 0 0\nv 0 20 0\nv 0 0 20\nf 1 3 2\nf 1 2 4\nf 2 3 4\nf 3 1 4\n").unwrap();
    h.app.run("file.insert_mesh", json!({"path": path})).unwrap();

    let mut host = Host::doing("scan_curve_closed", Do::Press);
    let dialog = described(&mut h.app, "scan.curve_on_scan", &mut host);
    for id in ["scan_curve_points", "scan_curve_closed", "fit_within", "scan_curve_undo_point", "scan_curve_hint"] {
        assert!(host.has(id), "Curve on Scan shows {id}: {:?}", host.lines);
    }
    assert!(host.lines.iter().any(|l| l.starts_with("scan_curve_undo_point button") && l.ends_with("(off)")), "no point to remove: {:?}", host.lines);
    let Kind::ScanCurve(k) = &dialog.kind else { panic!("Curve on Scan") };
    assert!(k.closed);

    let mut host = Host::doing("scan_section_offset", Do::Type(3.5));
    let dialog = described(&mut h.app, "scan.section_sketch", &mut host);
    for id in ["scan_section_plane", "scan_section_offset", "fit_within", "scan_section_found", "scan_section_hint"] {
        assert!(host.has(id), "Section to Sketch shows {id}: {:?}", host.lines);
    }
    let Kind::ScanSection(k) = &dialog.kind else { panic!("Section to Sketch") };
    assert!((k.offset - 3.5).abs() < 1e-12, "{}", k.offset);
    assert!(k.offset_set, "an offset typed is kept: the cut no longer follows the scan's middle");
}
