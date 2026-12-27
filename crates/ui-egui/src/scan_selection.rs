//! What is selected on a scan (`scan.select`) in the viewport: the selected triangles painted in
//! the selection colour, on the scan itself, through the point-cloud path Find All's colouring
//! takes. A selection of more than [`PAINT_MOST`] triangles is drawn as its points' dots instead,
//! so it stays interactive. (Dots alone, on a bumpy scan, read as fuzz above it: the brush looked
//! as if it did nothing to the scan.)

use std::cell::RefCell;
use std::sync::Arc;

use solidcraft_engine::cmd::scan::select::{self, ScanSelected};
use solidcraft_viewport_gpu::view::{CloudStyle, ColorMode, GpuCloud};

use crate::scan_dots::{Dot, cloud_dot};

use crate::SolveApp;

/// The selection's id among the clouds the viewport draws.
const CLOUD_ID: u128 = crate::scan_overlay::Overlay::Selection.id();

/// A dot's size on screen, in pixels.
const DOT_PIXELS: f32 = 3.0;

/// The most selected triangles painted; past it, their points are dots.
const PAINT_MOST: usize = 1_000_000;

thread_local! {
    /// The dots last built: for which selection and colour, their version, and the records.
    #[allow(clippy::type_complexity)]
    static BUILT: RefCell<Option<(Arc<ScanSelected>, [u8; 3], u64, (Arc<Vec<u8>>, Arc<Vec<u8>>))>> = const { RefCell::new(None) };
    static VERSION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// What is selected on a scan as it is now.
pub(crate) fn current(app: &SolveApp) -> Option<Arc<ScanSelected>> {
    select::selected(&app.session)
}

/// Nothing selected on any scan any more (Esc with nothing else open).
pub(crate) fn clear(app: &mut SolveApp) {
    let Some(k) = app.session.scan_selection.clone() else { return };
    if app.run("scan.select", serde_json::json!({"body": k.scan, "none": true})).is_err() {
        // A scan gone or changed: its selection is of nothing now.
        app.session.scan_selection = None;
    }
}

/// The status line this module last showed.
#[derive(Clone, Copy)]
struct Shown {
    /// The selection it was for ([`ScanSelected::stamp`]).
    stamp: u64,
    /// Its status time, which tells it from another message.
    at: f64,
    /// It was on the status line last frame.
    showing: bool,
    /// The person closed it: not shown again for that selection.
    closed: bool,
}

thread_local! {
    static SHOWN: std::cell::Cell<Option<Shown>> = const { std::cell::Cell::new(None) };
}

/// The status line's text for what is selected on a scan.
pub(crate) fn status_text(selected: &ScanSelected) -> String {
    tr!("ui.scan_selection_status", count = &selected.count.to_string(), scan = &crate::i18n::tr_name(&selected.scan)).to_string()
}

/// Each frame: while triangles are selected on a scan and no dialog or tool is out (Select on
/// Scan shows its own count), the status line says so and that Esc clears it; it goes with the
/// selection. Another message takes its place and gives it back when it goes; closed by the
/// person, it stays closed for that selection.
pub(crate) fn status_tick(app: &mut SolveApp) {
    let selected = current(app).filter(|k| k.count > 0);
    let shown = SHOWN.with(std::cell::Cell::get);
    let ours = shown.is_some_and(|sh| app.status.as_ref().is_some_and(|(_, t, _)| *t == sh.at));
    let Some(selected) = selected else {
        if ours {
            app.status = None;
        }
        SHOWN.with(|s| s.set(None));
        return;
    };
    if let Some(mut sh) = shown.filter(|sh| sh.stamp == selected.stamp) {
        if ours || sh.closed {
            sh.showing = ours;
            SHOWN.with(|s| s.set(Some(sh)));
            return;
        }
        // Gone from one frame to the next with nothing in its place: the person closed it.
        sh.closed = sh.showing && app.status.is_none();
        sh.showing = false;
        SHOWN.with(|s| s.set(Some(sh)));
        if sh.closed {
            return;
        }
    }
    // A message of its own for an older selection is replaced; any other waits its turn.
    if (app.status.is_some() && !ours) || app.dialog.is_some() || app.tool.is_some() {
        return;
    }
    app.set_localized_status_sticky(status_text(&selected));
    let at = app.status.as_ref().map_or(0.0, |(_, t, _)| *t);
    SHOWN.with(|s| s.set(Some(Shown { stamp: selected.stamp, at, showing: true, closed: false })));
}

fn colour() -> [u8; 3] {
    let c = solidcraft_theme::Tokens::get().sel_face;
    [c.r(), c.g(), c.b()]
}

/// The selection as a cloud for the GPU viewport, or nothing when nothing is selected.
pub(crate) fn gpu_cloud(app: &SolveApp) -> Option<GpuCloud> {
    let selected = current(app)?;
    let rgb = colour();
    let (version, (dots, triangles)) = BUILT.with(|b| {
        let mut b = b.borrow_mut();
        if let Some((k, c, version, dots)) = b.as_ref()
            && Arc::ptr_eq(k, &selected)
            && *c == rgb
        {
            return Some((*version, dots.clone()));
        }
        let dots = records(app, &selected, rgb)?;
        let version = VERSION.with(|v| {
            v.set(v.get() + 1);
            v.get()
        });
        *b = Some((selected.clone(), rgb, version, dots.clone()));
        Some((version, dots))
    })?;
    Some(GpuCloud {
        id: CLOUD_ID,
        version,
        dots,
        segments: crate::scan_dots::none(),
        triangles,
        style: CloudStyle { mode: ColorMode::Own, range: [0.0, 1.0], filters: Default::default(), point_size: DOT_PIXELS },
    })
}

/// The selected triangles painted (dots: none), or past [`PAINT_MOST`] one dot per point of them
/// (triangles: none).
fn records(app: &SolveApp, selected: &ScanSelected, rgb: [u8; 3]) -> Option<(Arc<Vec<u8>>, Arc<Vec<u8>>)> {
    let state = app.session.model.state();
    // Where the scan shows (in a placed component, moved with it), as the view draws it.
    state.body(&selected.scan)?;
    let shown = solidcraft_engine::cmd::scan::shown_mesh(&app.session, &selected.scan)?;
    let (positions, triangles) = (shown.positions.as_slice(), shown.triangles.as_slice());
    if selected.count <= PAINT_MOST {
        // Lifted corner by corner and lit by the scan's way out (`PaintLifts`): triangle by
        // triangle, a fine noisy scan showed through cracks in a selection, white specks all over
        // the holes plate's top.
        let lifts = crate::scan_dots::PaintLifts::of(positions, triangles);
        let mut out = Vec::with_capacity(selected.count.saturating_mul(crate::scan_dots::DOT_SIZE));
        for (tri, _) in triangles.iter().zip(selected.selected.iter()).filter(|(_, s)| **s) {
            lifts.paint(&mut out, positions, *tri, 1.0, rgb);
        }
        return Some((crate::scan_dots::none(), Arc::new(out)));
    }
    let mut on = vec![false; positions.len()];
    for (tri, _) in triangles.iter().zip(selected.selected.iter()).filter(|(_, s)| **s) {
        for &v in tri {
            if let Some(slot) = on.get_mut(v as usize) {
                *slot = true;
            }
        }
    }
    let mut out = Vec::with_capacity(selected.count.saturating_mul(crate::scan_dots::DOT_SIZE));
    for (p, _) in positions.iter().zip(&on).filter(|(_, o)| **o) {
        cloud_dot(&mut out, &Dot { at: [p.x as f32, p.y as f32, p.z as f32], value: 1.0, rgb });
    }
    Some((Arc::new(out), crate::scan_dots::none()))
}
