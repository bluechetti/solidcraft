//! Unseen Surface (`scan.unseen`) in the view: the button paints the triangles of the scan its
//! scanner never saw (filled, mirrored, made from sparse points) in the theme's unseen colour
//! (apart from every colour of Scan Deviation's scale), names it in the view's corner key as every
//! scan colouring is named there, and says how much of the scan they are; pressing it again takes
//! the paint away. It follows the scan: a step edited or the scan moved, it is read again.

use std::cell::RefCell;
use std::sync::{Arc, Weak};

use solidcraft_viewport_gpu::view::{CloudStyle, ColorMode, GpuCloud};

use crate::SolveApp;

/// The paint's id among the clouds the viewport draws.
const CLOUD_ID: u128 = crate::scan_overlay::Overlay::Unseen.id();

#[derive(Clone)]
struct Shown {
    body: String,
    /// The scan as it shows when it was read: read again when it is another.
    mesh: Weak<solidcraft_engine::geom::Mesh>,
    triangles: Arc<Vec<u8>>,
    version: u64,
}

thread_local! {
    static STATE: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static VERSION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Whether the paint is shown (the button shows pressed).
pub(crate) fn shown(_app: &SolveApp) -> bool {
    STATE.with(|s| s.borrow().is_some())
}

/// The button: paints the scan's unseen surface, or takes the paint away. False: the button runs
/// nothing more.
pub(crate) fn toggle(app: &mut SolveApp) -> bool {
    if shown(app) {
        STATE.with(|s| *s.borrow_mut() = None);
        return false;
    }
    match solidcraft_engine::cmd::scan::mesh_body_name(&app.session, None, "scan.unseen") {
        Ok(body) => {
            let (shown, message) = read(app, &body);
            STATE.with(|s| *s.borrow_mut() = shown);
            app.set_status(message, false);
        }
        Err(e) => app.set_status(e.to_string(), true),
    }
    false
}

/// The scan `body` read and painted, and what to say of it.
fn read(app: &SolveApp, body: &str) -> (Option<Shown>, String) {
    let s = &app.session;
    let Some(mesh) = solidcraft_engine::cmd::scan::shown_mesh(s, body) else {
        return (None, solidcraft_ui_text::format("ui.scan_unseen_none", &[("scan", body)]));
    };
    let read = solidcraft_engine::cmd::scan::unseen::unseen_of(s, body).ok();
    // Reshaped since its clean steps (scaled, say): what the scanner saw cannot be told, which is
    // not the same as none of it unseen (scan audit, rank 23).
    if matches!(read, Some((solidcraft_engine::cmd::scan::unseen::Source::Changed, _))) {
        return (None, solidcraft_ui_text::format("ui.scan_unseen_unknown", &[("scan", body)]));
    }
    let found = read.and_then(|(_, u)| u).filter(|u| u.area > 0.0);
    let Some(found) = found else { return (None, solidcraft_ui_text::format("ui.scan_unseen_none", &[("scan", body)])) };
    let rgb = colour();
    let lifts = crate::scan_dots::PaintLifts::of(&mesh.positions, &mesh.triangles);
    let mut out = Vec::new();
    let unseen = mesh.triangles.iter().zip(&found.flags).filter(|(_, f)| **f).map(|(tri, _)| *tri);
    for tri in unseen.take(crate::scan_dots::PAINT_MOST) {
        lifts.paint(&mut out, &mesh.positions, tri, 0.0, rgb);
    }
    let version = VERSION.with(|v| {
        v.set(v.get() + 1);
        v.get()
    });
    let message = solidcraft_ui_text::format(
        "ui.scan_unseen_found",
        &[("share", &format!("{:.1}", 100.0 * found.share())), ("area", &crate::prefs::show_mm(app, found.area, 0)), ("scan", body)],
    );
    (Some(Shown { body: body.to_owned(), mesh: Arc::downgrade(&mesh), triangles: Arc::new(out), version }), message)
}

/// The paint's colour, the theme's: the warning colour it had was close to Scan Deviation's orange
/// above the tolerance (controls audit 2026-12-10).
fn colour() -> [u8; 3] {
    solidcraft_theme::Tokens::get().analysis.unseen.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The paint's row in the view's corner key, while it is shown.
pub(crate) fn legend_row(app: &SolveApp) -> Option<(egui::Color32, String, bool)> {
    shown(app).then(|| (crate::theme::model_color(colour()), solidcraft_ui_text::tr("ui.scan_unseen_legend").to_owned(), false))
}

/// The paint, for the GPU viewport: read again when the scan it was read on is no longer the one
/// shown.
pub(crate) fn gpu_cloud(app: &SolveApp) -> Option<GpuCloud> {
    let shown = STATE.with(|s| s.borrow().clone())?;
    let current = solidcraft_engine::cmd::scan::shown_mesh(&app.session, &shown.body);
    let shown = match current {
        Some(m) if shown.mesh.upgrade().is_some_and(|k| Arc::ptr_eq(&k, &m)) => shown,
        Some(_) => {
            let (again, _) = read(app, &shown.body);
            STATE.with(|s| *s.borrow_mut() = again.clone());
            again?
        }
        None => {
            STATE.with(|s| *s.borrow_mut() = None);
            return None;
        }
    };
    Some(GpuCloud {
        id: CLOUD_ID,
        version: shown.version,
        dots: crate::scan_dots::none(),
        segments: crate::scan_dots::none(),
        triangles: shown.triangles,
        style: CloudStyle { mode: ColorMode::Own, range: [0.0, 1.0], filters: Default::default(), point_size: 3.0 },
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A 12 × 12 sheet with a 4 × 4 hole in it, inserted as a scan.
    fn holed_sheet(h: &mut crate::scenario::Harness) {
        let path = h.dir.join("holed.obj");
        let mut obj = String::new();
        let n = 12;
        for j in 0..=n {
            for i in 0..=n {
                obj += &format!("v {i} {j} 0\n");
            }
        }
        let at = |i: usize, j: usize| j * (n + 1) + i + 1;
        for j in 0..n {
            for i in 0..n {
                if (4..8).contains(&i) && (4..8).contains(&j) {
                    continue;
                }
                obj += &format!("f {} {} {}\nf {} {} {}\n", at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j), at(i + 1, j + 1), at(i, j + 1));
            }
        }
        std::fs::write(&path, obj).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
    }

    /// A sheet with a hole filled: the button paints the patch and says so; again, it takes it away.
    #[test]
    fn the_button_paints_a_filled_hole_and_takes_it_away() {
        let mut h = crate::scenario::Harness::new();
        holed_sheet(&mut h);
        h.app.start("scan.unseen");
        assert!(!shown(&h.app), "as scanned: nothing to paint");
        h.app.run("scan.fill_holes", json!({})).unwrap();
        h.app.start("scan.unseen");
        assert!(shown(&h.app) && crate::toolbar::shows_pressed(&h.app, "scan.unseen"));
        let cloud = gpu_cloud(&h.app).expect("the patch painted");
        assert!(!cloud.triangles.is_empty());
        h.app.start("scan.unseen");
        assert!(!shown(&h.app) && gpu_cloud(&h.app).is_none(), "pressed again, the paint goes");
        // Scaled after the fill: what the scanner saw cannot be told. That is said, not "nothing
        // of it is unseen" (scan audit, rank 23).
        let scan = h.app.session.model.state().bodies.iter().find(|b| b.body.is_mesh()).unwrap().name.clone();
        h.app.run("solid.scale", json!({"bodies": [scan], "factor": 1.5, "origin": [6, 6, 0]})).unwrap();
        h.app.start("scan.unseen");
        assert!(!shown(&h.app), "nothing painted");
        let said = h.app.status.as_ref().map(|s| s.0.clone()).unwrap_or_default();
        assert!(said.contains("Cannot tell"), "{said}");
    }

    /// The paint is named in the view's corner key, where every scan colouring is (controls audit
    /// 2026-12-10: it had no key), in the theme's unseen colour: not the warning colour it had,
    /// close to Scan Deviation's orange above the tolerance, and none of the scale's colours.
    #[test]
    fn the_paint_is_named_in_the_corner_key_in_a_colour_of_its_own() {
        let mut h = crate::scenario::Harness::new();
        holed_sheet(&mut h);
        h.app.run("scan.fill_holes", json!({})).unwrap();
        assert!(crate::viewport::analysis_legend_data(&h.app).is_none(), "nothing shown, no key");
        h.app.start("scan.unseen");
        assert!(shown(&h.app));
        let (title, _, rows) = crate::viewport::analysis_legend_data(&h.app).expect("the corner key");
        assert_eq!(title, solidcraft_ui_text::tr_label("cmd.scan_unseen"));
        assert!(rows.iter().any(|(c, _, _)| *c == crate::theme::model_color(colour())), "its colour named: {rows:?}");
        let warning = solidcraft_theme::Tokens::get().warning;
        assert_ne!(colour(), [warning.r(), warning.g(), warning.b()], "not the warning colour");
        assert!(!crate::scan_deviation::colours().contains(&colour()), "none of the deviation scale's colours");
        h.app.start("scan.unseen");
        assert!(crate::viewport::analysis_legend_data(&h.app).is_none(), "the key goes with the paint");
    }
}
