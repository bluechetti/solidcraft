//! The Detail row the scan fitters share (controls audit 2026-12-10: Free Form's Points, Wrap
//! Surface's Details, Fit Surface's and Fit Patches' Detail with Control points under it were one
//! idea under four names). One row, Detail, with how much detail the surface gets and the count it
//! comes to beside it. Each fitter keeps its own way of saying it, its range, its default and its
//! command's parameter, so what it makes is unchanged:
//!
//! - [`Detail::Count`]: control points each way, typed (New Free Form, 4 to 12).
//! - [`Detail::AutoOrSet`]: Automatic (as many as the tolerance asks) or Set to a count (Fit
//!   Surface and Fit Patches, 4 to 30).
//! - [`Detail::Levels`]: Low, Medium or Fine (Wrap Surface; its net follows the scan, so the
//!   levels have no count of their own until the net is made).

use crate::dialogs::form_row;
use crate::dialogs::tool_body::ToolBody;
use crate::tool_form::{Field, Numeric};
use crate::ui_kit::{self, BackingTooltipExt as _};

/// How a fitter sets its detail.
pub(crate) enum Detail<'a> {
    /// Control points each way, in `range`; `used` the count the fit went to when more.
    Count { count: &'a mut usize, range: std::ops::RangeInclusive<usize>, used: Option<usize> },
    /// [`AUTO`] or [`SET`] in `way`, the count in `range` when set; `chosen` the count Automatic
    /// came to.
    AutoOrSet { way: &'a mut usize, count: &'a mut usize, range: std::ops::RangeInclusive<usize>, chosen: Option<usize> },
    /// Low, Medium or Fine; `net` the net it made (each way).
    Levels { level: &'a mut usize, net: Option<[usize; 2]> },
}

/// [`Detail::AutoOrSet`]'s ways: as many control points as the tolerance asks, or the count set.
pub(crate) const AUTO: usize = 0;
pub(crate) const SET: usize = 1;

fn tr(id: &'static str) -> &'static str {
    solidcraft_ui_text::tr(id)
}

/// The Detail row. `id` names the row's choice (its segments are `{id}:0`, `{id}:1`, …).
pub(crate) fn row(ui: &mut egui::Ui, id: &str, detail: Detail<'_>) {
    let tip = tr("ui.scan_detail_tip");
    let segments = |n: usize| (0..n).map(|k| format!("{id}:{k}")).collect::<Vec<_>>();
    ui_kit::with_row_label_tooltip(ui, tip, |ui| {
        form_row(ui, tr("ui.scan_fit_detail"), |ui| match detail {
            Detail::Count { count, range, used } => {
                ui_kit::number_field(ui, count, range, 0.2, "");
                if let Some(used) = used.filter(|u| *u > *count) {
                    let why = solidcraft_ui_text::format("ui.scan_free_form_points_used", &[("count", &used.to_string())]);
                    ui_kit::text(ui, &format!("→ {used}"), ui_kit::Text::Cell).backing_on_hover_text(why);
                }
            }
            Detail::AutoOrSet { way, count, range, chosen } => {
                let targets = segments(2);
                let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
                let options = [tr("ui.scan_fit_detail_auto"), tr("ui.scan_fit_detail_set")];
                let config = ui_kit::Segments { targets: &targets, intrinsic: true, compact: true, ..Default::default() };
                ui_kit::segmented(ui, way, &options, config);
                if *way == SET {
                    ui_kit::number_field(ui, count, range, 0.2, "");
                } else if let Some(chosen) = chosen {
                    ui_kit::text(ui, &chosen.to_string(), ui_kit::Text::Cell);
                }
            }
            Detail::Levels { level, net } => {
                let targets = segments(3);
                let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
                let options = [tr("ui.scan_wrap_low"), tr("ui.scan_wrap_medium"), tr("ui.scan_wrap_fine")];
                let config = ui_kit::Segments { targets: &targets, intrinsic: true, compact: true, ..Default::default() };
                ui_kit::segmented(ui, level, &options, config);
                if let Some([nu, nv]) = net {
                    ui_kit::text(ui, &format!("{nu} × {nv}"), ui_kit::Text::Cell);
                }
            }
        })
    });
}

/// [`row`] in a tool body: the same Detail as the field `id` (its segments keep their names). A
/// field there holds one control, so what stands beside it in [`row`] is the row under it: the count
/// to set (`{id}_count`), or the one the fit came to (`{id}_made`).
#[cfg_attr(not(test), allow(dead_code, reason = "for Free Form, Wrap Surface, Fit Surface and Fit Patches, as each is ported"))]
pub(crate) fn show(host: &mut impl ToolBody, id: &str, detail: Detail<'_>) {
    let (label, tip) = (tr!("ui.scan_fit_detail"), tr!("ui.scan_detail_tip"));
    let (count_id, made_id) = (format!("{id}_count"), format!("{id}_made"));
    let targets = |n: usize| (0..n).map(|k| format!("{id}:{k}")).collect::<Vec<_>>();
    match detail {
        Detail::Count { count, range, used } => {
            set_count(host, id, label, count, range);
            if let Some(used) = used.filter(|u| *u > *count) {
                let why = solidcraft_ui_text::format("ui.scan_free_form_points_used", &[("count", &used.to_string())]);
                host.show([Field::value(&made_id, "", &format!("→ {used}")).with_help(&why)]);
            }
        }
        Detail::AutoOrSet { way, count, range, chosen } => {
            let targets = targets(2);
            let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
            let options = [tr!("ui.scan_fit_detail_auto"), tr!("ui.scan_fit_detail_set")];
            host.show([Field::segments(id, label, way, &options, &targets).with_help(tip)]);
            if *way == SET {
                set_count(host, &count_id, "", count, range);
            } else if let Some(chosen) = chosen {
                host.show([Field::value(&made_id, "", &chosen.to_string())]);
            }
        }
        Detail::Levels { level, net } => {
            let targets = targets(3);
            let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
            let options = [tr!("ui.scan_wrap_low"), tr!("ui.scan_wrap_medium"), tr!("ui.scan_wrap_fine")];
            host.show([Field::segments(id, label, level, &options, &targets).with_help(tip)]);
            if let Some([nu, nv]) = net {
                host.show([Field::value(&made_id, "", &format!("{nu} × {nv}"))]);
            }
        }
    }
}

/// The count of control points each way, in `range`, as the field `id`.
#[cfg_attr(not(test), allow(dead_code, reason = "with `show`"))]
fn set_count(host: &mut impl ToolBody, id: &str, label: &str, count: &mut usize, range: std::ops::RangeInclusive<usize>) {
    let whole = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let mut asked = whole(*count);
    let field = Numeric::Unsigned(label, &mut asked, whole(*range.start())..=whole(*range.end()), 0.2, "");
    host.show([Field::numeric(id, field).with_help(tr!("ui.scan_detail_tip"))]);
    *count = asked as usize;
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    /// New Free Form, Wrap Surface, Fit Surface and Fit Patches each show one Detail row, and none
    /// of Points, Details or Control points (controls audit 2026-12-10).
    #[test]
    fn every_fitter_sets_its_detail_in_one_detail_row() {
        let mut h = crate::scenario::Harness::new();
        let mut obj = String::new();
        let n = 10;
        for j in 0..=n {
            for i in 0..=n {
                obj += &format!("v {} {} {}\n", 4 * i, 4 * j, (i * j) % 3);
            }
        }
        let at = |i: usize, j: usize| j * (n + 1) + i + 1;
        for j in 0..n {
            for i in 0..n {
                obj += &format!("f {} {} {}\nf {} {} {}\n", at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j), at(i + 1, j + 1), at(i, j + 1));
            }
        }
        let path = h.dir.join("sheet.obj");
        std::fs::write(&path, obj).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        for id in ["scan.free_form", "scan.wrap_surface", "scan.fit_surface", "scan.fit_patches"] {
            h.app.dialog = None;
            h.frames(1);
            h.app.start(id);
            h.frames(3);
            assert!(h.widget("Detail").is_some(), "{id}: a Detail row");
            for old in ["Points", "Details", "Control points", "Control Points"] {
                assert!(h.widget(old).is_none(), "{id}: no {old} row");
            }
        }
    }
}
