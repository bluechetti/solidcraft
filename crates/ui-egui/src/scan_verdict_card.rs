//! The scan verdict card (`scan.verdict`'s reply): done or not, the two shares against the
//! target, what is open, and each worst place with Show (turn the view to it) and, where the card
//! offers it, Fix this. The agent chat ends a message that read a verdict with it; the Scan tab's
//! Model vs Scan Check dialog shows it, and opens on it after Scan to CAD.

use egui::RichText;
use serde_json::Value;
use solidcraft_theme::Tokens;

use crate::dialogs::tool_body::ToolBody;
use crate::tool_form::{Content, Control, Field};
use crate::ui_kit;
use crate::ui_kit::BackingTooltipExt as _;

/// What a click on the card asks for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PlaceAction {
    /// Turn the view to this place.
    Show(Value),
    /// Ask for this place to be fixed.
    Fix(Value),
}

fn tr(id: &'static str) -> &'static str {
    solidcraft_ui_text::tr(id)
}

/// How many open issues and how many worst places are shown; the rest are counted, not dropped
/// unseen.
const SHOWN: usize = 3;

/// What the card says of a reply, the same wherever it is drawn.
struct Said {
    met: bool,
    title: &'static str,
    /// Which scan against which model: the model is the one solid shown when none is named,
    /// so hiding a body changed what a fresh reading compared (scan audit, rank 20).
    compared: Option<String>,
    shares: String,
    issues: Vec<String>,
    more_issues: Option<String>,
    places: Vec<(Value, String)>,
    more_places: Option<String>,
}

fn said(reply: &Value) -> Said {
    let met = reply.get("verdict").and_then(Value::as_str) == Some("met");
    let share = |k: &str| reply.get(k).and_then(Value::as_f64).map_or_else(|| "?".to_owned(), |v| format!("{:.0} %", v * 100.0));
    let tolerance = reply.get("tolerance").and_then(Value::as_f64).map_or_else(|| "?".to_owned(), |v| format!("{v} mm"));
    let listed = |k: &str| reply.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let more = |all: usize| (all > SHOWN).then(|| solidcraft_ui_text::format("ui.agent_chat_verdict_more", &[("count", &(all - SHOWN).to_string())]));
    let (issues, places) = (listed("issues"), listed("places"));
    Said {
        met,
        title: if met { tr!("ui.agent_chat_verdict_met") } else { tr!("ui.agent_chat_verdict_not_done") },
        compared: match (reply.get("scan").and_then(Value::as_str), reply.get("model").and_then(Value::as_str)) {
            (Some(scan), Some(model)) => Some(solidcraft_ui_text::format("ui.scan_compared", &[("scan", scan), ("model", model)])),
            _ => None,
        },
        shares: solidcraft_ui_text::format(
            "ui.agent_chat_verdict_shares",
            &[("scan", &share("scan_within")), ("model", &share("model_within")), ("tolerance", &tolerance), ("target", &share("target"))],
        ),
        issues: issues.iter().take(SHOWN).filter_map(|i| i.get("detail").and_then(Value::as_str)).map(|d| format!("• {d}")).collect(),
        more_issues: more(issues.len()),
        places: places.iter().take(SHOWN).map(|p| (p.clone(), crate::agent_chat::verdict_place(p))).collect(),
        more_places: more(places.len()),
    }
}

/// The card for `reply`, its buttons' handles under `handle` (`<handle>:show:<i>`,
/// `<handle>:fix:<i>`). `current`: read on the design as it is (else it says so, and offers no
/// Fix); `fix`: the card offers Fix this.
pub(crate) fn card(ui: &mut egui::Ui, handle: &str, reply: &Value, current: bool, fix: bool) -> Option<PlaceAction> {
    let t = Tokens::get();
    let said = said(reply);
    let mut action = None;
    let tone = if said.met { ui_kit::AssistantTone::Success } else { ui_kit::AssistantTone::Warning };
    ui_kit::banner(ui, tone, |ui| {
        ui.label(RichText::new(said.title).strong().color(t.text));
        let dim = |ui: &mut egui::Ui, text: &str| ui.add(egui::Label::new(RichText::new(text).color(t.text_dim).size(t.font_caption)).wrap());
        if let Some(compared) = &said.compared {
            dim(ui, compared);
        }
        dim(ui, &said.shares);
        if !current {
            ui.label(RichText::new(tr("ui.agent_chat_verdict_stale")).color(t.text_dim).size(t.font_caption));
        }
        for issue in said.issues.iter().chain(&said.more_issues) {
            dim(ui, issue);
        }
        for (i, (place, what)) in said.places.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(what).color(t.text).size(t.font_caption));
                let show = ui_kit::button(ui, tr("ui.agent_chat_verdict_show"), ui_kit::Button::Normal)
                    .backing_on_hover_text(tr("ui.agent_chat_verdict_show_tip"));
                solidcraft_ui_registry::publish_handle(&format!("{handle}:show:{i}"), show.rect.center());
                if show.clicked() {
                    action = Some(PlaceAction::Show(place.clone()));
                }
                if fix && current {
                    let asked = ui_kit::button(ui, tr("ui.agent_chat_verdict_fix"), ui_kit::Button::Normal)
                        .backing_on_hover_text(tr("ui.agent_chat_verdict_fix_tip"));
                    solidcraft_ui_registry::publish_handle(&format!("{handle}:fix:{i}"), asked.rect.center());
                    if asked.clicked() {
                        action = Some(PlaceAction::Fix(place.clone()));
                    }
                }
            });
        }
        if let Some(more) = &said.more_places {
            dim(ui, more);
        }
    });
    action
}

#[cfg_attr(not(test), allow(dead_code, reason = "with `show`"))]
fn note<'a>(id: &'a str, text: &'a str) -> Field<'a> {
    Field::content(id, Content::Note(text))
}

/// [`card`] in a tool body, its buttons under the same handles. A form has no tinted band there: what
/// the band's colour said, a verdict not met, its first line says as a warning.
#[cfg_attr(not(test), allow(dead_code, reason = "for Model vs Scan Check, once it is ported"))]
pub(crate) fn show(host: &mut impl ToolBody, handle: &str, reply: &Value, current: bool, fix: bool) -> Option<PlaceAction> {
    let said = said(reply);
    let id = |part: &str| format!("{handle}:{part}");
    let [title, compared, shares, stale, more_issues, more_places] = ["title", "compared", "shares", "stale", "more_issues", "more_places"].map(id);
    let issues: Vec<(String, &str)> = said.issues.iter().enumerate().map(|(i, issue)| (id(&format!("issue:{i}")), issue.as_str())).collect();
    let mut fields = vec![if said.met { Field::status(&title, said.title) } else { Field::warning(&title, said.title) }];
    fields.extend(said.compared.as_deref().map(|text| note(&compared, text)));
    fields.push(note(&shares, &said.shares));
    if !current {
        fields.push(note(&stale, tr!("ui.agent_chat_verdict_stale")));
    }
    fields.extend(issues.iter().map(|(id, text)| note(id, text)));
    fields.extend(said.more_issues.as_deref().map(|text| note(&more_issues, text)));
    host.show(fields);
    let mut action = None;
    for (i, (place, what)) in said.places.iter().enumerate() {
        let [at, actions, show_id, fix_id] = ["place", "actions", "show", "fix"].map(|part| id(&format!("{part}:{i}")));
        let (mut show, mut asked) = (false, false);
        let mut buttons = vec![(show_id.as_str(), tr!("ui.agent_chat_verdict_show"), true, &mut show)];
        let mut tip = tr!("ui.agent_chat_verdict_show_tip").to_owned();
        if fix && current {
            buttons.push((fix_id.as_str(), tr!("ui.agent_chat_verdict_fix"), true, &mut asked));
            tip = format!("{tip}\n{}", tr!("ui.agent_chat_verdict_fix_tip"));
        }
        host.show([note(&at, what), Field::control(&actions, Control::Actions { buttons }).with_help(&tip)]);
        if show {
            action = Some(PlaceAction::Show(place.clone()));
        }
        if asked {
            action = Some(PlaceAction::Fix(place.clone()));
        }
    }
    if let Some(more) = said.more_places.as_deref() {
        host.show([note(&more_places, more)]);
    }
    action
}
