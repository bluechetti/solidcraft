//! The scan tools' panels, rasterised from the actual egui meshes without a GPU (images in
//! target/scan-panels, or where SOLIDCRAFT_SCENARIO_SHOTS says), with what each panel says beside
//! them. Most of these panels still draw with the kit directly and only the desktop host shows
//! them, so a panel the host no longer reaches would open empty, with no error to see.
// The shared helper also has a fixed-size `paint` this test does not use.
#[allow(dead_code)]
use crate::raster;

use serde_json::json;
use solidcraft_ui_egui::scenario::{self, Harness};
use std::collections::HashMap;
use std::path::PathBuf;

/// The scan tools that open a panel on a scan alone.
const PANELS: [&str; 46] = [
    "scan.align_all",
    "scan.align_datum",
    "scan.align_pairs",
    "scan.align_scans",
    "scan.align_to_model",
    "scan.clean_up",
    "scan.close_surface",
    "scan.combine",
    "scan.curve_from_selection",
    "scan.curve_on_scan",
    "scan.denoise",
    "scan.edit_surface",
    "scan.fill_holes",
    "scan.fillet",
    "scan.fit_cone",
    "scan.fit_cylinder",
    "scan.fit_patches",
    "scan.fit_plane",
    "scan.fit_sphere",
    "scan.fit_surface",
    "scan.fit_together",
    "scan.flat_template",
    "scan.flatten",
    "scan.free_form",
    "scan.make_flat",
    "scan.merge_surfaces",
    "scan.mesh_from_points",
    "scan.reconstruct",
    "scan.reconstruct_rest",
    "scan.reduce",
    "scan.refit",
    "scan.register",
    "scan.remesh",
    "scan.remove_and_fill",
    "scan.remove_floating",
    "scan.repair",
    "scan.roll_onto_scan",
    "scan.section_sketch",
    "scan.sections_along_curve",
    "scan.select",
    "scan.slice_surface",
    "scan.split",
    "scan.stand_on_base",
    "scan.survey",
    "scan.turn",
    "scan.wrap_surface",
];

/// A tube of radius 20 along Y, 40 long and open at its ends, inserted as a scan.
fn tube(h: &mut Harness) {
    let n = 48u32;
    let at = |i: u32, j: u32| {
        let a = std::f64::consts::TAU * f64::from(i % n) / f64::from(n);
        [20.0 * a.cos(), 40.0 * f64::from(j) / f64::from(n), 20.0 * a.sin()]
    };
    let mut stl = String::from("solid t\n");
    for i in 0..n {
        for j in 0..n {
            for tri in [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]] {
                stl += "facet normal 0 0 0\nouter loop\n";
                for [x, y, z] in tri {
                    stl += &format!("vertex {x} {y} {z}\n");
                }
                stl += "endloop\nendfacet\n";
            }
        }
    }
    let path = h.dir.join("tube.stl");
    std::fs::write(&path, stl + "endsolid t\n").unwrap();
    h.app.run("file.insert_mesh", json!({"path": path})).unwrap();
}

fn harness() -> Harness {
    let mut h = Harness::new();
    h.app.home.open = false;
    h.call("ui.set", json!({"dark": false}));
    tube(&mut h);
    h
}

/// What the open panel says, top to bottom: each control's role, name and value.
fn said(h: &Harness) -> Vec<String> {
    let body = scenario::rect_of("dialog:body:viewport").expect("the panel's body");
    let mut lines: Vec<(f64, f64, String)> = h
        .output
        .accesskit_update
        .iter()
        .flat_map(|tree| tree.nodes.iter())
        .filter_map(|(_, node)| {
            let b = node.bounds()?;
            let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            // Rows under the fold are said too: the body scrolls.
            let text = [node.label(), node.value()].into_iter().flatten().map(str::to_owned).collect::<Vec<_>>().join(" = ");
            (body.x_range().contains(at.x) && at.y >= body.top() && !text.trim().is_empty())
                .then(|| (b.y0, b.x0, format!("{:?} {text}", node.role())))
        })
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    lines.into_iter().map(|(_, _, line)| line).collect()
}

fn folder() -> PathBuf {
    let dir = std::env::var_os("SOLIDCRAFT_SCENARIO_SHOTS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"))
        .join("scan-panels");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The whole window at 1280 × 720, and the panel alone.
fn shot(h: &mut Harness, name: &str) {
    // A fresh context hands every texture, fonts included, to the software rasteriser.
    h.ctx = egui::Context::default();
    solidcraft_ui_egui::fonts::setup_fonts(&h.ctx);
    solidcraft_theme::apply(&h.ctx);
    let size = egui::vec2(1280.0, 720.0);
    let mut textures = HashMap::new();
    for _ in 0..8 {
        raster::paint_at(h, &mut textures, Vec::new(), size);
    }
    let output = raster::paint_at(h, &mut textures, Vec::new(), size);
    let panel = scenario::rect_of("dialog:outer").expect("the panel");
    let image = raster::raster(h, &textures, output);
    let dir = folder();
    image.save(dir.join(format!("{name}.png"))).unwrap();
    let bounds = panel.intersect(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
    image::imageops::crop_imm(&image, bounds.left() as u32, bounds.top() as u32, bounds.width() as u32, bounds.height() as u32)
        .to_image()
        .save(dir.join(format!("{name}-panel.png")))
        .unwrap();
}

/// Curve on Scan with three points clicked, and Section to Sketch with the cut it opens on: every
/// row is there with its value, and each is pictured.
#[test]
fn curve_on_scan_and_section_to_sketch_show_their_rows() {
    let previous = solidcraft_theme::is_dark();
    solidcraft_theme::set_dark(false);
    let mut h = harness();
    h.step(&json!({"view_anim": "top"})).unwrap();
    h.app.start("scan.curve_on_scan");
    h.frames(3);
    shot(&mut h, "curve-empty");
    let mut h = harness();
    h.step(&json!({"view_anim": "top"})).unwrap();
    h.app.start("scan.curve_on_scan");
    h.frames(2);
    for [x, y] in [[-12.0, 8.0], [0.0, 20.0], [12.0, 32.0]] {
        let z = (400.0f64 - x * x).sqrt();
        h.step(&json!({"click": {"world": [x, y, z]}})).unwrap();
        h.frames(2);
    }
    let rows = said(&h).join("\n");
    std::fs::write(folder().join("curve-points.txt"), &rows).unwrap();
    for row in ["Points", "Closed", "Fit within", "Remove Last Point", "Length", "Curve"] {
        assert!(h.widget(row).is_some(), "Curve on Scan: no {row} row in\n{rows}");
    }
    shot(&mut h, "curve-points");

    let mut h = harness();
    h.app.start("scan.section_sketch");
    h.frames(3);
    let rows = said(&h).join("\n");
    std::fs::write(folder().join("section.txt"), &rows).unwrap();
    for row in ["Plane", "Offset", "Fit within"] {
        assert!(h.widget(row).is_some(), "Section to Sketch: no {row} row in\n{rows}");
    }
    shot(&mut h, "section");
    solidcraft_theme::set_dark(previous);
}

/// Every scan tool's panel says something under its picks on a small scan. With
/// SOLIDCRAFT_SCENARIO_SHOTS set, what each says is written down and each is pictured.
#[test]
fn every_scan_panel_draws_its_rows() {
    let previous = solidcraft_theme::is_dark();
    solidcraft_theme::set_dark(false);
    let write = std::env::var_os("SOLIDCRAFT_SCENARIO_SHOTS").is_some();
    let (mut closed, mut empty) = (Vec::new(), Vec::new());
    for id in PANELS {
        let mut h = harness();
        h.app.start(id);
        h.frames(4);
        let Some(dialog) = h.app.dialog.as_ref() else {
            closed.push(id);
            continue;
        };
        let picks: Vec<String> = dialog.inputs.iter().map(|i| solidcraft_ui_text::tr_label(i.label).to_owned()).collect();
        let rows = said(&h);
        if !rows.iter().any(|row| !picks.iter().any(|pick| row.contains(pick.as_str()))) {
            empty.push(id);
        }
        if write {
            let name = id.trim_start_matches("scan.");
            std::fs::write(folder().join(format!("all-{name}.txt")), rows.join("\n")).unwrap();
            shot(&mut h, &format!("all-{name}"));
        }
    }
    solidcraft_theme::set_dark(previous);
    assert!(closed.is_empty() && empty.is_empty(), "did not open: {closed:?}; opened with no rows: {empty:?}");
}
