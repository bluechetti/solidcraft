//! The scan verdict card (`scan.verdict`'s reply): done or not, the two shares against the
//! target, what is open, and each worst place with Show (turn the view to it) and, where the card
//! offers it, Fix this. The agent chat ends a message that read a verdict with it; the Scan tab's
//! Scan Verdict dialog shows it, and opens on it after Scan to CAD.

use egui::RichText;
use serde_json::Value;
use solidcraft_theme::Tokens;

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

/// The card for `reply`, its buttons' handles under `handle` (`<handle>:show:<i>`,
/// `<handle>:fix:<i>`). `current`: read on the design as it is (else it says so, and offers no
/// Fix); `fix`: the card offers Fix this.
pub(crate) fn card(ui: &mut egui::Ui, handle: &str, reply: &Value, current: bool, fix: bool) -> Option<PlaceAction> {
    let t = Tokens::get();
    let met = reply.get("verdict").and_then(Value::as_str) == Some("met");
    let share = |k: &str| reply.get(k).and_then(Value::as_f64).map_or_else(|| "?".to_owned(), |v| format!("{:.0} %", v * 100.0));
    let tolerance = reply.get("tolerance").and_then(Value::as_f64).map_or_else(|| "?".to_owned(), |v| format!("{v} mm"));
    let mut action = None;
    let tone = if met { ui_kit::AssistantTone::Success } else { ui_kit::AssistantTone::Warning };
    ui_kit::assistant_banner(ui, tone, |ui| {
        let title = if met { tr("ui.agent_chat_verdict_met") } else { tr("ui.agent_chat_verdict_not_done") };
        ui.label(RichText::new(title).strong().color(t.text));
        // Which scan against which model: the model is the one solid shown when none is named,
        // so hiding a body changed what a fresh reading compared (scan audit, rank 20).
        if let (Some(scan), Some(model)) = (reply.get("scan").and_then(Value::as_str), reply.get("model").and_then(Value::as_str)) {
            let compared = solidcraft_ui_text::format("ui.scan_compared", &[("scan", scan), ("model", model)]);
            ui.add(egui::Label::new(RichText::new(compared).color(t.text_dim).size(t.font_caption)).wrap());
        }
        let shares = solidcraft_ui_text::format(
            "ui.agent_chat_verdict_shares",
            &[("scan", &share("scan_within")), ("model", &share("model_within")), ("tolerance", &tolerance), ("target", &share("target"))],
        );
        ui.add(egui::Label::new(RichText::new(shares).color(t.text_dim).size(t.font_caption)).wrap());
        if !current {
            ui.label(RichText::new(tr("ui.agent_chat_verdict_stale")).color(t.text_dim).size(t.font_caption));
        }
        let issues = reply.get("issues").and_then(Value::as_array).map_or(0, Vec::len);
        for issue in reply.get("issues").and_then(Value::as_array).into_iter().flatten().take(3) {
            if let Some(detail) = issue.get("detail").and_then(Value::as_str) {
                ui.add(egui::Label::new(RichText::new(format!("• {detail}")).color(t.text_dim).size(t.font_caption)).wrap());
            }
        }
        // What the card leaves out is counted, not dropped unseen.
        let more = |ui: &mut egui::Ui, all: usize| {
            if all > 3 {
                let said = solidcraft_ui_text::format("ui.agent_chat_verdict_more", &[("count", &(all - 3).to_string())]);
                ui.label(RichText::new(said).color(t.text_dim).size(t.font_caption));
            }
        };
        more(ui, issues);
        for (i, place) in reply.get("places").and_then(Value::as_array).into_iter().flatten().take(3).enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(crate::agent_chat::verdict_place(place)).color(t.text).size(t.font_caption));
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
        more(ui, reply.get("places").and_then(Value::as_array).map_or(0, Vec::len));
    });
    action
}
