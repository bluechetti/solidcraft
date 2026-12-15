//! The scan tools' part of the viewport: their overlay clouds, their ticks and what they draw
//! over the view, each in the order `show_view` ran them. Kept apart so that a scan tool added
//! means an edit here, not in upstream's `viewport.rs`, and upstream's changes there merge.

use crate::SolveApp;
use crate::viewport::Proj;
use solidcraft_viewport_gpu::view::GpuCloud;

/// Every scan overlay cloud, in the order they paint: the first drawn wins where nothing nearer
/// is yet.
pub(crate) fn clouds(app: &SolveApp) -> impl Iterator<Item = GpuCloud> {
    std::iter::empty()
        // The selection first: painted colourings are drawn where nothing nearer is yet,
        // so of two on the same triangles the first wins (after Find All, which Select's
        // Shape tool needs, its colours hid the selection).
        // A Region click's region, lit before the click: over the selection, as it is what
        // the click changes.
        .chain(crate::dialogs_scan_select::gpu_hover(app))
        .chain(crate::scan_selection::gpu_cloud(app))
        .chain(crate::dialogs_scan_run::gpu_preview(app))
        .chain(crate::scan_deviation::gpu_cloud(app))
        .chain(crate::scan_unseen::gpu_cloud(app))
        .chain(crate::scan_shapes::gpu_cloud(app))
        .chain(crate::dialogs_scan::gpu_marks(app))
        .chain(crate::dialogs_scan::gpu_mismatch(app))
        .chain(crate::dialogs_scan::gpu_fill(app))
        .chain(crate::dialogs_scan_clean::gpu_marks(app))
        .chain(crate::dialogs_scan_clean::gpu_area_marks(app))
        .chain(crate::dialogs_scan_fit::gpu_marks(app))
        .chain(crate::dialogs_scan_split::gpu_marks(app))
        .chain(crate::dialogs_scan_flatten::gpu_marks(app))
        .chain(crate::dialogs_scan_surface::gpu_fit_marks(app))
        .chain(crate::dialogs_scan_surface::gpu_shade(app))
        .chain(crate::dialogs_scan_free_form::gpu_shade(app))
        .chain(crate::dialogs_scan_patches::gpu_shade(app))
        .chain(crate::dialogs_scan_template::gpu_shade(app))
        // Last: what a map or a tool paints wins on the triangles both paint.
        .chain(crate::scan_regions::gpu_cloud(app))
}

/// The scan tools' work each frame: a next step's button opening its tool, the view framed on
/// an item.
pub(crate) fn tick(app: &mut SolveApp) {
    // Flat Template's straight panel: the view framed on the item being looked at.
    crate::dialogs_scan_template::tick(app);
    // Scan Health: a next step's button opens that tool.
    crate::dialogs_scan_survey::tick(app);
    crate::dialogs::discard_tick(app);
    crate::dialogs_scan_verdict::tick(app);
    // Align: a way chosen opens its tool.
    crate::dialogs_scan_align_passes::tick(app);
    // Turn Scan: opened after a placing tool started here, and its buttons' turns.
    crate::dialogs_scan_turn::tick(app);
    // What is selected on a scan, on the status line while it scopes the scan tools.
    crate::scan_selection::status_tick(app);
    crate::dialogs_scan_surface_modes::tick(app);
}

/// What the scan tools draw over the view while one is open.
pub(crate) fn draw_tools(app: &mut SolveApp, ui: &mut egui::Ui, painter: &egui::Painter, proj: &Proj, hover: Option<egui::Pos2>) {
    crate::dialogs_scan::draw(app, painter, proj);
    crate::dialogs_scan_fit::draw(app, painter, proj);
    crate::dialogs_scan_surface::draw(app, painter, proj);
    crate::dialogs_surface_check::draw(app, painter, proj);
    crate::dialogs_scan_curve::draw(app, painter, proj);
    crate::scan_snap::draw(painter, proj);
    crate::dialogs_scan_free_form::draw(app, painter, proj);
    crate::dialogs_scan_slice::draw(app, painter, proj);
    crate::dialogs_scan_slice::handle(app, ui, painter, proj);
    crate::dialogs_scan_split::draw(app, painter, proj);
    crate::dialogs_scan_split::handle(app, ui, painter, proj);
    crate::dialogs_scan_align_passes::draw(app, painter, proj);
    crate::dialogs_scan_align_passes::draw_datum(app, painter, proj);
    crate::dialogs_scan_run::draw(app, painter, proj);
    crate::dialogs_scan_flatten::draw(app, painter, proj);
    crate::dialogs_scan_template::draw(app, painter, proj);
    crate::dialogs_scan_patches::draw(app, painter, proj);
    crate::dialogs_scan_clean::draw(app, painter, proj);
    crate::dialogs_scan_section::draw(app, painter, proj);
    crate::dialogs_scan_sections::draw(app, painter, proj);
    crate::dialogs_scan_select::draw(app, painter, proj, hover);
    crate::dialogs_scan_edge::draw(app, painter, proj);
}

/// The scan maps and marks drawn over the view (deviation, regions, sections, holes, markers).
pub(crate) fn draw_maps(app: &mut SolveApp, painter: &egui::Painter, proj: &Proj) {
    crate::scan_deviation::draw(app, painter, proj);
    crate::scan_regions::draw(app, painter, proj);
    crate::section_scan::draw(app, painter, proj);
    crate::hole_table::draw(app, painter, proj);
    crate::scan_markers::draw(app, painter, proj);
    crate::scan_radius::draw(app, painter, proj);
    crate::scan_line::draw(app, painter, proj);
    crate::inspection_plan::draw(app, painter, proj);
}
