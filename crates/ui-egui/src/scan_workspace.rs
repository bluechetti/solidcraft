//! The Scan workspace: scan to CAD (#8615). It works on the same design, history and selection
//! as Design; only the ribbon tabs change, to SCAN (its tools in working order) and the shared
//! VIEW. A sketch started here opens the SKETCH tab and finishing it comes back to SCAN.

use crate::SolveApp;

/// The ribbon tabs of the Scan workspace, in row order.
pub const TABS: &[&str] = &["SCAN", "VIEW"];

/// Where the workspace opens, and where it goes back to when its tab is not shown.
pub const HOME: &str = "SCAN";

pub fn active(app: &SolveApp) -> bool {
    app.ui.scan_workspace && !crate::render_workspace::active(app) && !crate::drawing_workspace::active(app) && !crate::workspace::sheet_scope(app)
}

/// Open the Scan workspace (`true`) or go back to Design (`false`). Like Render, it waits for
/// a sketch, tool or dialog to finish, so the ribbon never changes under an edit.
pub fn enter(app: &mut SolveApp, scan: bool) -> Result<(), String> {
    if scan == active(app) {
        return Ok(());
    }
    if app.session.active_sketch.is_some() || app.tool.is_some() || app.dialog.is_some() || app.file_load.busy() {
        return Err(solidcraft_ui_text::tr("ui.workspace_finish_operation").into());
    }
    if crate::render_workspace::active(app) {
        crate::render_workspace::enter(app, false)?;
    }
    app.ui.scan_workspace = scan;
    app.ui.mode_return_tab = None;
    app.ui.tab = if scan { HOME } else { "MODEL" }.into();
    crate::workspace::sync_context(app);
    Ok(())
}

/// Go to a workspace by name: design, scan, render or drawing ([`crate::workspace::enter`]).
pub fn switch(app: &mut SolveApp, workspace: &str) -> Result<(), String> {
    crate::workspace::enter(app, workspace)
}

/// The open workspace's name, as `switch` takes it.
pub fn current(app: &SolveApp) -> &'static str {
    if crate::drawing_workspace::active(app) {
        "drawing"
    } else if crate::render_workspace::active(app) {
        "render"
    } else if active(app) {
        "scan"
    } else {
        "design"
    }
}

/// What a measuring tool run from the Scan tab's MEASURE panel read, for the status line: they
/// change nothing and have no dialog, so the reading is the whole answer. Bolt Pattern: how many
/// holes, their size, the circle's diameter and how true it is; Wall Thickness: the thinnest,
/// typical and thickest wall over the places read. `None` for other commands, or a reply that
/// read nothing (its note says why).
pub(crate) fn measured(app: &SolveApp, id: &str, v: &serde_json::Value) -> Option<String> {
    use serde_json::Value;
    let num = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite());
    let mm = |x: f64| crate::prefs::show_mm(app, x, 1);
    match id {
        "scan.bolt_pattern" => {
            let count = v.get("count").and_then(Value::as_u64).filter(|n| *n > 0)?;
            Some(solidcraft_ui_text::format(
                "ui.scan_bolt_pattern_read",
                &[
                    ("count", &count.to_string()),
                    ("hole", &mm(num("hole_diameter")?)),
                    ("pcd", &mm(num("pcd")?)),
                    ("off", &mm(num("off_circle")?)),
                    ("even", &format!("{:.2}", num("off_even")?)),
                ],
            ))
        }
        "scan.wall_thickness" => {
            let measured = v.get("measured").and_then(Value::as_u64).filter(|n| *n > 0)?;
            let reading = |k: &str| v.get(k).and_then(|r| r.get("thickness")).and_then(Value::as_f64).filter(|x| x.is_finite());
            Some(solidcraft_ui_text::format(
                "ui.scan_wall_thickness_read",
                &[
                    ("thinnest", &mm(reading("thinnest")?)),
                    ("median", &mm(num("median")?)),
                    ("thickest", &mm(reading("thickest")?)),
                    ("places", &measured.to_string()),
                ],
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn the_scan_workspace_swaps_the_ribbon_tabs_and_keeps_the_design() {
        let mut h = crate::scenario::Harness::new();
        h.app.run("solid.box", json!({"body_name":"Block", "operation":"new", "length":10, "width":10, "height":10})).unwrap();
        super::enter(&mut h.app, true).unwrap();
        assert!(super::active(&h.app));
        assert_eq!(h.app.ui.tab, "SCAN");
        assert_eq!(crate::workspace::visible_tabs(&h.app), ["SCAN", "VIEW"]);
        assert!(h.app.session.model.state().bodies.iter().any(|b| b.name == "Block"), "the same design");

        // A sketch opens its tab and finishing it comes back to SCAN, inside the workspace.
        h.app.run("sketch.create", json!({"plane":"XY"})).unwrap();
        assert_eq!(h.app.ui.tab, "SKETCH");
        assert_eq!(crate::workspace::visible_tabs(&h.app), ["SCAN", "VIEW", "SKETCH"]);
        assert!(super::enter(&mut h.app, false).is_err(), "the switcher waits for the sketch");
        h.app.run("sketch.rectangle.two_point", json!({"p0":[0,0],"p1":[4,3]})).unwrap();
        h.app.run("sketch.finish", json!({})).unwrap();
        assert_eq!(h.app.ui.tab, "SCAN");

        super::enter(&mut h.app, false).unwrap();
        assert!(!super::active(&h.app));
        assert_eq!(h.app.ui.tab, "MODEL");
        assert!(!crate::workspace::visible_tabs(&h.app).contains(&"SCAN"), "SCAN is not a design tab");
    }

    /// Auto Surface and Furring Strips work through the whole scan with no dialog (scan audit #30:
    /// both held the window): each is computed beside the window, the design as it was meanwhile.
    /// So are Wall Thickness and Bolt Pattern from the MEASURE panel, which leave no undo step.
    #[test]
    fn wrap_and_furring_are_computed_beside_the_window() {
        for id in ["scan.wrap_scan", "scan.furring", "scan.wall_thickness", "scan.bolt_pattern"] {
            let mut h = crate::scenario::Harness::new();
            // A box of 12 triangles, 20 mm a side.
            let c = |k: usize| [20.0 * (k & 1) as f64, 20.0 * ((k >> 1) & 1) as f64, 20.0 * ((k >> 2) & 1) as f64];
            let faces = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
            let mut stl = String::from("solid b\n");
            for [p, q, r, s] in faces {
                for tri in [[p, q, r], [p, r, s]] {
                    stl += "facet normal 0 0 0\nouter loop\n";
                    for [x, y, z] in tri.map(c) {
                        stl += &format!("vertex {x} {y} {z}\n");
                    }
                    stl += "endloop\nendfacet\n";
                }
            }
            let path = h.dir.join("box.stl");
            std::fs::write(&path, stl + "endsolid b\n").unwrap();
            h.app.run("file.insert_mesh", json!({"path": path, "units": "mm"})).unwrap();
            let before = h.app.session.doc.clone();
            let undo = h.app.session.undo.len();
            h.app.apply_off_thread = Some(std::time::Duration::ZERO);
            h.app.start(id);
            assert_eq!(h.app.computing_command(), Some(id), "computing beside the window");
            assert!(std::sync::Arc::ptr_eq(&before, &h.app.session.doc), "{id}: the design is as it was while it computes");
            for _ in 0..3000 {
                if h.app.computing_command().is_none() {
                    break;
                }
                h.frames(1);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(h.app.computing_command().is_none(), "{id} comes to an end");
            if matches!(id, "scan.wall_thickness" | "scan.bolt_pattern") {
                assert_eq!(h.app.session.undo.len(), undo, "{id} reads the scan and leaves no undo step");
            }
        }
    }

    /// A scan tool's reply that changed the body still has its note and warning said on the status
    /// line (they were said only when nothing changed), and Auto Surface and Furring Strips say what
    /// they gave up (scan audit #30: `capped`, `tunnels_closed`, `warning` never reached the window).
    #[test]
    fn a_scan_replys_note_and_warning_are_said_when_the_body_changed() {
        let mut h = crate::scenario::Harness::new();
        let status = |h: &crate::scenario::Harness| h.app.status.as_ref().map(|(text, _, error)| (text.clone(), *error));
        let reply =
            json!({"body": "Scan", "changed": true, "note": "the rim was evened out within 0.2 mm", "warning": "3 ears were left: they fold"});
        h.app.command_completed("scan.tidy_rim", Ok(reply)).unwrap();
        let (said, error) = status(&h).expect("said on the status line");
        assert!(said.contains("the rim was evened out within 0.2 mm") && said.contains("3 ears were left: they fold"), "{said}");
        assert!(!error, "a note is no failure");
        // Nothing changed: said as before.
        h.app.status = None;
        h.app.command_completed("scan.tidy_rim", Ok(json!({"body": "Scan", "changed": false, "note": "no ears or rows on the rim"}))).unwrap();
        assert!(status(&h).is_some_and(|(s, _)| s.contains("no ears or rows on the rim")));
        // A reply with nothing to say leaves the status line alone.
        h.app.status = None;
        h.app.command_completed("scan.tidy_rim", Ok(json!({"body": "Scan", "changed": true}))).unwrap();
        assert!(status(&h).is_none(), "{:?}", status(&h));
        // Auto Surface held back by the most patches, with tunnels closed first.
        let wrap =
            json!({"body": "Scan", "surface": "Wrap", "capped": true, "patches_wanted": 21000, "tunnels_closed": 2, "warning": "short of the goal"});
        h.app.command_completed("scan.wrap_scan", Ok(wrap)).unwrap();
        let (said, _) = status(&h).expect("the wrap says what it gave up");
        assert!(said.contains("short of the goal") && said.contains("21000") && said.contains("2 tunnel"), "{said}");
        // Furring Strips with batten lines left out.
        h.app.command_completed("scan.furring", Ok(json!({"body": "Wall", "unsupported": 3, "segments": 12}))).unwrap();
        let (said, _) = status(&h).expect("furring says what it left out");
        assert!(said.contains("3 batten line"), "{said}");
    }

    /// Bolt Pattern and Wall Thickness, run from their MEASURE buttons, say what they read on the
    /// status line in the design's units (they change nothing and have no dialog: the reading is
    /// the whole answer), before any note.
    #[test]
    fn the_measuring_tools_say_what_they_read() {
        let mut h = crate::scenario::Harness::new();
        let status = |h: &crate::scenario::Harness| h.app.status.as_ref().map(|(text, _, error)| (text.clone(), *error));
        let bolts = json!({"body": "Rim", "count": 6, "pcd": 139.6363, "hole_diameter": 18.52, "off_circle": 0.071, "off_even": 0.0712});
        h.app.command_completed("scan.bolt_pattern", Ok(bolts.clone())).unwrap();
        let (said, error) = status(&h).expect("the bolt pattern is said");
        assert!(!error, "{said}");
        for part in ["6", "18.52", "139.64", "0.07"] {
            assert!(said.contains(part), "{part} in {said}");
        }
        let walls = json!({"body": "Duct", "measured": 1940, "no_wall": 60, "looking_back": 0,
            "thinnest": {"at": [0, 0, 0], "across": [0, 0, 1.8], "normal": [0, 0, 1], "thickness": 1.8},
            "thickest": {"at": [0, 0, 0], "across": [0, 0, 4.2], "normal": [0, 0, 1], "thickness": 4.2},
            "mean": 3.0, "p05": 2.0, "median": 3.05, "p95": 4.0, "note": "60 places found no wall"});
        h.app.command_completed("scan.wall_thickness", Ok(walls)).unwrap();
        let (said, _) = status(&h).expect("the walls are said");
        for part in ["1.80", "3.05", "4.20", "1940", "60 places found no wall"] {
            assert!(said.contains(part), "{part} in {said}");
        }
        assert!(said.find("1.80") < said.find("60 places"), "the reading before the note: {said}");
        // In an inch design the sizes are in inches.
        h.app.run("document.units", json!({"units": "in"})).unwrap();
        h.app.status = None;
        h.app.command_completed("scan.bolt_pattern", Ok(bolts)).unwrap();
        let (said, _) = status(&h).expect("said in inches");
        assert!(said.contains("5.49") && said.contains(" in "), "139.64 mm is 5.497 in: {said}");
        // Nothing read: only what the reply says, if anything.
        h.app.status = None;
        h.app
            .command_completed(
                "scan.wall_thickness",
                Ok(json!({"body": "Duct", "measured": 0, "no_wall": 9, "looking_back": 0, "mean": 0, "p05": 0, "median": 0, "p95": 0})),
            )
            .unwrap();
        assert!(status(&h).is_none(), "{:?}", status(&h));
    }

    /// Every tool of the Scan tab is a button there; the ones not built yet are greyed with the
    /// issue that tracks them, and refuse when called.
    #[test]
    fn the_scan_tab_shows_its_layout_with_planned_tools_greyed() {
        let specs = solidcraft_engine::command_specs();
        assert_eq!(crate::workspace::panels("SCAN"), ["INSERT", "CLEAN", "ALIGN", "RECONSTRUCT", "FREEFORM", "SKETCH", "MEASURE", "CHECK"]);
        let mut h = crate::scenario::Harness::new();
        super::enter(&mut h.app, true).unwrap();
        h.frames(2);
        // The tools most work needs are buttons, in working order; the rest are in the drop-downs.
        for id in [
            "file.insert_mesh",
            "scan.survey",
            "scan.clean_up",
            "scan.select",
            "scan.remove_floating",
            "scan.fill_holes",
            "scan.align_datum",
            "scan.align_scans",
            "scan.to_cad",
            "scan.reconstruct",
            "scan.find_all",
            "scan.fit_plane",
            "scan.wrap_scan",
            "scan.fit_surface",
            "scan.free_form",
            "scan.edit_surface",
            "scan.section_sketch",
            "scan.curve_on_scan",
            "sketch.create",
            "scan.radius",
            "scan.wall_thickness",
            "scan.bolt_pattern",
            "scan.deviation",
            "scan.verdict",
            "scan.align_to_model",
        ] {
            assert!(crate::scenario::handle_at(&format!("button:{id}")).is_some(), "{id} is a button on the Scan tab");
        }
        // The placing tools are built; the rest are greyed until they are.
        let built = [
            "scan.bases",
            "scan.stand_on_base",
            "scan.turn",
            "scan.rest_on_grid",
            "scan.center",
            "scan.quick_align",
            "scan.symmetry",
            "scan.square_to_symmetry",
            "scan.fit_plane",
            "scan.fit_cylinder",
            "scan.deviation",
            "scan.deviation_pin",
            "scan.fit_sphere",
            "scan.fit_surface",
            "scan.complete_by_mirroring",
            "scan.edit_surface",
            "scan.curve_on_scan",
            "scan.remove_floating",
            "scan.remove_markers",
            "scan.remove_and_fill",
            "scan.measure_line",
            "scan.unseen",
            "scan.fit_together",
            "scan.report",
            "scan.fill_holes",
            "scan.reduce",
            "scan.repair",
            "scan.tidy_rim",
            "scan.section_sketch",
            "scan.free_form",
            "scan.edit_net",
            "scan.wrap_surface",
            "scan.merge_surfaces",
            "scan.slice_surface",
            "scan.close_surface",
            "scan.make_flat",
            "scan.fit_cone",
            "scan.fit_torus",
            "scan.find_all",
            "scan.reconstruct",
            "scan.reconstruct_selection",
            "scan.reconstruct_rest",
            "scan.extrude_it",
            "scan.revolve_it",
            "scan.loft_it",
            "scan.stack_it",
            "scan.pipe_it",
            "scan.coil_it",
            "scan.shell_it",
            "scan.cut_it",
            "scan.hole_it",
            "scan.pattern_it",
            "scan.fillet_it",
            "scan.chamfer_it",
            "scan.nest",
            "scan.register",
            "scan.mesh_from_points",
            "scan.remesh",
            "scan.denoise",
            "scan.sections_along_curve",
            "scan.select",
            "scan.select_inside_curve",
            "scan.keep_selection",
            "scan.delete_selection",
            "scan.curve_from_selection",
            "scan.split",
            "scan.align_all",
            "scan.combine",
            "scan.align_pairs",
            "scan.align_to_model",
            "scan.align_datum",
            "scan.wall_thickness",
            "scan.fillet",
            "scan.radius",
            "scan.fit_features",
            "scan.flatten",
            "scan.flat_template",
            "scan.panel_export",
            "scan.panel_proposals",
            "scan.roll_onto_scan",
            "scan.fit_patches",
            "scan.add_face",
            "scan.pull_edges",
            "scan.join_edges",
            "scan.mirror_free_form",
            "scan.refit",
            "scan.tolerance",
            "scan.plan",
            "scan.plan_region",
            "scan.verdict",
            "scan.survey",
            "scan.clean_up",
            "scan.align",
            "scan.align_scans",
            "scan.furring_proposals",
            "scan.furring",
            "scan.tubes_it",
            "scan.section",
            "scan.wrap_scan",
            "scan.to_cad",
            "scan.known_size",
            "scan.thread_it",
            "scan.bolt_pattern",
            "scan.mating",
            "scan.cut_back_it",
        ];
        for c in specs.iter().filter(|c| c.id.starts_with("scan.")) {
            if built.contains(&c.id) {
                assert!(c.planned.is_none(), "{}", c.id);
                continue;
            }
            assert_eq!(c.planned, Some("8615"), "{}", c.id);
            assert!(h.app.run(c.id, json!({})).is_err(), "{} refuses until it is built", c.id);
        }
    }

    /// Each tool is listed once (controls audit 2026-12-10, step 5, the user's choice): the ways
    /// the Align chooser offers are reached from it and from command search, not from the ALIGN
    /// drop-down too.
    #[test]
    fn the_align_drop_down_leaves_the_ways_align_offers_to_it() {
        let specs = solidcraft_engine::command_specs();
        let app = crate::SolveApp::new(solidcraft_engine::Session::default(), Default::default());
        let listed = crate::workspace::layout("SCAN", "ALIGN", &specs).map(|(c, _)| c.iter().map(|c| c.id).collect::<Vec<_>>());
        assert_eq!(
            listed.unwrap_or_default(),
            [
                "scan.align_datum",
                "scan.align_scans",
                "scan.stand_on_base",
                "scan.turn",
                "scan.combine",
                "scan.symmetry",
                "scan.square_to_symmetry",
                "scan.rest_on_grid",
                "scan.center"
            ]
        );
        for (_, id) in solidcraft_engine::cmd::scan::align::ALIGN_METHODS {
            let label = solidcraft_engine::find_command(id).map_or("", |c| c.label);
            assert!(crate::shortcut_box::search(&app, label).iter().any(|row| row.0 == id), "search still finds {id} as {label:?}");
        }
    }

    /// The van tools are not every scan's work (controls audit 2026-12-10, step 5, the user's
    /// choice): New Sketch takes Flat Template's button, Flat Template is in the SKETCH drop-down,
    /// and Furring Strips is on no ribbon, found by command search as Furring Proposals is.
    #[test]
    fn the_van_tools_leave_the_scan_sketch_buttons() {
        let specs = solidcraft_engine::command_specs();
        let app = crate::SolveApp::new(solidcraft_engine::Session::default(), Default::default());
        let Some((sketch, promoted)) = crate::workspace::layout("SCAN", "SKETCH", &specs) else { panic!("the SKETCH panel") };
        let ids: Vec<&str> = sketch.iter().map(|c| c.id).collect();
        assert_eq!(ids[..promoted], ["scan.section_sketch", "scan.curve_on_scan", "sketch.create"]);
        assert!(ids[promoted..].contains(&"scan.flat_template"), "Flat Template in the drop-down: {ids:?}");
        let furring = solidcraft_engine::find_command("scan.furring").expect("the command stays");
        assert_eq!(crate::workspace::destination(furring), None, "on no ribbon");
        for panel in crate::workspace::panels("SCAN") {
            let listed = crate::workspace::layout("SCAN", panel, &specs).map(|(c, _)| c.iter().any(|c| c.id == "scan.furring"));
            assert_ne!(listed, Some(true), "Furring Strips off the Scan tab's {panel}");
        }
        assert!(crate::shortcut_box::search(&app, "Furring Strips").iter().any(|row| row.0 == "scan.furring"), "search still finds it");
    }

    /// The ribbon says each of these tools' own name, not a second short one (the user's choice,
    /// 2026-12-14): Section to Sketch was Cut to Sketch on its button, Reconstruct Rebuild, Align to
    /// Model Align to CAD, Square to Symmetry Square Up and Flat Template Template; Radius from Scan
    /// and Wall Thickness joined them on the MEASURE panel. In every
    /// language the button reads the command's own translated label, whole (two lines at most),
    /// but for a word wider than the button, which the ribbon shortens as it does any such label
    /// (German Rekonstruieren, Polish Rekonstrukcja, Catalan Reconstrueix and Czech Rekonstrukce,
    /// translated in v0.63.0 and v0.64.0) and the German "An Symmetrie ausrichten".
    #[test]
    fn the_scan_tabs_buttons_say_the_tools_own_names() {
        let app = crate::SolveApp::new(solidcraft_engine::Session::default(), Default::default());
        let names = [
            ("scan.section_sketch", "Section to Sketch"),
            ("scan.reconstruct", "Reconstruct"),
            ("scan.align_to_model", "Align to Model"),
            ("scan.square_to_symmetry", "Square to Symmetry"),
            ("scan.flat_template", "Flat Template"),
            ("scan.radius", "Radius from Scan"),
            ("scan.wall_thickness", "Wall Thickness"),
        ];
        let ctx = crate::fonts::test_context();
        let mut cut = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.painter().clone();
            for (id, name) in names {
                let Some(c) = solidcraft_engine::find_command(id) else { panic!("{id}") };
                assert!(crate::workspace::FULL_NAMES_ON_RIBBON.contains(&id), "{id}");
                assert_eq!(crate::toolbar::persistent_button_name(&app, c), name, "{id}'s button");
                for catalog in crate::i18n::LOCALES {
                    let locale = solidcraft_ui_text::Locale::for_language(catalog.id);
                    let label = locale.command(id, crate::toolbar::button_label(c, c.label));
                    assert_eq!(label, locale.command(id, c.label), "{id} in {}", catalog.id);
                    let width = crate::ribbon::button_width(&painter, label) - crate::ribbon::BUTTON_LABEL_PADDING;
                    let lines = crate::ribbon::button_lines(&painter, label, width);
                    let known = [
                        ("scan.reconstruct", "ca"),
                        ("scan.reconstruct", "cs"),
                        ("scan.reconstruct", "de"),
                        ("scan.reconstruct", "ka"),
                        ("scan.reconstruct", "pl"),
                        ("scan.square_to_symmetry", "de"),
                    ];
                    if (lines.len() > 2 || lines.iter().any(|l| l.contains('…'))) && !known.contains(&(id, catalog.id)) {
                        cut.push(format!("{id} in {}: {lines:?}", catalog.id));
                    }
                }
            }
        });
        output.textures_delta.clear();
        assert!(cut.is_empty(), "labels cut short: {cut:#?}");
    }

    /// Tools for other work stay on their home tabs, not the Scan tab (controls audit 2026-12-10,
    /// step 5, the user's choice): Convert Mesh (Surface), Fit Curves to Mesh Section (Sketch) and
    /// Compare Bodies (Inspect). Command search still finds each.
    #[test]
    fn fit_curves_convert_mesh_and_compare_stay_on_their_home_tabs() {
        let specs = solidcraft_engine::command_specs();
        let app = crate::SolveApp::new(solidcraft_engine::Session::default(), Default::default());
        for (id, home) in [("mesh.convert", "SURFACE"), ("sketch.fit_curves_to_section", "SKETCH"), ("inspect.compare", "INSPECT")] {
            for panel in crate::workspace::panels("SCAN") {
                let listed = crate::workspace::layout("SCAN", panel, &specs).map(|(c, _)| c.iter().any(|c| c.id == id));
                assert_ne!(listed, Some(true), "{id} off the Scan tab's {panel}");
            }
            let Some(c) = solidcraft_engine::find_command(id) else { panic!("{id} stays a command") };
            let (tab, panel) = crate::workspace::destination(c).unwrap_or_default();
            assert_eq!(tab, home, "{id}'s home");
            assert!(crate::workspace::layout(tab, panel, &specs).is_some_and(|(cmds, _)| cmds.iter().any(|x| x.id == id)), "{id} on {tab}/{panel}");
            assert!(crate::shortcut_box::search(&app, c.label).iter().any(|row| row.0 == id), "search still finds {id}");
        }
    }

    #[test]
    fn scan_workspace_switches_through_menu_and_views_with_workspace_follows_view() {
        let mut h = crate::scenario::Harness::new();
        assert!(h.app.preferences.workspace_follows_view, "tests the default mode");
        h.call("ui.resize", json!({"width": 1200, "height": 1000}));
        h.app.run("solid.box", json!({"body_name":"Block", "operation":"new", "length":10, "width":10, "height":10})).unwrap();
        h.frames(2);

        // Open Scan from the workspace switcher menu.
        h.step(&json!({"click":{"handle":"ribbon:workspace"}})).unwrap();
        h.step(&json!({"click":{"handle":"workspace:menu:scan"}})).unwrap();
        h.frames(2);
        assert!(super::active(&h.app), "status: {:?}", h.app.status);
        assert_eq!(super::current(&h.app), "scan");
        assert_eq!(h.app.ui.tab, "SCAN");
        assert_eq!(crate::workspace::visible_tabs(&h.app), ["SCAN", "VIEW"]);

        // Empty Drawing page (no sheets yet) leaves Scan inactive, and Scan returns cleanly.
        assert_eq!(h.call("ui.workspace", json!({"workspace":"drawing"}))["result"]["workspace"], "drawing");
        assert!(!super::active(&h.app));
        assert_eq!(h.call("ui.workspace", json!({"workspace":"scan"}))["result"]["workspace"], "scan");
        assert!(super::active(&h.app));
        assert_eq!(h.app.ui.tab, "SCAN");

        // Render and a real Drawing sheet view leave Scan inactive and return cleanly.
        assert_eq!(h.call("ui.workspace", json!({"workspace":"render"}))["result"]["workspace"], "render");
        assert!(!super::active(&h.app));
        assert_eq!(h.call("ui.workspace", json!({"workspace":"scan"}))["result"]["workspace"], "scan");
        assert!(super::active(&h.app));
        assert_eq!(h.app.ui.tab, "SCAN");

        h.app.run("drawing.create", json!({})).unwrap();
        assert_eq!(h.call("ui.workspace", json!({"workspace":"drawing"}))["result"]["workspace"], "drawing");
        assert!(!super::active(&h.app));
        assert_eq!(h.call("ui.workspace", json!({"workspace":"scan"}))["result"]["workspace"], "scan");
        assert!(super::active(&h.app));
        assert_eq!(h.app.ui.tab, "SCAN");

        // A sketch inside Scan refuses switching to Design until finished, then returns to SCAN.
        h.app.run("sketch.create", json!({"plane":"XY"})).unwrap();
        assert_eq!(h.app.ui.tab, "SKETCH");
        assert!(crate::workspace::enter(&mut h.app, "design").is_err());
        h.app.run("sketch.finish", json!({})).unwrap();
        assert_eq!(h.app.ui.tab, "SCAN");

        // Switch back to Design from the workspace switcher menu.
        h.frames(2);
        h.step(&json!({"click":{"handle":"ribbon:workspace"}})).unwrap();
        h.step(&json!({"click":{"handle":"workspace:menu:design"}})).unwrap();
        h.frames(2);
        assert!(!super::active(&h.app));
        assert_eq!(super::current(&h.app), "design");
        assert_eq!(h.app.ui.tab, "MODEL");
        assert!(!crate::workspace::visible_tabs(&h.app).contains(&"SCAN"));
    }
}
