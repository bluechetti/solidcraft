//! Which panel draws a scan tool's rows. A panel ported to the shared tool form
//! ([`crate::tool_form`]) shows its fields in any host; the others still draw with the kit directly,
//! so the desktop host alone has them ([`ToolBody::scan_rows`]) and any other host shows none. What
//! they draw directly is counted in `test_data/tool-panel-layouts.txt`, which only shrinks: porting a
//! panel moves its arm from [`desktop`] to [`rows`] and drops its lines there.

use crate::SolveApp;
use crate::dialogs::Kind;
use crate::dialogs::tool_body::ToolBody;
use crate::selection::SelInput;

/// The rows of the scan tool `kind`; nothing for any other kind. `preview` is the dialog's own
/// Preview switch.
pub(crate) fn rows(app: &mut SolveApp, host: &mut impl ToolBody, kind: &mut Kind, inputs: &[SelInput], preview: &mut bool) -> bool {
    match kind {
        Kind::ScanCurve(k) => crate::dialogs_scan_curve::rows(app, host, k),
        Kind::ScanSection(k) => crate::dialogs_scan_section::rows(app, host, k),
        _ => host.scan_rows(app, kind, inputs, preview),
    }
}

/// The rows of the scan tools not ported yet, drawn by the desktop host.
pub(crate) fn desktop(app: &mut SolveApp, ui: &mut egui::Ui, kind: &mut Kind, inputs: &[SelInput], preview: &mut bool) -> bool {
    match kind {
        Kind::ScanBase(k) => crate::dialogs_scan::rows(app, ui, k, inputs),
        Kind::ScanSymmetry(k) => crate::dialogs_scan::symmetry_rows(app, ui, k, inputs),
        Kind::ScanEditSurface(k) => crate::dialogs_scan_surface::rows(app, ui, k),
        Kind::ScanFitSurface(k) => crate::dialogs_scan_surface::fit_rows(app, ui, k, inputs),
        Kind::ScanFreeForm(k) => crate::dialogs_scan_free_form::rows(app, ui, k),
        Kind::ScanWrapSurface(k) => crate::dialogs_scan_free_form::wrap_rows(app, ui, k, inputs),
        Kind::ScanMergeSurfaces(k) => crate::dialogs_scan_free_form::merge_rows(app, ui, k, inputs),
        Kind::ScanSliceSurface(k) => crate::dialogs_scan_slice::rows(app, ui, k, inputs),
        Kind::ScanSplit(k) => crate::dialogs_scan_split::rows(app, ui, k, inputs),
        Kind::ScanAlignPairs(k) => crate::dialogs_scan_align_passes::rows(app, ui, k, inputs),
        Kind::ScanAlignDatum(k) => crate::dialogs_scan_align_passes::datum_rows(app, ui, k, inputs),
        Kind::ScanFillet(k) => crate::dialogs_scan_fillet::rows(app, ui, k, inputs, preview),
        Kind::ScanFlatten(k) => crate::dialogs_scan_flatten::rows(app, ui, k, inputs),
        Kind::ScanFlatTemplate(k) => crate::dialogs_scan_template::rows(app, ui, k, inputs),
        Kind::ScanFitPatches(k) => crate::dialogs_scan_patches::rows(app, ui, k, inputs),
        Kind::ScanFloating(k) => crate::dialogs_scan_clean::rows(app, ui, k, inputs),
        Kind::ScanHoles(k) => crate::dialogs_scan_clean::holes_rows(app, ui, k),
        Kind::ScanFit(k) => crate::dialogs_scan_fit::rows(app, ui, k, inputs),
        Kind::ScanCleanUp(k) => crate::dialogs_scan_clean::clean_up_rows(app, ui, k),
        Kind::ScanReduce(k) => crate::dialogs_scan_clean::reduce_rows(app, ui, k, inputs),
        Kind::ScanSections(k) => crate::dialogs_scan_sections::rows(app, ui, k),
        Kind::ScanDenoise(k) => crate::dialogs_scan_denoise::rows(app, ui, k, inputs),
        Kind::ScanTogether(k) => crate::dialogs_scan_together::rows(app, ui, k, inputs),
        Kind::ScanSelect(k) => crate::dialogs_scan_select::rows(app, ui, k, preview),
        Kind::ScanEdgeCurve(k) => crate::dialogs_scan_edge::rows(app, ui, k),
        Kind::ScanReconstruct(k) => crate::dialogs_scan_reconstruct::rows(app, ui, k),
        Kind::ScanSurvey(k) => crate::dialogs_scan_survey::rows(app, ui, k),
        Kind::ScanVerdict(k) => crate::dialogs_scan_verdict::rows(app, ui, k),
        Kind::ScanAlignChoose(k) => crate::dialogs_scan_align_passes::choose_rows(app, ui, k),
        Kind::ScanTurn(k) => crate::dialogs_scan_turn::rows(app, ui, k),
        Kind::ScanRun(k) => crate::dialogs_scan_run::rows(app, ui, k, inputs, preview),
        _ => false,
    }
}
