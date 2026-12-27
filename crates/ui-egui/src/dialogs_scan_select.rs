//! Select on Scan (`scan.select`): choosing part of a scan for the tools that work on part of one.
//! The tools: Brush (drag over the scan; each place takes what is within the radius, across the
//! scan), Polygon (click its corners round what is seen, then Apply or click the first again),
//! Lasso (drag round what is seen), Region (click: the smooth region there, to the creases), Shape
//! (click: the shape Find All found there) and Inside Curve (click a closed 3D curve drawn on the
//! scan: what is inside it, not reaching the far side). Each adds to, takes from or replaces what is
//! selected, as Selection says. All, None, Invert, Grow and Shrink change it at once. Keep puts it
//! in the design by a name, to open again from the list; each kept one can be deleted. What is
//! selected shows on the scan in the selection colour; it is a view, not an undo step.

use cad_geom::det::DetMath as _;
use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_engine::cmd::scan::curve as engine_curve;
use solidcraft_engine::cmd::scan::select as engine_select;
use solidcraft_engine::doc::ids::ObjectId;
use solidcraft_engine::geom::prelude::*;

use crate::SolveApp;
use crate::dialogs::{Kind, check, form_row};
use crate::ui_kit::{self, choice_row};

/// The tools, in the order the dialog offers them.
const TOOLS: [&str; 6] = [
    "ui.scan_select_brush",
    "ui.scan_select_polygon",
    "ui.scan_select_lasso",
    "ui.scan_select_region",
    "ui.scan_select_shape",
    "ui.scan_select_inside",
];
const BRUSH: usize = 0;
const POLYGON: usize = 1;
const LASSO: usize = 2;
const REGION: usize = 3;
const SHAPE: usize = 4;
const INSIDE: usize = 5;
/// The tools that work on a point cloud's points, in the order its dialog offers them (Shape
/// needs Find All's shapes, which a cloud has none of).
const CLOUD_TOOLS: [usize; 5] = [BRUSH, POLYGON, LASSO, REGION, INSIDE];

/// What the tools do to what is selected.
const MODES: [&str; 3] = ["ui.scan_select_replace", "ui.scan_select_add", "ui.scan_select_remove"];

/// The places of a brush stroke sent at once while it is drawn.
const STROKE_CHUNK: usize = 6;

/// How near the first corner a click must be to close the polygon, in pixels.
const CLOSE: f32 = 10.0;

impl ScanSelect {
    /// What the dialog's own clicks have placed and not yet applied: the polygon's corners.
    pub(crate) fn placed(&self) -> String {
        format!("{:?}", self.corners)
    }

    /// The stroke being drawn, forgotten (a copy of the values kept for Undo).
    pub(crate) fn forget_stroke(&mut self) {
        self.stroke.clear();
    }

    /// The polygon's corners dropped, not applied yet. Whether there were any.
    pub(crate) fn drop_placed(&mut self) -> bool {
        let any = !self.corners.is_empty();
        self.corners.clear();
        any
    }
}

/// The Select on Scan dialog's values.
#[derive(Clone, Debug)]
pub struct ScanSelect {
    pub tool: usize,
    pub mode: usize,
    /// The brush's radius, in mm (0 until the scan's size gives it one).
    pub radius: f64,
    /// Polygon and Lasso take what is behind the near side too.
    pub through: bool,
    /// Shape: every shape Find All found like the one clicked (holes of its size, faces facing
    /// its way), not that one alone.
    pub like: bool,
    /// How sharply a region may bend between neighbouring triangles, in degrees.
    pub angle: f64,
    /// The name to keep the selection by.
    pub name: String,
    /// The keys held as the pointer acted: the mode they stand for instead of `mode` (Shift adds,
    /// Ctrl and Alt take away), as in every Scan-tab tool.
    keys: Option<usize>,
    /// The polygon's corners or the lasso's points, on the screen.
    corners: Vec<egui::Pos2>,
    /// The brush stroke's places not yet sent, and whether the stroke has sent any.
    stroke: Vec<Vec3>,
    stroked: bool,
    /// With no scan mesh in the design, the point cloud brushed last (its id) and the one the
    /// stroke being drawn is on.
    cloud: Option<ObjectId>,
    stroke_cloud: Option<ObjectId>,
    /// A command asked for by a button, run on the next frame.
    asked: Option<(String, Value)>,
    /// Shape clicked on a scan Find All has not read: what to select once Find All, started for
    /// it, is in.
    after_find_all: Option<Value>,
    /// Region: what a click where the pointer is would take, lit on the scan before the click.
    hovered: Option<Hovered>,
    /// What the last command said, when it was refused.
    error: Option<String>,
}

impl Default for ScanSelect {
    fn default() -> Self {
        ScanSelect {
            tool: BRUSH,
            mode: 0,
            radius: 0.0,
            through: false,
            like: false,
            angle: engine_select::REGION_ANGLE,
            name: String::new(),
            keys: None,
            corners: Vec::new(),
            stroke: Vec::new(),
            stroked: false,
            cloud: None,
            stroke_cloud: None,
            asked: None,
            after_find_all: None,
            hovered: None,
            error: None,
        }
    }
}

pub fn start(_app: &SolveApp, id: &str) -> Option<(Kind, Vec<crate::selection::SelInput>)> {
    (id == "scan.select").then(|| (Kind::ScanSelect(ScanSelect::default()), Vec::new()))
}

fn tr(id: &'static str) -> &'static str {
    solidcraft_ui_text::tr(id)
}

/// The point cloud the dialog selects the points of: only when the design holds no scan mesh to
/// select on. The one brushed last, else one with points selected, else the first shown: its id,
/// name and how many points it has.
fn cloud_target(app: &SolveApp, k: &ScanSelect) -> Option<(ObjectId, String, usize)> {
    if app.session.model.state().bodies.iter().any(|b| b.body.is_mesh()) {
        return None;
    }
    let clouds: Vec<_> = solidcraft_engine::view::shown_point_clouds(&app.session).collect();
    let chosen = k
        .cloud
        .and_then(|id| clouds.iter().find(|c| c.id == id))
        .or_else(|| clouds.iter().find(|c| engine_select::cloud::selected(&app.session, c.id, c.len()).is_some()))
        .or_else(|| clouds.first())?;
    Some((chosen.id, chosen.name.clone(), chosen.len()))
}

/// The point of a cloud under `at` on the screen: its id and place.
fn cloud_at(app: &mut SolveApp, proj: &crate::viewport::Proj, at: egui::Pos2) -> Option<(ObjectId, Vec3)> {
    crate::viewport::pick_cached(app, proj, at).into_iter().find_map(|h| match h {
        crate::viewport::Hit::PointCloudPoint { cloud, point, .. } => Some((cloud, point)),
        _ => None,
    })
}

fn dialog(app: &mut SolveApp) -> Option<&mut ScanSelect> {
    match app.dialog.as_mut().map(|d| &mut d.kind) {
        Some(Kind::ScanSelect(k)) => Some(k),
        _ => None,
    }
}

/// Whether the dialog takes the viewport's clicks and drags on the scan.
pub(crate) fn active(app: &SolveApp) -> bool {
    matches!(app.dialog.as_ref().map(|d| &d.kind), Some(Kind::ScanSelect(_)))
}

fn mode_word(mode: usize) -> &'static str {
    ["replace", "add", "remove"][mode.min(2)]
}

/// The mode a pointer action uses: the one the keys held stand for, else the dialog's.
fn mode_now(k: &ScanSelect) -> &'static str {
    mode_word(k.keys.unwrap_or(k.mode))
}

/// Takes the keys held this frame (call before the clicks and drags are read): Shift adds, Ctrl and
/// Alt take away.
pub(crate) fn keys(app: &mut SolveApp, mods: egui::Modifiers) {
    if let Some(k) = dialog(app) {
        k.keys = crate::scan_how::How::of(mods).select_mode();
    }
}

/// The wheel turned with Ctrl+Shift held over the view: the brush's radius grows or shrinks, and the
/// view does not zoom: the same keys as the Smoothing Brush of Edit Surface. Before the camera reads
/// the wheel.
pub(crate) fn radius_wheel(app: &mut SolveApp, ctx: &egui::Context, rect: egui::Rect) {
    let over = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| rect.contains(p));
    if !over || !app.preferences.edit_surface_brush_keys {
        return;
    }
    let Some(k) = dialog(app).filter(|k| k.tool == BRUSH) else { return };
    let line = ctx.options(|o| o.input_options.line_scroll_speed);
    let (turned, points) = ctx.input(|i| {
        let (mut turned, mut points) = (false, 0.0f32);
        for e in &i.events {
            let egui::Event::MouseWheel { unit, delta, modifiers, phase, .. } = e else { continue };
            if !((modifiers.ctrl || modifiers.command) && modifiers.shift && !modifiers.alt) {
                continue;
            }
            turned = true;
            if *phase == egui::TouchPhase::Move {
                points += match unit {
                    egui::MouseWheelUnit::Point => delta.x + delta.y,
                    egui::MouseWheelUnit::Line => (delta.x + delta.y) * line,
                    egui::MouseWheelUnit::Page => (delta.x + delta.y) * 400.0,
                };
            }
        }
        (turned, points)
    });
    if !turned {
        return;
    }
    if points != 0.0 && points.is_finite() {
        k.radius = (k.radius * f64::from((0.0025 * points).det_exp())).clamp(1e-3, 1e4);
    }
    crate::navigation::claim_wheel(ctx);
}

/// The dialog's rows.
pub fn rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut ScanSelect, preview: &mut bool) -> bool {
    let (units, decimals) = (app.session.doc.units.clone(), app.preferences.length_decimals);
    if let Some((id, _, points)) = cloud_target(app, k) {
        return cloud_rows(app, ui, k, id, points);
    }
    if k.radius <= 0.0 {
        let scan = solidcraft_engine::cmd::scan::mesh_body_name(&app.session, None, "scan.select").ok();
        let size = scan.map_or(0.0, |s| engine_curve::size(&app.session, &s));
        k.radius = if size > 0.0 { (size / 50.0).max(0.1) } else { 2.0 };
    }
    let tools: Vec<&str> = TOOLS.iter().map(|t| tr(t)).collect();
    let before = k.tool;
    choice_row(ui, tr("ui.scan_select_tool"), "scan_select_tool", &mut k.tool, &tools);
    if k.tool != before {
        k.corners.clear();
    }
    let modes: Vec<&str> = MODES.iter().map(|m| tr(m)).collect();
    choice_row(ui, tr("ui.scan_select_mode"), "scan_select_mode", &mut k.mode, &modes);
    match k.tool {
        BRUSH => {
            form_row(ui, tr("ui.scan_select_radius"), |ui| ui_kit::length_field(ui, &mut k.radius, &units, decimals));
            k.radius = k.radius.clamp(1e-3, 1e4);
        }
        POLYGON | LASSO => {
            form_row(ui, tr("ui.scan_select_through"), |ui| check(ui, &mut k.through));
        }
        REGION => {
            form_row(ui, tr("ui.scan_select_angle"), |ui| ui_kit::number_field(ui, &mut k.angle, 1.0..=90.0, 0.5, "°"));
            let words =
                k.hovered.as_ref().map(|h| solidcraft_ui_text::format("ui.scan_select_region_would_take", &[("triangles", &h.count.to_string())]));
            let words = words.unwrap_or_else(|| tr("ui.scan_select_region_point").to_owned());
            let switch = ui_kit::preview_row(ui, solidcraft_ui_text::tr_label("Preview"), preview, Some(&words));
            crate::scenario::publish_handle("dialog:preview", switch.rect.center());
        }
        SHAPE => {
            form_row(ui, tr("ui.scan_select_like"), |ui| check(ui, &mut k.like));
            // Shape picks from what Find All found: say so where it has not run, and offer it.
            if k.after_find_all.is_some() || app.computing_command() == Some("scan.find_all") {
                ui_kit::text(ui, tr("ui.scan_select_finding_shapes"), ui_kit::Text::Hint("scan_select_finding"));
            } else if only_scan(app).is_some_and(|scan| !found_on(app, &scan)) {
                ui_kit::text(ui, tr("ui.scan_select_no_shapes_yet"), ui_kit::Text::Hint("scan_select_no_shapes"));
                if ui_kit::row(ui, "", |ui| ui_kit::button(ui, tr("cmd.scan_find_all"), ui_kit::Button::Enabled(true))).clicked() {
                    k.asked = Some((FIND_ALL.into(), Value::Null));
                }
            }
        }
        _ => {}
    }
    polygon_buttons(ui, k);
    let now = engine_select::selected(&app.session);
    let summary = match &now {
        Some(s) => solidcraft_ui_text::format("ui.scan_select_count", &[("triangles", &s.count.to_string()), ("of", &s.selected.len().to_string())]),
        None => tr("ui.scan_select_nothing").to_owned(),
    };
    form_row(ui, tr("ui.scan_select_selected"), |ui| ui_kit::text(ui, &summary, ui_kit::Text::Cell));
    if let Some(s) = &now {
        let area = crate::prefs::show_mm(app, s.area, 2);
        form_row(ui, tr("ui.scan_select_area"), |ui| ui_kit::text(ui, &area, ui_kit::Text::Cell));
    }
    let ask = |k: &mut ScanSelect, p: Value| k.asked = Some(("scan.select".into(), p));
    for line in [
        &[
            ("ui.scan_select_all", json!({"all": true})),
            ("ui.scan_select_none", json!({"none": true})),
            ("ui.scan_select_invert", json!({"invert": true})),
        ][..],
        &[("ui.scan_select_grow", json!({"grow": 1})), ("ui.scan_select_shrink", json!({"shrink": 1}))][..],
    ] {
        ui_kit::row(ui, "", |ui| {
            ui.horizontal(|ui| {
                for (label, p) in line {
                    let needs = *label != "ui.scan_select_all";
                    if ui_kit::button(ui, tr(label), ui_kit::Button::Enabled(!needs || now.is_some())).clicked() {
                        ask(k, p.clone());
                    }
                }
            })
            .response
        });
    }
    // Keeping it in the design, and the kept ones.
    form_row(ui, tr("ui.scan_select_name"), |ui| ui_kit::text_field(ui, &mut k.name, tr("ui.scan_select_name_hint")).0);
    if ui_kit::row(ui, "", |ui| ui_kit::button(ui, tr("ui.scan_select_keep"), ui_kit::Button::Enabled(now.is_some()))).clicked() {
        let name = k.name.trim().to_owned();
        k.asked = Some(("scan.keep_selection".into(), if name.is_empty() { json!({}) } else { json!({ "name": name }) }));
    }
    for kept in &app.session.doc.scan_selections {
        let line = solidcraft_ui_text::format("ui.scan_select_kept", &[("name", &kept.name), ("triangles", &kept.count().to_string())]);
        ui_kit::row(ui, &line, |ui| {
            ui.horizontal(|ui| {
                if ui_kit::button(ui, tr("ui.scan_select_open"), ui_kit::Button::Enabled(true)).clicked() {
                    k.asked = Some(("scan.select".into(), json!({"saved": kept.name, "mode": mode_now(k)})));
                }
                if ui_kit::button(ui, tr("ui.scan_select_delete"), ui_kit::Button::Enabled(true)).clicked() {
                    k.asked = Some(("scan.delete_selection".into(), json!({"name": kept.name})));
                }
            })
            .response
        });
    }
    if let Some(why) = &k.error {
        ui_kit::text(ui, &crate::dialogs::shown_error(why), ui_kit::Text::Report("scan_select_error", true));
    }
    let hint = match k.tool {
        BRUSH => "ui.scan_select_hint_brush",
        POLYGON => "ui.scan_select_hint_polygon",
        LASSO => "ui.scan_select_hint_lasso",
        REGION => "ui.scan_select_hint_region",
        SHAPE => "ui.scan_select_hint_shape",
        _ => "ui.scan_select_hint_inside",
    };
    ui_kit::text(ui, tr(hint), ui_kit::Text::Hint("scan_select_hint"));
    false
}

/// Polygon's Apply and Undo Corner buttons.
fn polygon_buttons(ui: &mut egui::Ui, k: &mut ScanSelect) {
    if k.tool != POLYGON {
        return;
    }
    let can = k.corners.len() >= 3;
    let apply = ui_kit::row(ui, "", |ui| ui_kit::button(ui, tr("ui.scan_select_apply_polygon"), ui_kit::Button::Enabled(can))).clicked();
    if apply {
        k.asked = Some(("polygon".into(), Value::Null));
    }
    if ui_kit::row(ui, "", |ui| ui_kit::button(ui, tr("ui.scan_select_undo_corner"), ui_kit::Button::Enabled(!k.corners.is_empty()))).clicked() {
        k.corners.pop();
    }
}

/// The dialog for a point cloud: the brush, what it does to what is selected, and the buttons that
/// take all of it, none, the other points, or a ring of points more or fewer.
fn cloud_rows(app: &SolveApp, ui: &mut egui::Ui, k: &mut ScanSelect, id: ObjectId, points: usize) -> bool {
    let (units, decimals) = (app.session.doc.units.clone(), app.preferences.length_decimals);
    if !CLOUD_TOOLS.contains(&k.tool) {
        k.tool = REGION;
    }
    if k.radius <= 0.0 {
        let diagonal = app.session.doc.point_clouds.iter().find(|c| c.id == id).and_then(|c| c.world_corners()).map_or(0.0, |c| {
            let (lo, hi) = c.iter().fold((c[0], c[0]), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
            (hi - lo).len()
        });
        k.radius = if diagonal > 0.0 { (diagonal / 100.0).max(1e-3) } else { 2.0 };
    }
    let tools: Vec<&str> = CLOUD_TOOLS.iter().map(|t| tr(TOOLS[*t])).collect();
    let before = k.tool;
    let mut shown = CLOUD_TOOLS.iter().position(|t| *t == k.tool).unwrap_or(0);
    choice_row(ui, tr("ui.scan_select_tool"), "scan_select_tool", &mut shown, &tools);
    k.tool = CLOUD_TOOLS.get(shown).copied().unwrap_or(BRUSH);
    if k.tool != before {
        k.corners.clear();
    }
    let modes: Vec<&str> = MODES.iter().map(|m| tr(m)).collect();
    choice_row(ui, tr("ui.scan_select_mode"), "scan_select_mode", &mut k.mode, &modes);
    if k.tool == BRUSH {
        form_row(ui, tr("ui.scan_select_radius"), |ui| ui_kit::length_field(ui, &mut k.radius, &units, decimals));
        k.radius = k.radius.clamp(1e-3, 1e4);
    } else if k.tool == REGION {
        form_row(ui, tr("ui.scan_select_angle"), |ui| ui_kit::number_field(ui, &mut k.angle, 1.0..=90.0, 0.5, "°"));
    } else if k.tool != INSIDE {
        form_row(ui, tr("ui.scan_select_through"), |ui| check(ui, &mut k.through));
    }
    polygon_buttons(ui, k);
    let now = engine_select::cloud::selected(&app.session, id, points);
    let summary = match &now {
        Some(s) => solidcraft_ui_text::format("ui.scan_select_count", &[("triangles", &s.count.to_string()), ("of", &points.to_string())]),
        None => tr("ui.scan_select_nothing").to_owned(),
    };
    form_row(ui, tr("ui.scan_select_selected"), |ui| ui_kit::text(ui, &summary, ui_kit::Text::Cell));
    for line in [
        &[
            ("ui.scan_select_all", json!({"all": true})),
            ("ui.scan_select_none", json!({"none": true})),
            ("ui.scan_select_invert", json!({"invert": true})),
        ][..],
        &[("ui.scan_select_grow", json!({"grow": 1})), ("ui.scan_select_shrink", json!({"shrink": 1}))][..],
    ] {
        ui_kit::row(ui, "", |ui| {
            ui.horizontal(|ui| {
                for (label, way) in line {
                    let needs = *label != "ui.scan_select_all";
                    if ui_kit::button(ui, tr(label), ui_kit::Button::Enabled(!needs || now.is_some())).clicked() {
                        let mut p = way.clone();
                        p["cloud"] = json!(id);
                        k.asked = Some(("scan.select".into(), p));
                    }
                }
            })
            .response
        });
    }
    // Keeping it in the design, and the ones kept of this cloud.
    form_row(ui, tr("ui.scan_select_name"), |ui| ui_kit::text_field(ui, &mut k.name, tr("ui.scan_select_name_hint")).0);
    if ui_kit::row(ui, "", |ui| ui_kit::button(ui, tr("ui.scan_select_keep"), ui_kit::Button::Enabled(now.is_some()))).clicked() {
        let name = k.name.trim().to_owned();
        let mut p = json!({"cloud": id});
        if !name.is_empty() {
            p["name"] = json!(name);
        }
        k.asked = Some(("scan.keep_selection".into(), p));
    }
    let cloud_name = app.session.doc.point_clouds.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_default();
    for kept in app.session.doc.cloud_selections.iter().filter(|kept| kept.body == cloud_name) {
        let line = solidcraft_ui_text::format("ui.scan_select_kept_points", &[("name", &kept.name), ("points", &kept.count().to_string())]);
        ui_kit::row(ui, &line, |ui| {
            ui.horizontal(|ui| {
                if ui_kit::button(ui, tr("ui.scan_select_open"), ui_kit::Button::Enabled(true)).clicked() {
                    k.asked = Some(("scan.select".into(), json!({"cloud": id, "saved": kept.name, "mode": mode_now(k)})));
                }
                if ui_kit::button(ui, tr("ui.scan_select_delete"), ui_kit::Button::Enabled(true)).clicked() {
                    k.asked = Some(("scan.delete_selection".into(), json!({"name": kept.name, "cloud": id})));
                }
            })
            .response
        });
    }
    if let Some(why) = &k.error {
        ui_kit::text(ui, &crate::dialogs::shown_error(why), ui_kit::Text::Report("scan_select_error", true));
    }
    let hint = match k.tool {
        POLYGON => "ui.scan_select_hint_polygon",
        LASSO => "ui.scan_select_hint_lasso",
        REGION => "ui.scan_select_hint_region_cloud",
        INSIDE => "ui.scan_select_hint_inside_cloud",
        _ => "ui.scan_select_hint_cloud",
    };
    ui_kit::text(ui, tr(hint), ui_kit::Text::Hint("scan_select_hint"));
    false
}

/// OK closes the dialog: what is selected stays selected.
pub fn commands(_k: &ScanSelect) -> Result<Vec<(String, Value)>, String> {
    Ok(Vec::new())
}

/// The region a Region click would take where the pointer is: on which scan, at which angle,
/// its triangles, and how it is painted for the GPU.
#[derive(Clone, Debug)]
pub struct Hovered {
    body: String,
    angle: f64,
    flags: std::sync::Arc<Vec<bool>>,
    count: usize,
    version: u64,
    cells: std::sync::Arc<Vec<u8>>,
}

/// Counts the hovered regions painted, for the renderer to upload each new one.
static HOVER_VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The hover preview's id among the clouds the viewport draws.
const HOVER_ID: u128 = crate::scan_overlay::Overlay::SelectHover.id();

/// Work out what a Region click at `at` on `body` would take, unless the pointer is still in the
/// region already lit (moving within it costs nothing; only a new region is grown and painted).
fn hover_region(app: &mut SolveApp, under: Option<(String, Vec3)>) {
    let Some((angle, lit)) = dialog(app).map(|k| (k.angle, k.hovered.clone())) else { return };
    let Some((body, at)) = under else {
        if let Some(k) = dialog(app) {
            k.hovered = None;
        }
        return;
    };
    let Ok(topology) = engine_select::topology(&app.session, &body, "scan.select") else { return };
    let Some((seed, _)) = topology.nearest(at) else { return };
    let still = lit.is_some_and(|h| h.body == body && h.angle == angle && h.flags.get(seed) == Some(&true));
    if still {
        return;
    }
    let flags = topology.smooth_region(seed, angle.to_radians());
    let count = flags.iter().filter(|f| **f).count();
    let c = solidcraft_theme::Tokens::get().hover_edge;
    let rgb = [c.r(), c.g(), c.b()];
    let step = count.div_ceil(crate::scan_dots::PAINT_MOST).max(1);
    let Some(cells) = solidcraft_engine::cmd::scan::with_shown(&app.session, &body, |positions, triangles| {
        let lifts = crate::scan_dots::PaintLifts::of(positions, triangles);
        let mut cells = Vec::with_capacity(count / step * crate::scan_dots::DOT_SIZE);
        for tri in triangles.iter().zip(flags.iter()).filter(|(_, f)| **f).map(|(t, _)| t).step_by(step) {
            lifts.paint(&mut cells, positions, *tri, 0.0, rgb);
        }
        cells
    }) else {
        return;
    };
    let version = HOVER_VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if let Some(k) = dialog(app) {
        k.hovered = Some(Hovered { body, angle, flags: std::sync::Arc::new(flags), count, version, cells: std::sync::Arc::new(cells) });
    }
}

/// The region a Region click would take, lit on the scan for the GPU viewport while the pointer is
/// over it (with Preview on): the tool shows what it does before the click (scan audit X1).
pub(crate) fn gpu_hover(app: &SolveApp) -> Option<solidcraft_viewport_gpu::view::GpuCloud> {
    use solidcraft_viewport_gpu::view::{CloudStyle, ColorMode, GpuCloud};
    let d = app.dialog.as_ref().filter(|d| d.preview_enabled)?;
    let Kind::ScanSelect(k) = &d.kind else { return None };
    let h = k.hovered.as_ref().filter(|_| k.tool == REGION)?;
    Some(GpuCloud {
        id: HOVER_ID,
        version: h.version,
        dots: crate::scan_dots::none(),
        segments: crate::scan_dots::none(),
        triangles: h.cells.clone(),
        style: CloudStyle { mode: ColorMode::Own, range: [0.0, 1.0], filters: Default::default(), point_size: 3.0 },
    })
}

/// What [`ScanSelect::asked`] holds for the Find All button: started as its own button starts it.
const FIND_ALL: &str = "find_all";

/// Find All has read `scan` as it is now: its shapes are what Shape picks from.
fn found_on(app: &SolveApp, scan: &str) -> bool {
    app.session.scan_shapes.as_ref().is_some_and(|k| k.scan == scan && k.current(&app.session))
}

/// The design's one scan mesh, by name: the one Find All reads when started from its button.
fn only_scan(app: &SolveApp) -> Option<String> {
    let state = app.session.model.state();
    let mut scans = state.bodies.iter().filter(|b| b.body.is_mesh());
    let first = scans.next()?;
    scans.next().is_none().then(|| first.name.clone())
}

/// Run `command` with `p`, keeping why it was refused for the dialog to say.
fn run(app: &mut SolveApp, command: &str, p: Value) {
    let said = app.run(command, p).err();
    if let Some(k) = dialog(app) {
        k.error = said;
    }
}

/// The scan under `at` on the screen, and the place of it there.
fn scan_at(app: &mut SolveApp, proj: &crate::viewport::Proj, at: egui::Pos2) -> Option<(String, Vec3)> {
    crate::scan_snap::scan_under(app, proj, at)
}

/// The polygon `corners` (on the screen) as places on the plane through the view's target square
/// to it, with the way the view looks and, for a perspective view, its eye.
fn on_plane(app: &SolveApp, proj: &crate::viewport::Proj, corners: &[egui::Pos2]) -> Option<(Vec<Vec3>, Vec3, Option<Vec3>)> {
    let toward = proj.cam.back();
    let target = app.cam.target;
    let mut places = Vec::with_capacity(corners.len());
    let mut origins = Vec::with_capacity(corners.len());
    for &c in corners {
        let (o, d) = proj.ray(c);
        let den = d.dot(toward);
        if den.abs() < 1e-12 {
            return None;
        }
        places.push(o + d * ((target - o).dot(toward) / den));
        origins.push(o);
    }
    let eye = origins.first().copied().filter(|o| origins.iter().all(|q| q.dist(*o) < 1e-6));
    Some((places, -toward, eye))
}

fn polygon_command(app: &SolveApp, proj: &crate::viewport::Proj, k: &ScanSelect) -> Option<Value> {
    let (places, direction, eye) = on_plane(app, proj, &k.corners)?;
    let points: Vec<[f64; 3]> = places.iter().map(|p| [p.x, p.y, p.z]).collect();
    let mut polygon = json!({"points": points, "direction": [direction.x, direction.y, direction.z], "through": k.through});
    if let Some(e) = eye {
        polygon["eye"] = json!([e.x, e.y, e.z]);
    }
    Some(json!({"polygon": polygon, "mode": mode_now(k)}))
}

/// Each frame: the command a button asked for.
pub(crate) fn tick(app: &mut SolveApp, proj: &crate::viewport::Proj) {
    // A Shape click waiting on Find All: selected once it is in, or said to be impossible if it
    // ended without reading the scan clicked.
    if dialog(app).is_some_and(|k| k.after_find_all.is_some()) && app.computing_command() != Some("scan.find_all") {
        let Some(p) = dialog(app).and_then(|k| k.after_find_all.take()) else { return };
        let body = p.get("body").and_then(Value::as_str).unwrap_or_default().to_owned();
        if found_on(app, &body) {
            run(app, "scan.select", p);
        } else if let Some(k) = dialog(app) {
            k.error = Some(tr("ui.scan_select_find_all_failed").to_owned());
        }
        return;
    }
    let Some(k) = dialog(app) else { return };
    let Some((command, p)) = k.asked.take() else { return };
    if command == FIND_ALL {
        k.error = None;
        start_find_all(app);
        return;
    }
    if command == "polygon" {
        let k = k.clone();
        let mut p = polygon_command(app, proj, &k);
        // With no scan mesh in the design the polygon takes a cloud's points.
        if let (Some(p), Some((cloud, _, _))) = (p.as_mut(), cloud_target(app, &k)) {
            p["cloud"] = json!(cloud);
        }
        if let Some(k) = dialog(app) {
            k.corners.clear();
        }
        if let Some(p) = p {
            run(app, "scan.select", p);
        }
        return;
    }
    run(app, &command, p);
}

/// A click at `at`: Region and Shape select there; Polygon adds a corner (on the first, with
/// three or more, it closes and selects); Brush brushes once.
pub(crate) fn click(app: &mut SolveApp, proj: &crate::viewport::Proj, at: egui::Pos2) {
    let Some(k) = dialog(app).map(|k| k.clone()) else { return };
    match k.tool {
        POLYGON => {
            let first = k.corners.first().copied();
            if k.corners.len() >= 3 && first.is_some_and(|f| f.distance(at) <= CLOSE) {
                if let Some(k) = dialog(app) {
                    k.asked = Some(("polygon".into(), Value::Null));
                }
            } else if let Some(k) = dialog(app) {
                k.corners.push(at);
            }
        }
        LASSO => {}
        INSIDE => {
            let curve = crate::viewport::pick_cached(app, proj, at).into_iter().find_map(|h| match h {
                crate::viewport::Hit::SketchCurve { sketch, id, .. } => Some((sketch, id)),
                _ => None,
            });
            let state = app.session.model.state();
            let curve = curve.filter(|(sketch, id)| state.sketch(*sketch).is_some_and(|ss| ss.sketch.wire_index(id).is_some()));
            drop(state);
            if let Some((sketch, id)) = curve {
                let mut p = json!({"sketch": sketch, "curves": [id], "mode": mode_now(&k)});
                // With no scan mesh in the design the curve takes a cloud's points.
                if let Some((cloud, _, _)) = cloud_target(app, &k) {
                    p["cloud"] = json!(cloud);
                    if let Some(d) = dialog(app) {
                        d.cloud = Some(cloud);
                    }
                }
                run(app, "scan.select_inside_curve", p);
            } else {
                app.set_tool_hint(solidcraft_ui_text::tr("ui.scan_pick_wire"));
            }
        }
        _ => {
            if let Some((cloud, point)) = cloud_target(app, &k).and_then(|_| cloud_at(app, proj, at)) {
                let place = json!([point.x, point.y, point.z]);
                if let Some(d) = dialog(app) {
                    d.cloud = Some(cloud);
                }
                // Region takes the face under the click, up to the creases sharper than the angle.
                let way = if k.tool == REGION {
                    json!({"region": {"point": place, "angle": k.angle, "until": "crease"}})
                } else {
                    json!({"brush": {"points": [place], "radius": format!("{} mm", k.radius)}})
                };
                let mut p = json!({"cloud": cloud, "mode": mode_now(&k)});
                if let (Some(p), Some(way)) = (p.as_object_mut(), way.as_object()) {
                    p.extend(way.clone());
                }
                run(app, "scan.select", p);
                return;
            }
            let Some((body, point)) = scan_at(app, proj, at) else {
                let hint = if cloud_target(app, &k).is_some() { "ui.scan_pick_cloud" } else { "ui.scan_pick_mesh" };
                app.set_tool_hint(solidcraft_ui_text::tr(hint));
                return;
            };
            let place = json!([point.x, point.y, point.z]);
            let p = match k.tool {
                // Up to the creases sharper than the angle, as its hint says: a whole hole's wall.
                REGION => json!({"body": body, "region": {"point": place, "angle": k.angle, "until": "crease"}, "mode": mode_now(&k)}),
                SHAPE => json!({"body": body, "shape": {"point": place, "like": k.like}, "mode": mode_now(&k)}),
                _ => json!({"body": body, "brush": {"points": [place], "radius": format!("{} mm", k.radius)}, "mode": mode_now(&k)}),
            };
            // Shape on a scan Find All has not read: Find All first, beside the window as its own
            // button runs it, and this click once it is in (scan audit: Select Like did nothing
            // until Find All had run, and nothing said so).
            if k.tool == SHAPE && !found_on(app, &body) {
                if let Some(k) = dialog(app) {
                    k.error = None;
                    k.after_find_all = Some(p);
                }
                start_find_all(app);
                return;
            }
            run(app, "scan.select", p);
        }
    }
}

/// Start Find All as its button does (beside the window when it takes long), unless it is
/// running already. The dialog stays open.
fn start_find_all(app: &mut SolveApp) {
    if app.computing_command() != Some("scan.find_all") {
        app.start("scan.find_all");
    }
}

/// The brush stroke's places so far sent: the first of a stroke replaces in Replace, the rest add.
fn send_stroke(app: &mut SolveApp, body: Option<String>) {
    let Some(k) = dialog(app) else { return };
    if k.stroke.is_empty() {
        return;
    }
    let points: Vec<[f64; 3]> = std::mem::take(&mut k.stroke).iter().map(|p| [p.x, p.y, p.z]).collect();
    let mode = if k.keys.unwrap_or(k.mode) == 0 && k.stroked { "add" } else { mode_now(k) };
    k.stroked = true;
    let mut p = json!({"brush": {"points": points, "radius": format!("{} mm", k.radius)}, "mode": mode});
    match (k.stroke_cloud, body) {
        (Some(cloud), _) => p["cloud"] = json!(cloud),
        (None, Some(b)) => p["body"] = json!(b),
        (None, None) => {}
    }
    run(app, "scan.select", p);
}

/// A primary drag, now at `to`: Brush brushes along the scan under it; Lasso draws its loop.
pub(crate) fn drag_to(app: &mut SolveApp, proj: &crate::viewport::Proj, from: egui::Pos2, to: egui::Pos2) {
    let Some(tool) = dialog(app).map(|k| k.tool) else { return };
    match tool {
        BRUSH => {
            // Over a point cloud when the design holds no scan: the stroke is its points'.
            let on_cloud = dialog(app).map(|k| k.clone()).and_then(|k| cloud_target(app, &k)).and_then(|_| cloud_at(app, proj, to));
            if let Some((cloud, point)) = on_cloud {
                let full = dialog(app).is_some_and(|k| {
                    k.cloud = Some(cloud);
                    k.stroke_cloud = Some(cloud);
                    k.stroke.push(point);
                    k.stroke.len() >= STROKE_CHUNK
                });
                if full {
                    send_stroke(app, None);
                }
                return;
            }
            let Some((body, point)) = scan_at(app, proj, to) else { return };
            let full = dialog(app).is_some_and(|k| {
                k.stroke.push(point);
                k.stroke.len() >= STROKE_CHUNK
            });
            if full {
                send_stroke(app, Some(body));
            }
        }
        LASSO => {
            if let Some(k) = dialog(app) {
                if k.corners.is_empty() {
                    k.corners.push(from);
                }
                if k.corners.last().is_some_and(|l| l.distance(to) >= 3.0) {
                    k.corners.push(to);
                }
            }
        }
        _ => {}
    }
}

/// The drag let go: the brush's last places sent, or the lasso selecting what is inside it.
pub(crate) fn drag_end(app: &mut SolveApp) {
    let Some(k) = dialog(app) else { return };
    match k.tool {
        BRUSH => {
            send_stroke(app, None);
            if let Some(k) = dialog(app) {
                k.stroked = false;
                k.stroke_cloud = None;
            }
        }
        LASSO if k.corners.len() >= 3 => k.asked = Some(("polygon".into(), Value::Null)),
        LASSO => k.corners.clear(),
        _ => {}
    }
}

/// The polygon or lasso being drawn, and the brush under the pointer.
pub(crate) fn draw(app: &mut SolveApp, painter: &egui::Painter, proj: &crate::viewport::Proj, hover: Option<egui::Pos2>) {
    let Some(k) = dialog(app).map(|k| (k.tool, k.corners.clone(), k.radius)) else { return };
    let t = solidcraft_theme::Tokens::get();
    let (tool, corners, radius) = k;
    if corners.len() >= 2 {
        let mut line = corners.clone();
        if tool == LASSO {
            line.push(corners[0]);
        } else if let Some(h) = hover {
            line.push(h);
        }
        painter.add(egui::Shape::line(line, egui::Stroke::new(1.5, t.accent)));
    }
    for (i, c) in corners.iter().enumerate().filter(|_| tool == POLYGON) {
        painter.circle_filled(*c, 3.0, if i == 0 { t.accent } else { t.text });
    }
    // Region with Preview on: what a click here would take, lit before the click.
    let preview = app.dialog.as_ref().is_some_and(|d| d.preview_enabled);
    if tool == REGION && preview {
        let on_scan = hover.and_then(|h| scan_at(app, proj, h));
        hover_region(app, on_scan);
    } else if let Some(k) = dialog(app) {
        k.hovered = None;
    }
    let under = hover.and_then(|h| {
        scan_at(app, proj, h).map(|(_, at)| at).or_else(|| {
            let k = dialog(app).map(|k| k.clone())?;
            cloud_target(app, &k).and_then(|_| cloud_at(app, proj, h)).map(|(_, at)| at)
        })
    });
    if tool == BRUSH
        && let Some(at) = under
        && let Some(side) = proj.cam.back().cross(Vec3::Z).normalized().or_else(|| proj.cam.back().cross(Vec3::X).normalized())
        && let (Some(a), Some(b)) = (proj.to_screen(at), proj.to_screen(at + side * radius))
    {
        painter.circle_stroke(a, a.distance(b), egui::Stroke::new(1.5, t.accent));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A box 30 × 20 × 10, its faces cut fine, as an STL.
    fn box_stl(n: u32) -> String {
        let size = [30.0f64, 20.0, 10.0];
        let mut stl = String::from("solid b\n");
        for (axis, high) in [(0, false), (0, true), (1, false), (1, true), (2, false), (2, true)] {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for j in 0..n {
                for i in 0..n {
                    let at = |di: u32, dj: u32| {
                        let mut p = [0.0; 3];
                        p[axis] = if high { size[axis] } else { 0.0 };
                        p[u] = size[u] * f64::from(i + di) / f64::from(n);
                        p[v] = size[v] * f64::from(j + dj) / f64::from(n);
                        p
                    };
                    let quad = [at(0, 0), at(1, 0), at(1, 1), at(0, 1)];
                    for tri in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                        let tri = if high { tri } else { [tri[0], tri[2], tri[1]] };
                        stl += "facet normal 0 0 0\nouter loop\n";
                        for [x, y, z] in tri {
                            stl += &format!("vertex {x} {y} {z}\n");
                        }
                        stl += "endloop\nendfacet\n";
                    }
                }
            }
        }
        stl + "endsolid b\n"
    }

    fn kind(h: &mut crate::scenario::Harness) -> &mut ScanSelect {
        dialog(&mut h.app).expect("the Select on Scan dialog")
    }

    /// The keys held with a click choose as they do in every Scan-tab tool: Shift adds to the
    /// selection, Ctrl takes the region from it, and a plain click replaces it.
    #[test]
    fn shift_adds_and_ctrl_takes_away_with_a_click() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("box.stl");
        std::fs::write(&path, box_stl(24)).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.step(&json!({"view_anim": "top"})).unwrap();
        h.app.start("scan.select");
        h.frames(2);
        kind(&mut h).tool = REGION;
        h.frames(1);
        let count = |h: &crate::scenario::Harness| engine_select::selected(&h.app.session).map_or(0, |s| s.count);
        h.step(&json!({"click": {"world": [15.0, 10.0, 10.0]}})).unwrap();
        h.frames(2);
        let top = count(&h);
        assert!(top > 0);
        h.step(&json!({"click": {"world": [15.0, 10.0, 10.0]}, "ctrl": true})).unwrap();
        h.frames(2);
        assert_eq!(count(&h), 0, "Ctrl took the region away");
        h.step(&json!({"click": {"world": [15.0, 10.0, 10.0]}, "shift": true})).unwrap();
        h.frames(2);
        assert_eq!(count(&h), top, "Shift added it again");
        h.step(&json!({"click": {"world": [15.0, 10.0, 10.0]}, "shift": true})).unwrap();
        h.frames(2);
        assert_eq!(count(&h), top, "added to what was chosen, not doubled");
        assert_eq!(kind(&mut h).mode, 0, "the dialog's own mode is not changed by the keys");
    }

    /// Rank 25: a scan selection left behind scoped Find Symmetry unseen. While it exists the
    /// status line says so; Esc with nothing else open clears it, and Find Symmetry then reads the
    /// whole scan.
    #[test]
    fn esc_clears_the_scan_selection_and_find_symmetry_reads_the_whole_scan() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("box.stl");
        std::fs::write(&path, box_stl(8)).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
        h.app.run("scan.select", json!({"brush": {"points": [[15.0, 10.0, 10.0]], "radius": 100.0}})).unwrap();
        let selected = engine_select::selected(&h.app.session).expect("brushed");
        h.frames(2);
        crate::scan_selection::status_tick(&mut h.app);
        let status = h.app.status.as_ref().map(|(s, _, _)| s.clone()).unwrap_or_default();
        assert_eq!(status, crate::scan_selection::status_text(&selected), "the status line says what is selected");
        assert!(status.contains(&selected.count.to_string()) && status.contains("Esc"), "{status}");
        let scoped = h.app.run("scan.symmetry", json!({"keep": false})).unwrap();
        assert_eq!(scoped["region"], json!(selected.count), "the selection scopes it: {scoped}");
        h.step(&json!({"key": "Escape"})).unwrap();
        h.frames(2);
        crate::scan_selection::status_tick(&mut h.app);
        assert!(h.app.session.scan_selection.is_none(), "Esc cleared it");
        assert!(h.app.status.as_ref().is_none_or(|(s, _, _)| *s != status), "and its status line: {:?}", h.app.status);
        let whole = h.app.run("scan.symmetry", json!({"keep": false})).unwrap();
        assert!(whole["region"].is_null(), "the whole scan: {whole}");
    }

    /// Its clicks pick triangles and nothing else: the scan body is not selected by them, nor a
    /// selection cleared, so Delete afterwards leaves the scan (it deleted the whole scan).
    #[test]
    fn its_clicks_leave_the_scan_body_unselected_and_delete_leaves_the_scan() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("box.stl");
        std::fs::write(&path, box_stl(24)).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.step(&json!({"view_anim": "top"})).unwrap();
        h.app.start("scan.select");
        h.frames(2);
        kind(&mut h).tool = REGION;
        h.frames(1);
        h.step(&json!({"click": {"world": [15.0, 10.0, 10.0]}})).unwrap();
        h.frames(2);
        assert!(engine_select::selected(&h.app.session).is_some_and(|s| s.count > 0), "the click picked the top");
        assert!(!h.app.session.has_selection(), "and not the scan body: {:?}", h.app.session.selection);
        h.step(&json!({"key": "Delete"})).unwrap();
        h.frames(2);
        let scans = h.app.session.model.state().bodies.iter().filter(|b| b.body.is_mesh()).count();
        assert_eq!(scans, 1, "Delete left the scan");
    }

    /// Through the viewport's own input on a box seen from above: a click with Region takes its
    /// top; a lasso round the left half, Remove, takes that half away; the buttons invert and keep
    /// it, and a kept selection opens again.
    #[test]
    fn a_region_a_lasso_and_the_buttons_select_on_a_box() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("box.stl");
        std::fs::write(&path, box_stl(24)).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.step(&json!({"view_anim": "top"})).unwrap();
        h.app.start("scan.select");
        h.frames(2);
        assert!(active(&h.app));
        kind(&mut h).tool = REGION;
        h.frames(1);
        h.step(&json!({"click": {"world": [15.0, 10.0, 10.0]}})).unwrap();
        h.frames(2);
        let top = engine_select::selected(&h.app.session).expect("the top selected");
        let of = top.selected.len();
        assert_eq!(top.count, of / 6, "one face of six: {}", top.count);
        drop(top);
        kind(&mut h).tool = LASSO;
        kind(&mut h).mode = 2;
        h.frames(1);
        let corners = [[-2.0, -2.0], [14.0, -2.0], [14.0, 22.0], [-2.0, 22.0]].map(|[x, y]| json!({"world": [x, y, 10.0]}));
        h.step(&json!({"drag": [corners[0], corners[1], corners[2], corners[3], corners[0]], "steps": 6})).unwrap();
        h.frames(3);
        let half = engine_select::selected(&h.app.session).expect("some of the top left");
        assert!(half.count > 0 && half.count < of / 6, "the left part taken away: {}", half.count);
        let left = half.count;
        drop(half);
        kind(&mut h).asked = Some(("scan.select".into(), json!({"invert": true})));
        h.frames(2);
        assert_eq!(engine_select::selected(&h.app.session).map(|s| s.count), Some(of - left), "inverted");
        kind(&mut h).name = "Rest".into();
        kind(&mut h).asked = Some(("scan.keep_selection".into(), json!({"name": "Rest"})));
        h.frames(2);
        assert_eq!(h.app.session.doc.scan_selections.len(), 1, "kept: {:?}", kind(&mut h).error);
        kind(&mut h).asked = Some(("scan.select".into(), json!({"none": true})));
        h.frames(2);
        assert!(engine_select::selected(&h.app.session).is_none());
        kind(&mut h).asked = Some(("scan.select".into(), json!({"saved": "Rest"})));
        h.frames(2);
        assert_eq!(engine_select::selected(&h.app.session).map(|s| s.count), Some(of - left), "opened again");
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.frames(2);
        assert!(h.app.dialog.is_none());
        assert!(engine_select::selected(&h.app.session).is_some(), "the selection stays");
    }

    /// Region shows what a click takes before the click: with the pointer on the box's top, the
    /// top is lit on the scan and the dialog counts it; moving within it works nothing out again;
    /// the side is another region; Preview off lights nothing (scan audit X1: "Select Region: no
    /// preview").
    #[test]
    fn region_lights_what_a_click_would_take() {
        let mut h = crate::scenario::Harness::new();
        h.app.viewport.gpu = Some(solidcraft_viewport_gpu::view::GpuTarget {
            format: egui_wgpu::wgpu::TextureFormat::Rgba8Unorm,
            depth: None,
            samples: 1,
            tess: false,
            oit: false,
            edges: false,
        });
        let path = h.dir.join("box.stl");
        std::fs::write(&path, box_stl(24)).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.step(&json!({"view_anim": "iso"})).unwrap();
        h.app.start("scan.select");
        h.frames(2);
        kind(&mut h).tool = REGION;
        h.frames(1);
        assert!(gpu_hover(&h.app).is_none(), "nothing under the pointer, nothing lit");
        h.step(&json!({"move": {"world": [15.0, 10.0, 10.0]}})).unwrap();
        h.frames(2);
        let lit = gpu_hover(&h.app).expect("the top lit before the click");
        let top = kind(&mut h).hovered.as_ref().map(|r| (r.count, r.flags.len())).expect("what a click takes");
        assert_eq!(top.0, top.1 / 6, "the top face, one of six");
        assert!(engine_select::selected(&h.app.session).is_none(), "nothing selected yet");
        h.step(&json!({"move": {"world": [12.0, 8.0, 10.0]}})).unwrap();
        h.frames(2);
        assert_eq!(gpu_hover(&h.app).map(|c| c.version), Some(lit.version), "within the same region: not worked out again");
        h.step(&json!({"move": {"world": [30.0, 10.0, 5.0]}})).unwrap();
        h.frames(2);
        assert_ne!(gpu_hover(&h.app).map(|c| c.version), Some(lit.version), "the side: another region");
        h.step(&json!({"click": {"world": [30.0, 10.0, 5.0]}})).unwrap();
        h.frames(2);
        let picked = engine_select::selected(&h.app.session).map(|s| s.count);
        assert_eq!(picked, kind(&mut h).hovered.as_ref().map(|r| r.count), "the click takes what was lit");
        if let Some(d) = h.app.dialog.as_mut() {
            d.preview_enabled = false;
        }
        h.frames(2);
        assert!(gpu_hover(&h.app).is_none(), "Preview off: nothing lit");
    }

    /// Shape (with All like it) on a scan Find All has not read: the dialog says so and offers Find
    /// All; a click on the scan runs Find All beside the window, keeping the dialog open, and
    /// selects the face clicked once it is in (scan audit X5: it did nothing and said nothing).
    #[test]
    fn shape_runs_find_all_first_where_it_has_not_run() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("box.stl");
        std::fs::write(&path, box_stl(24)).unwrap();
        h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
        h.app.apply_off_thread = Some(std::time::Duration::ZERO);
        h.step(&json!({"view_anim": "top"})).unwrap();
        h.app.start("scan.select");
        h.frames(2);
        kind(&mut h).tool = SHAPE;
        kind(&mut h).like = true;
        h.frames(2);
        let scan = only_scan(&h.app).expect("one scan");
        assert!(!found_on(&h.app, &scan), "Find All has not run");
        h.step(&json!({"click": {"world": [15.0, 10.0, 10.0]}})).unwrap();
        h.frames(1);
        assert!(active(&h.app), "the dialog stays open");
        assert!(kind(&mut h).after_find_all.is_some(), "the click waits for Find All");
        for _ in 0..500 {
            if h.app.computing_command().is_none() && kind(&mut h).after_find_all.is_none() {
                break;
            }
            h.frames(1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(found_on(&h.app, &scan), "Find All ran on the scan");
        let picked = engine_select::selected(&h.app.session).expect("the face clicked, selected once Find All was in");
        assert_eq!(picked.count, picked.selected.len() / 6, "the top face: {:?}", kind(&mut h).error);
        assert!(kind(&mut h).error.is_none());
        drop(picked);
        // Read now: a click selects at once, with no Find All again.
        kind(&mut h).asked = Some(("scan.select".into(), json!({"none": true})));
        h.frames(2);
        h.step(&json!({"click": {"world": [15.0, 10.0, 10.0]}})).unwrap();
        h.frames(1);
        assert!(kind(&mut h).after_find_all.is_none() && h.app.computing_command().is_none());
        assert!(engine_select::selected(&h.app.session).is_some(), "selected straight away");
    }

    /// With no scan in the design, the dialog works on a point cloud: a click brushes the points
    /// within the radius of the one under it (Shift adds, Ctrl takes away), a drag brushes along
    /// them, and the buttons take all, none or the other points.
    #[test]
    fn the_brush_selects_the_points_of_a_cloud() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("grid.xyz");
        let mut xyz = String::new();
        for j in 0..21 {
            for i in 0..21 {
                xyz += &format!("{i} {j} 0\n");
            }
        }
        std::fs::write(&path, xyz).unwrap();
        let id = ObjectId::from_json(&h.app.run("pointcloud.insert", json!({"path": path.to_string_lossy()})).unwrap()["cloud"]).unwrap();
        h.step(&json!({"view_anim": "top"})).unwrap();
        h.app.start("scan.select");
        h.frames(2);
        assert!(active(&h.app));
        kind(&mut h).radius = 1.5;
        h.frames(1);
        let count = |h: &crate::scenario::Harness| engine_select::cloud::selected(&h.app.session, id, 441).map_or(0, |s| s.count);
        // Within 1.5 of (10, 10): the centre, its four and four diagonal neighbours, and the four
        // two steps away along the axes are further than 1.5; so nine.
        h.step(&json!({"click": {"world": [10.0, 10.0, 0.0]}})).unwrap();
        h.frames(2);
        assert_eq!(count(&h), 9, "{:?}", kind(&mut h).error);
        // Shift adds another place; Ctrl takes the first away again.
        h.step(&json!({"click": {"world": [4.0, 4.0, 0.0]}, "shift": true})).unwrap();
        h.frames(2);
        assert_eq!(count(&h), 18);
        h.step(&json!({"click": {"world": [10.0, 10.0, 0.0]}, "ctrl": true})).unwrap();
        h.frames(2);
        assert_eq!(count(&h), 9, "the first place taken away");
        // A drag along a row brushes each place it passes.
        h.step(&json!({"drag": [{"world": [14.0, 16.0, 0.0]}, {"world": [18.0, 16.0, 0.0]}], "steps": 8})).unwrap();
        h.frames(3);
        assert!(count(&h) > 9, "the stroke added points: {}", count(&h));
        // The buttons.
        kind(&mut h).asked = Some(("scan.select".into(), json!({"cloud": id, "all": true})));
        h.frames(2);
        assert_eq!(count(&h), 441);
        kind(&mut h).asked = Some(("scan.select".into(), json!({"cloud": id, "none": true})));
        h.frames(2);
        assert_eq!(count(&h), 0);
        // Grow and Shrink take a ring of points (twice their spacing) more or fewer.
        h.step(&json!({"click": {"world": [10.0, 10.0, 0.0]}})).unwrap();
        h.frames(2);
        assert_eq!(count(&h), 9);
        kind(&mut h).asked = Some(("scan.select".into(), json!({"cloud": id, "grow": 1})));
        h.frames(2);
        assert!(count(&h) > 9, "grown: {}", count(&h));
        kind(&mut h).asked = Some(("scan.select".into(), json!({"cloud": id, "shrink": 1})));
        h.frames(2);
        assert_eq!(count(&h), 9, "a ring taken off what a ring was put on");
        kind(&mut h).asked = Some(("scan.select".into(), json!({"cloud": id, "shrink": 1})));
        h.frames(2);
        assert!(count(&h) < 9, "shrunk below it: {}", count(&h));
        // The Region tool takes the flat sheet under the click (a click on the sheet of a grid).
        kind(&mut h).asked = Some(("scan.select".into(), json!({"cloud": id, "none": true})));
        h.frames(2);
        kind(&mut h).tool = REGION;
        h.frames(1);
        h.step(&json!({"click": {"world": [10.0, 10.0, 0.0]}})).unwrap();
        h.frames(2);
        assert!(count(&h) > 400, "the whole sheet, but for its rim: {} {:?}", count(&h), kind(&mut h).error);
        kind(&mut h).tool = BRUSH;
        h.frames(1);
        // Keep Selection keeps the points under the name; Open brings them back; Delete takes it away.
        kind(&mut h).asked = Some(("scan.select".into(), json!({"cloud": id, "all": true})));
        h.frames(2);
        kind(&mut h).name = "Everything".into();
        kind(&mut h).asked = Some(("scan.keep_selection".into(), json!({"cloud": id, "name": "Everything"})));
        h.frames(2);
        assert_eq!(h.app.session.doc.cloud_selections.len(), 1, "kept: {:?}", kind(&mut h).error);
        kind(&mut h).asked = Some(("scan.select".into(), json!({"cloud": id, "none": true})));
        h.frames(2);
        kind(&mut h).asked = Some(("scan.select".into(), json!({"cloud": id, "saved": "Everything"})));
        h.frames(2);
        assert_eq!(count(&h), 441, "opened again: {:?}", kind(&mut h).error);
        kind(&mut h).asked = Some(("scan.delete_selection".into(), json!({"name": "Everything", "cloud": id})));
        h.frames(2);
        assert!(h.app.session.doc.cloud_selections.is_empty());
        assert!(kind(&mut h).error.is_none());
    }

    /// The Polygon and Lasso tools work on a point cloud too: a loop dragged round points selects
    /// them, clicks round some and on the first corner again select those, and Shift adds.
    #[test]
    fn a_lasso_and_a_polygon_select_the_points_of_a_cloud() {
        let mut h = crate::scenario::Harness::new();
        let path = h.dir.join("grid.xyz");
        let mut xyz = String::new();
        for j in 0..21 {
            for i in 0..21 {
                xyz += &format!("{i} {j} 0\n");
            }
        }
        std::fs::write(&path, xyz).unwrap();
        let id = ObjectId::from_json(&h.app.run("pointcloud.insert", json!({"path": path.to_string_lossy()})).unwrap()["cloud"]).unwrap();
        h.step(&json!({"view_anim": "top"})).unwrap();
        h.app.start("scan.select");
        h.frames(2);
        let count = |h: &crate::scenario::Harness| engine_select::cloud::selected(&h.app.session, id, 441).map_or(0, |s| s.count);
        let at = |x: f64, y: f64| json!({"world": [x, y, 0.0]});
        kind(&mut h).tool = LASSO;
        h.frames(1);
        // A loop round x and y from 2 to 8: seven by seven points.
        let loop_ = [at(1.5, 1.5), at(8.5, 1.5), at(8.5, 8.5), at(1.5, 8.5), at(1.5, 1.5)];
        h.step(&json!({"drag": loop_, "steps": 6})).unwrap();
        h.frames(3);
        assert_eq!(count(&h), 49, "{:?}", kind(&mut h).error);
        kind(&mut h).tool = POLYGON;
        h.frames(1);
        // Shift adds the points from 14 to 16 (nine) with a polygon closed on its first corner.
        for (x, y) in [(13.5, 13.5), (16.5, 13.5), (16.5, 16.5), (13.5, 16.5)] {
            h.step(&json!({"click": at(x, y), "shift": true})).unwrap();
            h.frames(1);
        }
        h.step(&json!({"click": at(13.5, 13.5), "shift": true})).unwrap();
        h.frames(3);
        assert_eq!(count(&h), 58, "the polygon's points added: {:?}", kind(&mut h).error);
        assert!(kind(&mut h).corners.is_empty(), "the polygon is done");
    }
}
