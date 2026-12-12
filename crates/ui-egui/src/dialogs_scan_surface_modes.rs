//! The FREEFORM panel's surface tools as two entries, not four (the user's choice, 2026-12-11,
//! RE-UX `PROPOSAL-surface-tools-4-to-3.md`). Reverse-engineering apps fit a surface to a region one
//! way, with a layout to choose, and shape one by hand another; ours had four doors to the first
//! job. Each mode keeps its own dialog, command, preview and tests:
//!
//! - **Fit Surface**'s *Layout*: one surface (`scan.fit_surface`), or patches in a grid, in blocks
//!   or as a quad along the part's edge (`scan.fit_patches`, its layouts). A one-surface fit that
//!   refuses offers the patches, which cope with an area that wraps round.
//! - **Free Form**'s *Shape*: four corners clicked (`scan.free_form`), or a tube round an axis
//!   (`scan.wrap_surface`).
//!
//! Changing the mode reopens the dialog on the other command in its place, the point clicked
//! carried across. The four commands, their parameters and what they save are as they were.

use std::cell::Cell;

use crate::SolveApp;
use crate::dialogs::Kind;
use crate::ui_kit::{self, choice_row};

thread_local! {
    /// A mode change asked for in this frame's rows: the command to reopen on and its layout.
    static SWITCH: Cell<Option<(&'static str, usize)>> = const { Cell::new(None) };
}

fn tr(id: &'static str) -> &'static str {
    solidcraft_ui_text::tr(id)
}

/// Fit Surface's Layout: 0 one surface (Fit Surface), 1 to 3 Fit Patches' layouts (grid, blocks,
/// quad) one up. `current` is the dialog's own; a change to the other tool's is a switch.
pub(crate) fn fit_layout_row(ui: &mut egui::Ui, current: usize) -> usize {
    let labels = [tr("ui.surface_layout_one"), tr("ui.scan_patches_grid"), tr("ui.scan_patches_blocks"), tr("ui.scan_patches_quads")];
    let mut picked = current.min(labels.len() - 1);
    choice_row(ui, tr("ui.surface_layout"), "surface_layout", &mut picked, &labels);
    match (current, picked) {
        (0, p) if p > 0 => SWITCH.with(|s| s.set(Some(("scan.fit_patches", p - 1)))),
        (c, 0) if c > 0 => SWITCH.with(|s| s.set(Some(("scan.fit_surface", 0)))),
        _ => {}
    }
    picked
}

/// Under a one-surface fit that was refused: the patches, which fit an area that wraps round.
pub(crate) fn offer_patches(ui: &mut egui::Ui) {
    if ui_kit::row(ui, "", |ui| ui_kit::button(ui, tr("ui.surface_try_patches"), ui_kit::Button::Normal)).clicked() {
        SWITCH.with(|s| s.set(Some(("scan.fit_patches", 1))));
    }
}

/// Free Form's Shape: 0 four corners (New Free Form), 1 a tube (Wrap Surface).
pub(crate) fn shape_row(ui: &mut egui::Ui, current: usize) {
    let labels = [tr("ui.surface_shape_corners"), tr("ui.surface_shape_tube")];
    let mut picked = current.min(1);
    choice_row(ui, tr("ui.surface_shape"), "surface_shape", &mut picked, &labels);
    if picked != current {
        SWITCH.with(|s| s.set(Some((if picked == 1 { "scan.wrap_surface" } else { "scan.free_form" }, 0))));
    }
}

/// The command whose name and icon a surface dialog's header shows: the entry it is a mode of, so
/// the dialog reads as one whichever mode it is in (Fit Patches' and Wrap Surface's as Fit Surface
/// and Free Form). Others as they are.
pub(crate) fn header_command(command: &'static str) -> &'static str {
    match command {
        "scan.fit_patches" => "scan.fit_surface",
        "scan.wrap_surface" => "scan.free_form",
        other => other,
    }
}

/// What a change of mode carries to the other mode's values: the area (its way and radius, as
/// [`crate::scan_area`] has them) and the tolerance changed in the dialog.
struct Carried {
    area: Option<(usize, f64)>,
    tolerance: Option<f64>,
}

fn carried(kind: &Kind) -> Carried {
    use crate::dialogs_scan_surface::{AREA_FACE, AREA_ROUND, AREA_SELECTED};
    use crate::scan_area::{GROW, ROUND, SELECTED};
    match kind {
        Kind::ScanFitSurface(k) => {
            let way = match k.area {
                AREA_ROUND => ROUND,
                AREA_FACE => GROW,
                AREA_SELECTED => SELECTED,
                _ => ROUND,
            };
            Carried { area: Some((way, k.radius)), tolerance: Some(k.tolerance) }
        }
        Kind::ScanFitPatches(k) => Carried { area: Some((k.area.way, k.area.radius)), tolerance: Some(k.tolerance) },
        Kind::ScanWrapSurface(k) => Carried { area: Some((k.area.way, k.area.radius)), tolerance: None },
        _ => Carried { area: None, tolerance: None },
    }
}

fn carry(kind: &mut Kind, c: &Carried) {
    use crate::dialogs_scan_surface::{AREA_FACE, AREA_ROUND, AREA_SELECTED};
    use crate::scan_area::{GROW, PIECE, ROUND, SELECTED};
    let radius_ok = |r: f64| r.is_finite() && r > 0.0;
    match kind {
        Kind::ScanFitSurface(k) => {
            if let Some((way, radius)) = c.area {
                k.area = match way {
                    SELECTED => AREA_SELECTED,
                    GROW | PIECE => AREA_FACE,
                    _ => AREA_ROUND,
                };
                if radius_ok(radius) {
                    k.radius = radius;
                }
            }
            if let Some(t) = c.tolerance {
                k.tolerance = t;
            }
        }
        Kind::ScanFitPatches(k) => {
            if let Some((way, radius)) = c.area {
                k.area.way = way;
                if radius_ok(radius) {
                    k.area.radius = radius;
                }
            }
            if let Some(t) = c.tolerance {
                k.tolerance = t;
            }
        }
        Kind::ScanWrapSurface(k) => {
            if let Some((way, radius)) = c.area.filter(|(way, _)| *way == ROUND || *way == SELECTED) {
                k.area.way = way;
                if radius_ok(radius) {
                    k.area.radius = radius;
                }
            }
        }
        _ => {}
    }
}

/// Reopen the dialog on the mode asked for, the point clicked, the area and the tolerance carried
/// across: one dialog to the user, its mode changed.
pub(crate) fn tick(app: &mut SolveApp) {
    let Some((command, layout)) = SWITCH.with(Cell::take) else { return };
    let picked = app.dialog.as_ref().and_then(|d| d.inputs.first()).map(|i| i.items.clone()).unwrap_or_default();
    let kept = app.dialog.as_ref().map(|d| carried(&d.kind));
    crate::dialogs::cancel(app);
    app.start(command);
    let Some(d) = app.dialog.as_mut() else { return };
    if let Kind::ScanFitPatches(k) = &mut d.kind {
        k.layout = layout;
    }
    if let Some(c) = &kept {
        carry(&mut d.kind, c);
    }
    if let Some(input) = d.inputs.first_mut().filter(|i| i.items.is_empty()) {
        input.items = picked;
    }
}

#[cfg(test)]
mod tests {
    use crate::dialogs::Kind;

    /// Fit Surface's Layout reopens it as Fit Patches on the layout chosen and back, and Free
    /// Form's Shape as Wrap Surface and back: two entries for the four tools.
    #[test]
    fn the_layout_and_shape_rows_reopen_the_dialog_on_the_mode_chosen() {
        let mut h = crate::scenario::Harness::new();
        h.app.start("scan.fit_surface");
        assert!(matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanFitSurface(_))));
        if let Some(Kind::ScanFitSurface(k)) = h.app.dialog.as_mut().map(|d| &mut d.kind) {
            k.radius = 7.5;
            k.tolerance = 0.3;
        }
        super::SWITCH.with(|s| s.set(Some(("scan.fit_patches", 2))));
        super::tick(&mut h.app);
        assert!(
            matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanFitPatches(k)) if k.layout == 2 && k.area.radius == 7.5 && k.tolerance == 0.3),
            "patches, as a quad, the radius and tolerance carried"
        );
        assert_eq!(h.app.dialog.as_ref().and_then(|d| d.command()).map(super::header_command), Some("scan.fit_surface"), "titled Fit Surface");
        super::SWITCH.with(|s| s.set(Some(("scan.fit_surface", 0))));
        super::tick(&mut h.app);
        assert!(matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanFitSurface(_))), "back to one surface");
        crate::dialogs::cancel(&mut h.app);

        h.app.start("scan.free_form");
        super::SWITCH.with(|s| s.set(Some(("scan.wrap_surface", 0))));
        super::tick(&mut h.app);
        assert!(matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanWrapSurface(_))), "a tube");
        super::SWITCH.with(|s| s.set(Some(("scan.free_form", 0))));
        super::tick(&mut h.app);
        assert!(matches!(h.app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanFreeForm(_))), "four corners");

        // Off the ribbon, the two modes are still found by name in command search.
        for id in ["scan.fit_patches", "scan.wrap_surface"] {
            let spec = solidcraft_engine_app::find_command(id).expect("a command");
            assert!(crate::shortcut_box::listed(&h.app, spec), "{id} in command search");
        }
    }
}
