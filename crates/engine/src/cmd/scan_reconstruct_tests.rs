//! Find All and Reconstruct, end to end: a part is modelled here, meshed finely as a scan would
//! be, inserted as a scan into a new design, and rebuilt from it as features.

use cad_geom::det::DetMath as _;
use std::collections::HashMap;

use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_geom::Vec3Geom as _;

use crate::Session;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The mesh with every triangle cut into four `levels` times, the cuts shared along each edge.
fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    s.execute(id, &p).err().map(|e| e.to_string()).unwrap_or_default()
}

fn subdivided(mut positions: Vec<Vec3>, mut triangles: Vec<[u32; 3]>, levels: u32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    for _ in 0..levels {
        let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
        let mut middle = |a: u32, b: u32, positions: &mut Vec<Vec3>| {
            *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                positions.push((positions[a as usize] + positions[b as usize]) * 0.5);
                (positions.len() - 1) as u32
            })
        };
        let mut next = Vec::with_capacity(triangles.len() * 4);
        for [a, b, c] in triangles {
            let (ab, bc, ca) = (middle(a, b, &mut positions), middle(b, c, &mut positions), middle(c, a, &mut positions));
            next.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
        triangles = next;
    }
    (positions, triangles)
}

/// The solid `body` of `s`, meshed finely and cut `levels` times, inserted as the only body of a
/// new design: a scan of it.
fn scanned(s: &Session, body: &str, levels: u32, tag: &str) -> (Session, String) {
    scanned_where(s, body, levels, tag, |_| true)
}

/// [`scanned`], of the triangles `seen` keeps only: what a scanner saw of the part.
fn scanned_where(s: &Session, body: &str, levels: u32, tag: &str, seen: impl Fn([Vec3; 3]) -> bool) -> (Session, String) {
    let mesh = {
        let state = s.model.state();
        let b = state.body(body).unwrap_or_else(|| panic!("no {body}"));
        b.body.mesh(&solidcraft_kernel::MeshTolerance { chord: 0.005, angle: Some(4f64.to_radians()) }).unwrap()
    };
    let (positions, triangles) = subdivided(mesh.positions, mesh.triangles, levels);
    let triangles: Vec<[u32; 3]> = triangles.into_iter().filter(|t| seen(t.map(|i| positions[i as usize]))).collect();
    // Binary STL: a header, the count, then each triangle's normal (left zero), corners and a
    // spare word.
    let mut stl = vec![0u8; 80];
    stl.extend((triangles.len() as u32).to_le_bytes());
    for t in &triangles {
        stl.extend([0u8; 12]);
        for &i in t {
            let p = positions[i as usize];
            for c in [p.x, p.y, p.z] {
                stl.extend((c as f32).to_le_bytes());
            }
        }
        stl.extend([0u8; 2]);
    }
    let dir = std::env::temp_dir().join(format!("solidcraft-reconstruct-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("part.stl");
    std::fs::write(&path, stl).unwrap();
    let mut scan = Session::default();
    run(&mut scan, "file.insert_mesh", json!({"path": path.to_string_lossy()}));
    // The scan is in the design now; the file (over 200 MB for a fine part) would fill /tmp.
    let _ = std::fs::remove_dir_all(&dir);
    let name = scan.model.state().bodies.iter().find(|b| b.body.is_mesh()).map(|b| b.name.clone()).unwrap();
    (scan, name)
}

/// The solid `body` of `s` as a scanner would give it: triangles about half a millimetre each
/// way, every point moved along the surface's normal by noise of standard deviation `sigma` (the
/// testkit's seeded degrader), inserted as the only body of a new design.
fn scanned_with_noise(s: &Session, body: &str, sigma: f64, tag: &str) -> (Session, String) {
    scanned_finely(s, body, sigma, 0.5, tag)
}

/// [`scanned_with_noise`], its triangles about `edge` long each way.
fn scanned_finely(s: &Session, body: &str, sigma: f64, edge: f64, tag: &str) -> (Session, String) {
    use solidcraft_testkit::scan_degrade::{Degrade, Scan, degraded};
    let mesh = {
        let state = s.model.state();
        let b = state.body(body).unwrap_or_else(|| panic!("no {body}"));
        b.body.mesh(&solidcraft_kernel::MeshTolerance { chord: 0.002, angle: None }).unwrap()
    };
    let clean = Scan { points: mesh.positions.iter().map(|p| [p.x, p.y, p.z]).collect(), triangles: mesh.triangles.clone() };
    let scan = degraded(&clean, &Degrade { seed: 20_261_118, edge, sigma, ..Degrade::default() });
    let dir = std::env::temp_dir().join(format!("solidcraft-reconstruct-noise-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("part.stl");
    std::fs::write(&path, scan.stl()).unwrap();
    let mut out = Session::default();
    run(&mut out, "file.insert_mesh", json!({"path": path.to_string_lossy()}));
    let _ = std::fs::remove_dir_all(&dir);
    let name = out.model.state().bodies.iter().find(|b| b.body.is_mesh()).map(|b| b.name.clone()).unwrap();
    (out, name)
}

fn volume(s: &Session, body: &str) -> f64 {
    s.model.state().body(body).and_then(|b| b.body.volume_at(0.01)).unwrap_or_else(|| panic!("no volume for {body}"))
}

/// A table: two posts 20 × 24 × 30, set apart so no wall of one lies in a wall of the other, under
/// a top 100 × 60 × 10. Reconstruct reads the posts as one
/// prism whose profile is two squares; extruded new, that made a body for each square, and the
/// steps after it joined only the first (a scanned cylinder head's gasket flange, in two lobes,
/// left a second body nothing joined). Extrude from Scan joins the pieces into the one body it builds,
/// whatever prism it starts from: one Reconstructed body, both posts in it.
#[test]
fn a_prism_in_two_pieces_is_built_as_one_body() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"corner": [5, 0, 0], "length": 20, "width": 24, "height": 30, "body_name": "Part"}));
    run(&mut part, "solid.box", json!({"corner": [75, 12, 0], "length": 20, "width": 24, "height": 30, "operation": "join", "targets": ["Part"]}));
    run(&mut part, "solid.box", json!({"corner": [0, -10, 30], "length": 100, "width": 60, "height": 10, "operation": "join", "targets": ["Part"]}));
    let (s, scan) = scanned_with_noise(&part, "Part", 0.02, "two-posts");
    let built = format!("{scan} Reconstructed");
    let mut s = s;
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let prisms = read["prisms"].as_array().unwrap().len();
    let mut split = 0;
    for k in 0..prisms {
        let mut each = Session::new(solidcraft_doc::Document::clone(&s.doc));
        each.refresh();
        let made = run(&mut each, "scan.extrude_it", json!({"prism": k}));
        let pieces = made["feature"]["created_bodies"].as_array().map_or(0, Vec::len);
        let reconstructed: Vec<String> = each.model.state().bodies.iter().map(|b| b.name.clone()).filter(|n| n.starts_with(&built)).collect();
        assert_eq!(reconstructed, std::slice::from_ref(&built), "prism {k}: one body, {pieces} pieces made");
        if pieces > 1 {
            split += 1;
            // Both posts, 2 × 20 × 24 × 30 = 28800, to the scan's noise.
            let v = volume(&each, &built);
            assert!((v - 28_800.0).abs() < 0.01 * 28_800.0, "prism {k}: {v}");
        }
    }
    assert!(split > 0, "the posts are read as a prism of two pieces: {read}");
}

/// The same two posts under a slab: Extrude from Scan of the posts' prism alone, before the slab that joins
/// them, makes a body of two pieces (kept in one body on purpose, measured together), and its reply
/// says so in `note`, so a user or an agent knows the body is not one solid yet. Built with the
/// slab it is one piece and says nothing.
#[test]
fn a_prism_that_leaves_the_body_in_pieces_says_so() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"corner": [5, 0, 0], "length": 20, "width": 24, "height": 30, "body_name": "Part"}));
    run(&mut part, "solid.box", json!({"corner": [75, 12, 0], "length": 20, "width": 24, "height": 30, "operation": "join", "targets": ["Part"]}));
    run(&mut part, "solid.box", json!({"corner": [0, -10, 30], "length": 100, "width": 60, "height": 10, "operation": "join", "targets": ["Part"]}));
    let (s, _) = scanned_with_noise(&part, "Part", 0.02, "posts-said");
    let mut s = s;
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let prisms = read["prisms"].as_array().unwrap().len();
    let mut said = 0;
    for k in 0..prisms {
        let mut each = Session::new(solidcraft_doc::Document::clone(&s.doc));
        each.refresh();
        let made = run(&mut each, "scan.extrude_it", json!({"prism": k}));
        let pieces = made["feature"]["created_bodies"].as_array().map_or(0, Vec::len);
        let note = made["note"].as_str().unwrap_or("");
        if pieces > 1 {
            assert!(note.contains("2 separate pieces"), "prism {k}: {made}");
            said += 1;
        } else {
            assert!(!note.contains("separate pieces"), "prism {k}: {made}");
        }
    }
    assert!(said > 0, "the posts are read as a prism of two pieces: {read}");
    // Every step in order: the slab joins the posts, one piece, nothing said at the end.
    let mut last = Value::Null;
    for step in read["proposals"].as_array().unwrap() {
        if let Ok(r) = s.execute(step["command"].as_str().unwrap(), &step["params"]) {
            last = r;
        }
    }
    assert!(!last["note"].as_str().unwrap_or("").contains("separate pieces"), "{last}");
}

/// A crankshaft's journals: three webs 160 × 160 × 20 joined by two round journals Ø 80, 40
/// long, each rounded into its webs R 6 (tangent, so no crease parts journal from web), and a
/// rod Ø 40 running on 560 mm, so the part is 700 long. Find All seeds a patch 4 % of the part's
/// size round each triangle (28 mm here): round a journal's middle that patch takes in the rounds
/// and the webs, no shape fits it, and every triangle in it was set aside: a scanned crankshaft's
/// journals, cylinders to 0.04 mm, were read as freeform (13 % of it in shapes). A seed no shape
/// fits is tried again at half the reach, down to an eighth, as a cylinder, kept where it is
/// about the patch's size and grows to the full patch's area: each journal is found, Ø 80.
#[test]
fn a_crankshafts_journals_rounded_into_their_webs_are_found_as_cylinders() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"corner": [0, -80, -80], "length": 20, "width": 160, "height": 160, "body_name": "Part"}));
    for x in [60, 120] {
        run(
            &mut part,
            "solid.box",
            json!({"corner": [x, -80, -80], "length": 20, "width": 160, "height": 160, "operation": "join", "targets": ["Part"]}),
        );
    }
    for x in [20, 80] {
        run(
            &mut part,
            "solid.cylinder",
            json!({"base": [x, 0, 0], "axis": [1, 0, 0], "radius": 40, "height": 40, "operation": "join", "targets": ["Part"]}),
        );
    }
    run(
        &mut part,
        "solid.cylinder",
        json!({"base": [140, 0, 0], "axis": [1, 0, 0], "radius": 20, "height": 560, "operation": "join", "targets": ["Part"]}),
    );
    // the four circles where a journal meets a web
    let rims: Vec<[f64; 3]> = [20.0, 60.0, 80.0, 120.0].iter().map(|&x| [x, 0.0, 40.0]).collect();
    run(&mut part, "solid.fillet", json!({"edges": rims, "radius": 6}));
    let (mut s, _) = scanned_with_noise(&part, "Part", 0.02, "crank-journals");
    let found = run(&mut s, "scan.find_all", json!({}));
    let journals: Vec<&Value> = found["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|sh| sh["kind"] == "cylinder" && sh["radius"].as_f64().is_some_and(|r| (r - 40.0).abs() < 0.2))
        .collect();
    assert!(
        journals.len() >= 2,
        "each journal a cylinder Ø 80: {} found; {}",
        journals.len(),
        json!(found["shapes"].as_array().unwrap().iter().map(|s| (s["kind"].clone(), s["radius"].clone(), s["area"].clone())).collect::<Vec<_>>())
    );
}

/// The scan benchmark's bracket (tests/scan-cases/bracket): an L of a base 60 × 40 × 10 and an
/// upright 10 × 40 × 30, a hole Ø 8 through each, scanned with noise 0.02. Reconstruct reads the
/// L as one prism and each plate, holes and all, as a prism of its own; the L holds both plates,
/// so Extrude from Scan joining a plate adds nothing and builds nothing (it used to join it a hair off
/// the L's faces, the slivers' stray faces left a hole cut through the upright with a face loop
/// the kernel's check fails, and Reconstruct Rest's next cut was refused: 504 mm³ left on). Then
/// Reconstruct Rest cuts both holes, and the body is the part's own volume, within 0.1 %: each
/// hole takes 160 π ≈ 503 mm³, the before-upstream sample of this scan built 2.5 mm³ off it.
#[test]
fn a_brackets_plates_the_l_already_holds_add_nothing_and_both_holes_are_cut() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 10, "body_name": "Part"}));
    run(&mut part, "solid.box", json!({"corner": [0, 0, 10], "length": 10, "width": 40, "height": 30, "operation": "join", "targets": ["Part"]}));
    run(&mut part, "solid.cylinder", json!({"base": [40, 20, -1], "radius": 4, "height": 12, "operation": "cut", "targets": ["Part"]}));
    run(
        &mut part,
        "solid.cylinder",
        json!({"base": [-1, 20, 25], "radius": 4, "height": 12, "axis": [1, 0, 0], "operation": "cut", "targets": ["Part"]}),
    );
    let truth = 60.0 * 40.0 * 10.0 + 10.0 * 40.0 * 30.0 - 2.0 * std::f64::consts::PI * 16.0 * 10.0;
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, "bracket-held");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let mut held = 0;
    for step in read["proposals"].as_array().unwrap() {
        let built = run(&mut s, step["command"].as_str().unwrap(), step["params"].clone());
        assert_ne!(built["fit"]["verdict"], "worse", "{built}");
        if built["changed"] == false {
            assert!(built["note"].as_str().is_some_and(|n| n.contains("already holds")) && built["feature"].is_null(), "{built}");
            held += 1;
        }
    }
    assert!(held >= 1, "a plate the L holds is built again: {read}");
    let rest = run(&mut s, "scan.reconstruct_rest", json!({}));
    assert_eq!(rest["kept"], 2, "both holes cut: {rest}");
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - truth).abs() < 1e-3 * truth, "{v} mm³ against the part's {truth}");
    // The route ends saying whether the body is done: the part rebuilt is.
    assert_eq!(rest["verdict"]["verdict"], "met", "{rest}");
}

/// A block 60 × 40 × 20 with a pocket 20 × 16 × 8 deep in its top, scanned with noise 0.02, and the
/// first body built without the pocket (the block alone, as a reading that missed it would build).
/// The pocket's scan lies inside that body, where the rest rounds used to look only for scan
/// outside it, so nothing was ever cut back. Read as the plug that fills it, the pocket is cut: the
/// body comes out at the part's 48,000 − 2,560 = 45,440 mm³ within 0.2 %, and a probe down the
/// pocket's middle meets its floor 8 mm below the top, not the top.
#[test]
fn reconstruct_rest_cuts_a_pocket_the_body_fills() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"}));
    run(&mut part, "solid.box", json!({"corner": [20, 12, 12], "length": 20, "width": 16, "height": 10, "operation": "cut", "targets": ["Part"]}));
    let truth = 60.0 * 40.0 * 20.0 - 20.0 * 16.0 * 8.0;
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, "pocket-filled");
    run(&mut s, "scan.find_all", json!({}));
    let built = format!("{scan} Reconstructed");
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": built}));
    let rest = run(&mut s, "scan.reconstruct_rest", json!({}));
    assert!(rest["kept"].as_u64().unwrap_or(0) >= 1, "the pocket is cut: {rest}");
    let v = volume(&s, &built);
    assert!((v - truth).abs() < 2e-3 * truth, "{v} mm³ against the part's {truth}: {rest}");
    let at = super::entry_on_body(&s, &built, Vec3::new(30.0, 20.0, 30.0), Vec3::new(0.0, 0.0, -1.0), 25.0).expect("the probe meets the block");
    assert!((at.z - 12.0).abs() < 0.05, "the pocket's floor is 12 mm up, not {}", at.z);
}

/// A block 60 × 40 × 20 with a blind hole Ø 8 × 8 deep in its top, its first body built with the
/// hole drilled too deep (14 mm): the hole's floor in the scan lies out past the body, where only
/// material added brings the body to it. The piece reads as a hole and a cut is proposed for it;
/// the cut is not tried, and every step proposed and not kept says why. The rounds used to cut it
/// deeper still, find the fit the same and take it back without a word (the Rebuild clip of
/// 2026-11-29, a block whose pocket was cut too deep, looked as if it had failed).
#[test]
fn reconstruct_rest_says_why_it_keeps_nothing_where_the_body_lacks_material() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"}));
    run(&mut part, "solid.cylinder", json!({"base": [30, 20, 12], "radius": 4, "height": 9, "operation": "cut", "targets": ["Part"]}));
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, "hole-too-deep");
    run(&mut s, "scan.find_all", json!({}));
    let built = format!("{scan} Reconstructed");
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": built}));
    run(&mut s, "solid.cylinder", json!({"base": [30, 20, 6], "radius": 4, "height": 15, "operation": "cut", "targets": [built]}));
    let before = volume(&s, &built);
    let rest = run(&mut s, "scan.reconstruct_rest", json!({}));
    let rounds = rest["rounds"].as_array().unwrap();
    for round in rounds {
        let proposed = round["proposed"].as_array().unwrap();
        let kept = round["kept"].as_array().unwrap();
        let back: Vec<&Value> = round["taken_back"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
        assert_eq!(proposed.len(), kept.len() + back.len(), "every step proposed is kept or said why not: {round}");
        assert!(back.iter().all(|b| b["why"].as_str().is_some_and(|w| !w.is_empty())), "{round}");
    }
    let not_tried = rounds
        .iter()
        .flat_map(|r| r["taken_back"].as_array().cloned().unwrap_or_default())
        .filter(|b| {
            (b["command"] == "scan.cut_it" || b["command"] == "scan.hole_it") && b["why"].as_str().is_some_and(|w| w.starts_with("not tried"))
        })
        .count();
    assert!(not_tried >= 1, "the hole's floor read as a hole, its cut not tried: {rest}");
    assert!(volume(&s, &built) >= before - 1e-6, "the body lost no material: {rest}");
}

/// The same pocket selected as Reconstruct the Rest finds it, with no ring of the top grown on: its
/// floor and walls only, the walls stopping half a millimetre short of the top, where the block
/// explains the scan. As the plug it reads three ways alike (along its depth, and across it each way
/// with the floor and two walls a U); across, no slice's loop closes and it read no prism. Along its
/// depth the walls go round, its far end open, and Extrude from Scan cuts it on through the top: the
/// part's 45,440 mm³ within 0.2 %, and a probe down the pocket's middle meets its floor, no skin
/// over it.
#[test]
fn a_pocket_read_without_its_rim_is_cut_through_the_face_it_opens_on() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"}));
    run(&mut part, "solid.box", json!({"corner": [20, 12, 12], "length": 20, "width": 16, "height": 10, "operation": "cut", "targets": ["Part"]}));
    let truth = 60.0 * 40.0 * 20.0 - 20.0 * 16.0 * 8.0;
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, "pocket-no-rim");
    run(&mut s, "scan.find_all", json!({}));
    let built = format!("{scan} Reconstructed");
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": built}));
    run(&mut s, "scan.select", json!({"body": scan, "unexplained": {"body": built, "piece": 0, "grow": 0}}));
    let read = run(&mut s, "scan.reconstruct_selection", json!({"body": scan, "plug": true}));
    let prism = &read["prisms"][0];
    assert_eq!((prism["open"].as_bool(), prism["walls"].as_array().map(Vec::len)), (Some(true), Some(4)), "along the pocket's depth: {read}");
    for step in read["proposals"].as_array().unwrap() {
        run(&mut s, step["command"].as_str().unwrap(), step["params"].clone());
    }
    let v = volume(&s, &built);
    assert!((v - truth).abs() < 2e-3 * truth, "{v} mm³ against the part's {truth}");
    let at = super::entry_on_body(&s, &built, Vec3::new(30.0, 20.0, 30.0), Vec3::new(0.0, 0.0, -1.0), 25.0).expect("the probe meets the block");
    assert!((at.z - 12.0).abs() < 0.05, "the pocket's floor is 12 mm up, not {}", at.z);
}

/// A rod Ø 10 × 30 with an M10 × 1.5 thread modelled down 20 mm from its top end, scanned with
/// 0.01 mm of noise in triangles 0.2 mm long (a scan has to resolve the teeth: at 0.5 mm, three
/// triangles a pitch, the flanks' normals average across the crests and only 68 % of them fit one
/// helix). Find All reads each turn of the flanks as a torus and the roots as a cylinder,
/// and Reconstruct read only the rod; the flanks are swept by one helical motion about the rod's
/// axis, their teeth as deep as a thread's for that pitch, so it reads the thread: M10x1.5, right
/// hand, its teeth along about 20 mm. Its proposals build the rod and Thread from Scan cuts the thread
/// on it, modelled and turned until its teeth lie where the scan's do: the part's volume within
/// 1 %, and 95 % of the scan within its tolerance of the model (cut wherever the groove happened
/// to start, half the scan lay a millimetre off with the volume right).
#[test]
fn a_threaded_rod_is_read_and_threaded_back() {
    let mut part = Session::default();
    run(&mut part, "solid.cylinder", json!({"radius": 5, "height": 30, "base": [0, 0, 0], "body_name": "Rod"}));
    run(&mut part, "solid.thread", json!({"face": [5, 0, 15], "designation": "M10x1.5", "modeled": true, "length": 20, "from": [5, 0, 30]}));
    let truth = volume(&part, "Rod");
    let (mut s, scan) = scanned_finely(&part, "Rod", 0.01, 0.2, "threaded-rod");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let thread = &read["thread"];
    assert_eq!(
        (thread["designation"].as_str(), thread["hand"].as_str(), thread["internal"].as_bool()),
        (Some("M10x1.5"), Some("right"), Some(false)),
        "{read}"
    );
    let length = thread["length"].as_f64().unwrap();
    assert!((length - 20.0).abs() <= 1.5, "the teeth run about 20 mm: {length}");
    let commands: Vec<&str> = read["proposals"].as_array().unwrap().iter().map(|p| p["command"].as_str().unwrap()).collect();
    assert!(commands.contains(&"scan.thread_it"), "{commands:?}");
    for step in read["proposals"].as_array().unwrap() {
        let done = run(&mut s, step["command"].as_str().unwrap(), step["params"].clone());
        assert_ne!(done["fit"]["verdict"], "worse", "{done}");
    }
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - truth).abs() < 0.01 * truth, "{v} mm³ against the part's {truth}");
    // The teeth where the scan's are, not half a turn round: the scan within its tolerance of
    // the model.
    let verdict = run(&mut s, "scan.verdict", json!({"body": scan, "model": format!("{scan} Reconstructed")}));
    let within = verdict["scan_within"].as_f64().unwrap();
    assert!(within >= 0.95, "{within} of the scan within the tolerance of the model: {verdict}");
}

/// The same rod's own CAD mesh, its facets as the kernel draws them: Find All reads each turn of the
/// flanks as a sphere, and the tolerance its long facets give (0.43 mm) is past a third of the
/// pitch. Scan to CAD turns the rod and Thread from Scan cuts the thread in phase on a blank of its own
/// over the stretch the turned reading left as rings: the part's volume within 1 % and 95 % of the
/// mesh within its tolerance.
#[test]
fn a_cad_mesh_of_a_threaded_rod_is_threaded_back() {
    let mut part = Session::default();
    run(&mut part, "solid.cylinder", json!({"radius": 5, "height": 30, "base": [0, 0, 0], "body_name": "Rod"}));
    run(&mut part, "solid.thread", json!({"face": [5, 0, 15], "designation": "M10x1.5", "modeled": true, "length": 20, "from": [5, 0, 30]}));
    let truth = volume(&part, "Rod");
    let (mut s, scan) = scanned(&part, "Rod", 0, "threaded-rod-cad");
    let done = run(&mut s, "scan.to_cad", json!({"square": false}));
    let commands: Vec<&str> =
        done["steps"].as_array().unwrap().iter().filter(|x| x["kept"] == true).map(|x| x["command"].as_str().unwrap()).collect();
    assert!(commands.contains(&"scan.thread_it"), "{done}");
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - truth).abs() < 0.01 * truth, "{v} mm³ against the part's {truth}");
    let within = done["verdict"]["scan_within"].as_f64().unwrap();
    assert!(within >= 0.95, "{within} of the mesh within the tolerance of the model: {done}");
}

/// An L bracket with a hole (a plate 60 × 40 × 10, an upright 10 × 40 × 30, a hole Ø 8) scanned in
/// triangles 0.1 mm long with 0.1 mm of noise: as large as the triangles, whose normals are then
/// mostly noise. Find All found nothing on it, nor on its smoothed copy (all of it at 0.2 mm
/// triangles); read on a copy reduced to triangles three times the noise, each of the scan's
/// triangles taking the shape of the copy's nearest it and every shape fitted again on the scan,
/// it finds the part's nine faces and nine tenths of it in them.
#[test]
fn find_all_reads_a_scan_whose_noise_is_as_large_as_its_triangles() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 10, "body_name": "Part"}));
    run(&mut part, "solid.box", json!({"corner": [0, 0, 10], "length": 10, "width": 40, "height": 30, "operation": "join", "targets": ["Part"]}));
    run(&mut part, "solid.cylinder", json!({"base": [40, 20, -1], "radius": 4, "height": 12, "operation": "cut", "targets": ["Part"]}));
    let (mut s, _) = scanned_finely(&part, "Part", 0.1, 0.1, "noise-as-large-as-triangles");
    let found = run(&mut s, "scan.find_all", json!({}));
    let in_shapes = found["in_shapes"].as_f64().unwrap();
    assert!(in_shapes >= 0.9, "{in_shapes} of the scan in shapes");
    assert_eq!(found["shapes"].as_array().map(Vec::len), Some(9), "{found}");
}

/// An open-bottom box 60 × 40 × 25 whose walls are not one thickness (2 mm at the ends, 4 mm at the
/// sides, a 3 mm top), scanned with noise 0.02: its inner faces pair with the outer at three
/// thicknesses, which no one Shell makes. Reconstruct needs none: along its height the walls are
/// read as stacked prisms, the cavity's walls the inner loop of the ones below the top, and Scan
/// to CAD builds them: the part's 60,000 − 39,424 = 20,576 mm³ within 1 %, and a probe up the
/// middle meets the top's underside 22 mm up.
#[test]
fn a_box_of_walls_of_several_thicknesses_is_hollowed_by_its_cavity() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 25, "body_name": "Part"}));
    run(&mut part, "solid.box", json!({"corner": [2, 4, -1], "length": 56, "width": 32, "height": 23, "operation": "cut", "targets": ["Part"]}));
    let truth = 60.0 * 40.0 * 25.0 - 56.0 * 32.0 * 22.0;
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, "box-of-walls");
    let done = run(&mut s, "scan.to_cad", json!({"square": false}));
    let built = format!("{scan} Reconstructed");
    let v = volume(&s, &built);
    assert!((v - truth).abs() < 0.01 * truth, "{v} mm³ against the part's {truth}: {done}");
    let at = super::entry_on_body(&s, &built, Vec3::new(30.0, 20.0, -5.0), Vec3::new(0.0, 0.0, 1.0), 30.0).expect("the probe meets the top");
    assert!((at.z - 22.0).abs() < 0.05, "the top's underside is 22 mm up, not {}", at.z);
}

/// The open-bottom box above cast: its outside narrows 3° up, and its cavity (the same 2, 4 and
/// 3 mm walls at the bottom) is cut tapered by `cavity` degrees, scanned with noise 0.02. The
/// outside's walls and the cavity's lean by two drafts (opposite ways, or the cavity square), so
/// one mean lean held neither: Reconstruct read the walls square or not at all and built the top
/// plate alone (6,481 of 19,551 mm³ at 3°). Each loop now leans by its own: the outside is
/// extruded tapered, the cavity cut tapered by its own draft, and Scan to CAD rebuilds the part
/// within 1 % of its volume, the top's underside 22 mm up.
fn a_drafted_cover_is_rebuilt_with_its_cavity(cavity: f64, tag: &str) {
    let mut part = Session::default();
    run(&mut part, "sketch.create", json!({"plane": "XY"}));
    run(&mut part, "sketch.rectangle.two_point", json!({"p0": [0, 0], "p1": [60, 40]}));
    run(&mut part, "sketch.finish", json!({}));
    run(&mut part, "solid.extrude", json!({"distance": 25, "taper": -3, "body_name": "Part"}));
    run(&mut part, "sketch.create", json!({"plane": "XY"}));
    run(&mut part, "sketch.rectangle.two_point", json!({"p0": [2, 4], "p1": [58, 36]}));
    run(&mut part, "sketch.finish", json!({}));
    run(&mut part, "solid.extrude", json!({"distance": 22, "taper": cavity, "operation": "cut", "targets": ["Part"]}));
    let truth = volume(&part, "Part");
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, tag);
    let done = run(&mut s, "scan.to_cad", json!({"square": false}));
    let built = format!("{scan} Reconstructed");
    let v = volume(&s, &built);
    assert!((v - truth).abs() < 0.01 * truth, "{v} mm³ against the part's {truth}: {done}");
    let at = super::entry_on_body(&s, &built, Vec3::new(30.0, 20.0, -5.0), Vec3::new(0.0, 0.0, 1.0), 30.0).expect("the probe meets the top");
    assert!((at.z - 22.0).abs() < 0.05, "the top's underside is 22 mm up, not {}", at.z);
}

#[test]
fn a_drafted_cover_whose_cavity_leans_the_other_way_is_rebuilt() {
    a_drafted_cover_is_rebuilt_with_its_cavity(-3.0, "drafted-cover");
}

#[test]
fn a_drafted_cover_with_a_square_cavity_is_rebuilt() {
    a_drafted_cover_is_rebuilt_with_its_cavity(0.0, "drafted-cover-square");
}

/// The scan benchmark's flange (tests/scan-cases/flange): a disc Ø 60 × 8, a hub Ø 20 × 30 and
/// four bolt holes Ø 6 on a 44 circle, scanned with noise 0.1 and built as the benchmark builds
/// it (Survey's tidying, Reconstruct's steps, Reconstruct Rest). A bolt hole is 8 deep: read
/// through that noise its axis came out 0.1° to 0.6° off square (the benchmark's bar is 0.3°),
/// and Pattern from Scan turned the copies about a ring axis read from the holes' places, itself off.
/// Cut Hole from Scan now takes the normal of the face a hole enters, and Pattern from Scan the axis of the bore it
/// copies, when each is within the scan's tolerance over the hole's depth or the ring's radius,
/// so every Ø 6 bore is square to the disc, well within the 0.3° bar.
#[test]
fn a_flanges_bolt_holes_read_through_noise_are_cut_square_to_the_disc() {
    let mut part = Session::default();
    run(&mut part, "solid.cylinder", json!({"radius": 30, "height": 8, "body_name": "Part"}));
    run(&mut part, "solid.cylinder", json!({"radius": 10, "height": 30, "base": [0, 0, 8], "operation": "join", "targets": ["Part"]}));
    run(&mut part, "solid.cylinder", json!({"base": [22, 0, 0], "radius": 3, "height": 8, "operation": "cut", "targets": ["Part"], "name": "Bolt"}));
    run(&mut part, "solid.pattern.circular", json!({"features": ["Bolt"], "axis": "Z", "count": 4}));
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.1, "flange-square");
    let survey = run(&mut s, "scan.survey", json!({}));
    for step in survey["next"].as_array().into_iter().flatten() {
        let command = step["command"].as_str().unwrap();
        if ["scan.repair", "scan.remove_floating", "scan.denoise", "scan.fill_holes", "scan.tolerance"].contains(&command) {
            run(&mut s, command, step["params"].clone());
        }
    }
    run(&mut s, "scan.find_all", json!({}));
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let commands: Vec<&str> = read["proposals"].as_array().unwrap().iter().map(|p| p["command"].as_str().unwrap()).collect();
    assert!(commands.contains(&"scan.cut_it") && commands.contains(&"scan.pattern_it"), "one hole cut, then patterned: {read}");
    for step in read["proposals"].as_array().unwrap() {
        let built = run(&mut s, step["command"].as_str().unwrap(), step["params"].clone());
        if built["fit"]["verdict"] == "worse" {
            run(&mut s, "edit.undo", json!({}));
        }
    }
    run(&mut s, "scan.reconstruct_rest", json!({}));
    let state = s.model.state();
    let body = state.body(&format!("{scan} Reconstructed")).unwrap();
    let bores: Vec<f64> = body
        .body
        .record()
        .faces
        .iter()
        .filter_map(|f| match &f.surface {
            solidcraft_kernel::api::record::brep::Surface::Cylinder { frame, radius } if (radius - 3.0).abs() < 0.1 => {
                let [x, y] = [frame.x_axis, frame.y_axis].map(|a| Vec3::new(a[0], a[1], a[2]));
                Some(x.cross(y).normalized().unwrap().cross(Vec3::Z).len().det_asin().to_degrees())
            }
            _ => None,
        })
        .collect();
    assert!(bores.len() >= 4, "the four bolt holes: {bores:?}");
    // Each bore takes the disc face's normal or the first bore's axis, so it is off square only
    // by the disc's own reading (0.008° in the benchmark); 0.05° is well under the copies turned
    // about the ring's read axis (0.17° to 0.24° on this scan, 0.35° to 0.49° on the benchmark's).
    assert!(bores.iter().all(|a| *a <= 0.05), "each bore within 0.05° of square: {bores:?}");
}

/// A wheel's centre: a disc R 250 × 6 with a hub R 50 standing 20 off it and a bore R 30, and six
/// stud holes Ø 18.5 through the disc on a 139.7 circle. Find All leaves out a shape under 0.1 % of
/// the part's area (here about 400 mm²), and a stud hole's wall is 349 mm², so it reads none; seen
/// along the axis the six are round openings, each read off cuts square to its wall: a car wheel's
/// stud holes, none of them cut by Reconstruct (2026-11-30). One hole, Ø 18.5, repeated six times.
#[test]
fn a_wheels_stud_holes_too_small_for_find_all_are_read_along_its_axis() {
    let mut part = Session::default();
    run(&mut part, "solid.cylinder", json!({"radius": 250, "height": 6, "body_name": "Wheel"}));
    run(&mut part, "solid.cylinder", json!({"radius": 50, "height": 20, "base": [0, 0, 6], "operation": "join", "targets": ["Wheel"]}));
    run(&mut part, "solid.cylinder", json!({"radius": 30, "height": 26, "operation": "cut", "targets": ["Wheel"]}));
    run(
        &mut part,
        "solid.cylinder",
        json!({"base": [69.85, 0, 0], "radius": 9.25, "height": 6, "operation": "cut", "targets": ["Wheel"], "name": "Stud"}),
    );
    run(&mut part, "solid.pattern.circular", json!({"features": ["Stud"], "axis": "Z", "count": 6}));
    let (mut s, _) = scanned(&part, "Wheel", 1, "wheel-studs");
    run(&mut s, "scan.find_all", json!({}));
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let holes = read["holes"].as_array().unwrap();
    let studs: Vec<&Value> = holes.iter().filter(|h| (h["radius"].as_f64().unwrap() - 9.25).abs() < 0.1).collect();
    assert_eq!(studs.len(), 1, "one stud hole, repeated: {read}");
    assert_eq!(studs[0]["repeat"].as_u64(), Some(6), "six round the axis: {read}");
    let mouth: Vec<f64> = studs[0]["mouth"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    assert!((mouth[0].det_hypot(mouth[1]) - 69.85).abs() < 0.2, "on the 139.7 circle: {mouth:?}");
}

/// A wheel with spokes: a barrel R 100 × 60 with a 6 mm wall, a hub R 25 × 24 with a bore R 10, and
/// a web 8 thick between them with five windows 30 × 24 cut through it, so five spokes are left.
/// The spokes are seen only as the windows between them along the axis, and Revolve from Scan takes the
/// profile from the scan's own section through a spoke (hub, spoke and barrel in one outline),
/// turns it and cuts the five windows: the wheel's own volume. On a cast wheel the hub and spokes
/// are freeform, in no face Find All reads, and the faces' profile was the barrel alone (a car
/// rim, 2026-12-01: 34 % of the scan within 0.2 mm; 62 % from the section).
#[test]
fn a_spoked_wheel_is_revolved_from_its_section_through_a_spoke() {
    let mut part = Session::default();
    run(&mut part, "solid.cylinder", json!({"radius": 100, "height": 60, "body_name": "Wheel"}));
    run(&mut part, "solid.cylinder", json!({"radius": 94, "height": 60, "operation": "cut", "targets": ["Wheel"]}));
    run(&mut part, "solid.cylinder", json!({"radius": 95, "height": 8, "base": [0, 0, 26], "operation": "join", "targets": ["Wheel"]}));
    run(&mut part, "solid.cylinder", json!({"radius": 25, "height": 24, "base": [0, 0, 18], "operation": "join", "targets": ["Wheel"]}));
    run(&mut part, "solid.cylinder", json!({"radius": 10, "height": 60, "operation": "cut", "targets": ["Wheel"]}));
    run(
        &mut part,
        "solid.box",
        json!({"corner": [45, -12, 20], "length": 30, "width": 24, "height": 20, "operation": "cut", "targets": ["Wheel"], "name": "Window"}),
    );
    run(&mut part, "solid.pattern.circular", json!({"features": ["Window"], "axis": "Z", "count": 5}));
    let expected = volume(&part, "Wheel");
    let (mut s, scan) = scanned(&part, "Wheel", 2, "spoked-wheel");
    run(&mut s, "scan.find_all", json!({}));
    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["spokes"]["count"].as_u64(), Some(5), "{read}");
    let made = run(&mut s, "scan.revolve_it", json!({}));
    assert!(made["note"].as_str().is_some_and(|n| n.contains("section through a spoke")), "{made}");
    assert_eq!(made["count"].as_u64(), Some(5), "five windows cut: {made}");
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.02 * expected, "{v} against {expected}");
}

/// The same wheel's bolt pattern, read in one step with no Find All: six stud holes Ø 18.5 on a
/// 139.7 circle about the axis, and the bore Ø 60 at its middle; with a point on the disc's face,
/// along that face's normal, and the face flat. Along X nothing is seen through the wheel.
#[test]
fn a_wheels_bolt_pattern_is_read_off_its_scan() {
    let mut part = Session::default();
    run(&mut part, "solid.cylinder", json!({"radius": 250, "height": 6, "body_name": "Wheel"}));
    run(&mut part, "solid.cylinder", json!({"radius": 50, "height": 20, "base": [0, 0, 6], "operation": "join", "targets": ["Wheel"]}));
    run(&mut part, "solid.cylinder", json!({"radius": 30, "height": 26, "operation": "cut", "targets": ["Wheel"]}));
    run(
        &mut part,
        "solid.cylinder",
        json!({"base": [69.85, 0, 0], "radius": 9.25, "height": 6, "operation": "cut", "targets": ["Wheel"], "name": "Stud"}),
    );
    run(&mut part, "solid.pattern.circular", json!({"features": ["Stud"], "axis": "Z", "count": 6}));
    let (mut s, _) = scanned(&part, "Wheel", 1, "wheel-bolt-pattern");
    let before = s.doc.clone();
    let read = run(&mut s, "scan.bolt_pattern", json!({}));
    let number = |v: &Value| v.as_f64().unwrap_or_else(|| panic!("{read}"));
    assert_eq!(read["count"], 6, "{read}");
    assert!((number(&read["pcd"]) - 139.7).abs() < 0.1, "{read}");
    assert!((number(&read["hole_diameter"]) - 18.5).abs() < 0.1, "{read}");
    assert!(number(&read["hole_diameter_most"]) - number(&read["hole_diameter_least"]) < 0.1, "{read}");
    assert!(number(&read["off_circle"]) < 0.1 && number(&read["off_even"]) < 0.2, "{read}");
    assert!(number(&read["direction"][2]).abs() > 0.999, "along the wheel's axis: {read}");
    assert!(number(&read["middle"][0]).det_hypot(number(&read["middle"][1])) < 0.1, "about the axis: {read}");
    assert!((number(&read["bore"]["diameter"]) - 60.0).abs() < 0.1 && number(&read["bore_off"]) < 0.1, "{read}");
    assert!(read.get("face").is_none() && read.get("others").is_none(), "{read}");
    assert_eq!(s.doc, before, "it changes nothing");
    // A point on the disc's face: along its normal, the same pattern, and the face flat.
    let faced = run(&mut s, "scan.bolt_pattern", json!({"point": [150, 0, 6]}));
    assert_eq!(faced["count"], 6, "{faced}");
    assert!((faced["pcd"].as_f64().unwrap() - 139.7).abs() < 0.1, "{faced}");
    assert!(faced["face"]["normal"][2].as_f64().unwrap().abs() > 0.999 && faced["face"]["rms"].as_f64().unwrap() < 0.01, "{faced}");
    let e = s.execute("scan.bolt_pattern", &json!({"direction": "X"})).unwrap_err().to_string();
    assert!(e.contains("no three round holes"), "{e}");
    let e = s.execute("scan.bolt_pattern", &json!({"direction": "Z", "point": [150, 0, 6]})).unwrap_err().to_string();
    assert!(e.contains("not both"), "{e}");
    let e = s.execute("scan.bolt_pattern", &json!({"direction": [0, 0, 0]})).unwrap_err().to_string();
    assert!(e.contains("`direction`"), "{e}");
}

/// The faces a flange mates by, read off its scan: a plate 80 × 60 × 8 with four bolt holes Ø 6.6
/// through it at its corners, 10 in from each edge, a blind hole Ø 5, 4 deep, in its top at the
/// middle, and a hole Ø 7 through it at (40, 10) leaning 14° from the top's normal (the most a hole may lean
/// is 15°). Its top face
/// holds six round holes: the four one size, Ø 6.6, each reading within a tenth of it, their
/// middles on the face where they were drilled, on a circle through the rectangle's corners (the
/// diagonal, √(60² + 40²) = 72.11 across); the blind one, seen in the face though not through the
/// plate, a size of its own; and the leaning one, its way through seen along the normal narrower
/// than itself and not round (two circles 8 × tan 14° = 2.0 mm apart: a lens 0.64 of the circle
/// round it, where a round hole fills 0.75), read by its wall: Ø 7, its middle on the face where
/// it was drilled (within 0.2 mm), its axis the way it was drilled (within 1.5°, as a wall read off a
/// scan gives it). The bottom face holds
/// the four and the leaning one. Nothing is changed.
#[test]
fn a_flanges_mating_faces_and_their_holes_are_read_off_its_scan() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 80, "width": 60, "height": 8, "body_name": "Flange"}));
    for (x, y) in [(10, 10), (70, 10), (10, 50), (70, 50)] {
        run(&mut part, "solid.hole", json!({"position": [x, y, 8], "diameter": 6.6, "targets": ["Flange"]}));
    }
    run(&mut part, "solid.hole", json!({"position": [40, 30, 8], "diameter": 5, "depth": 4, "targets": ["Flange"]}));
    let lean = 14f64.to_radians();
    run(
        &mut part,
        "solid.hole",
        json!({"position": [40, 10, 8], "diameter": 7, "direction": [lean.det_sin(), 0.0, -lean.det_cos()], "targets": ["Flange"]}),
    );
    let (mut s, scan) = scanned(&part, "Flange", 1, "flange-mating");
    let before = s.doc.clone();
    let read = run(&mut s, "scan.mating", json!({}));
    assert_eq!(read["body"], json!(scan), "{read}");
    let faces = read["faces"].as_array().unwrap_or_else(|| panic!("{read}"));
    let number = |v: &Value| v.as_f64().unwrap_or_else(|| panic!("{read}"));
    let top = faces.iter().find(|f| number(&f["normal"][2]) > 0.999).unwrap_or_else(|| panic!("the top face: {read}"));
    assert_eq!(top["hole_count"], 6, "{top}");
    let sizes = top["sizes"].as_array().unwrap();
    assert_eq!(sizes.len(), 3, "{top}");
    assert!((number(&sizes[0]["diameter"]) - 5.0).abs() < 0.1 && sizes[0]["count"] == 1, "the blind hole: {top}");
    assert!((number(&sizes[1]["diameter"]) - 6.6).abs() < 0.1 && sizes[1]["count"] == 4, "the bolt holes: {top}");
    assert!(number(&sizes[1]["most_deviation"]) < 0.1, "{top}");
    assert!((number(&sizes[2]["diameter"]) - 7.0).abs() < 0.1 && sizes[2]["count"] == 1, "the leaning hole: {top}");
    assert!(
        top["holes"].as_array().unwrap().iter().any(|h| (number(&h["middle"][0]) - 40.0).det_hypot(number(&h["middle"][1]) - 10.0) < 0.2
            && number(&h["axis"][0]) * lean.det_sin() - number(&h["axis"][2]) * lean.det_cos() > 1.5f64.to_radians().det_cos()),
        "the leaning hole at (40, 10) within 0.2 mm, its axis within 1.5° of the way it was drilled: {top}"
    );
    for (x, y) in [(10.0, 10.0), (70.0, 10.0), (10.0, 50.0), (70.0, 50.0), (40.0, 30.0)] {
        assert!(
            top["holes"].as_array().unwrap().iter().any(|h| (number(&h["middle"][0]) - x).det_hypot(number(&h["middle"][1]) - y) < 0.1
                && (number(&h["middle"][2]) - 8.0).abs() < 0.1
                && number(&h["axis"][2]) < -0.999),
            "a hole at ({x}, {y}) on the face, its axis down: {top}"
        );
    }
    assert_eq!(top["pattern"]["count"], 4, "{top}");
    assert!((number(&top["pattern"]["pcd"]) - 72.11).abs() < 0.1, "{top}");
    assert!(number(&top["flatness"]) < 0.01, "{top}");
    let bottom = faces.iter().find(|f| number(&f["normal"][2]) < -0.999).unwrap_or_else(|| panic!("the bottom face: {read}"));
    assert_eq!(bottom["hole_count"], 5, "{bottom}");
    assert_eq!(s.doc, before, "it changes nothing");
}

/// A block 40 × 30 × 10 with its four upright edges rounded R 5: Find All finds its two ends,
/// four sides and four rounds; Reconstruct reads one prism, and Extrude from Scan builds it back as a
/// sketch of lines and arcs extruded, the part's own volume.
#[test]
fn a_rounded_block_is_extruded_back_from_its_scan() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.fillet", json!({"edges": [[0, 0, 5], [40, 0, 5], [40, 30, 5], [0, 30, 5]], "radius": 5}));
    let expected = (1200.0 - (4.0 - std::f64::consts::PI) * 25.0) * 10.0;
    // A mesh of curved faces holds a little less than they do.
    assert!((volume(&part, &body) - expected).abs() < 1e-3 * expected, "{}", volume(&part, &body));
    let (mut s, scan) = scanned(&part, &body, 3, "block");

    let found = run(&mut s, "scan.find_all", json!({}));
    assert_eq!(found["shown"], true);
    let kinds: Vec<&str> = found["shapes"].as_array().unwrap().iter().map(|f| f["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds.iter().filter(|k| **k == "plane").count(), 6, "{found}");
    assert_eq!(kinds.iter().filter(|k| **k == "cylinder").count(), 4, "{found}");
    assert!(found["in_shapes"].as_f64().unwrap() > 0.99, "{found}");
    assert!(s.scan_shapes.as_ref().is_some_and(|k| k.shown && k.current(&s)));
    // `limit`: the largest shapes only, with their own numbers, and how many were left out.
    let few = run(&mut s, "scan.find_all", json!({"limit": 3}));
    let all = found["shapes"].as_array().unwrap();
    let mut largest: Vec<&Value> = all.iter().collect();
    largest.sort_by(|a, b| b["area"].as_f64().unwrap().total_cmp(&a["area"].as_f64().unwrap()));
    assert_eq!(few["shapes"].as_array().unwrap().iter().collect::<Vec<_>>(), largest[..3].to_vec(), "{few}");
    assert_eq!(few["more_shapes"].as_u64(), Some(all.len() as u64 - 3), "{few}");
    assert!(found.get("more_shapes").is_none(), "nothing left out without a limit: {found}");
    assert!(s.execute("scan.find_all", &json!({"limit": 0})).is_err_and(|e| e.to_string().contains("`limit`")));

    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["prisms"].as_array().unwrap().len(), 1, "{read}");
    assert!((read["prisms"][0]["depth"].as_f64().unwrap() - 10.0).abs() < 0.05, "{read}");
    assert_eq!(read["proposals"][0]["command"], "scan.extrude_it", "{read}");

    let built = run(&mut s, "scan.extrude_it", json!({}));
    assert_eq!((built["lines"].as_u64(), built["arcs"].as_u64()), (Some(4), Some(4)), "{built}");
    assert_eq!(built["operation"], "new");
    let solid = built["solid"].as_str().unwrap().to_owned();
    assert_eq!(solid, format!("{scan} Reconstructed"));
    let v = volume(&s, &solid);
    assert!((v - expected).abs() < 0.005 * expected, "{v} against {expected}");
    // Its profile is dimensioned from the sketch's origin, as one drawn by hand: nothing free.
    let profile = run(&mut s, "sketch.inspect", json!({"sketch": built["sketch"].clone()}));
    assert_eq!(profile["dof"].as_u64(), Some(0), "{profile}");
    // Its sizes read as designed and placed from the part's origin: the straight sides 30 and 20,
    // the rounds R 5, the corners at whole millimetres from the origin, each with its measure.
    let sizes: Vec<f64> = s
        .doc
        .params
        .iter()
        .filter(|q| q.model && q.comment.starts_with("measured "))
        .map(|q| s.doc.eval(&q.expr, solidcraft_doc::expr::Kind::Length).unwrap())
        .collect();
    for size in [30.0, 20.0, 5.0] {
        assert!(sizes.iter().any(|v| (v - size).abs() < 1e-9), "{size} in {sizes:?}");
    }
    assert!(sizes.iter().all(|v| (v - v.round()).abs() < 1e-9), "{sizes:?}");
    // One undo takes it all back; the shapes found stay, the scan being as it was.
    run(&mut s, "edit.undo", json!({}));
    assert!(s.model.state().body(&solid).is_none());
    assert!(s.scan_shapes.as_ref().is_some_and(|k| k.current(&s)));
    // Taking the colouring away keeps nothing shown.
    let off = run(&mut s, "scan.find_all", json!({"show": false}));
    assert_eq!(off["shown"], false);
    assert!(s.scan_shapes.as_ref().is_some_and(|k| !k.shown));
}

/// Scan to CAD runs the whole route in one command: the block with rounded corners comes out
/// built, its steps listed with their fit verdicts, the verdict read, and one undo takes it all
/// back. A scan it cannot build says so in `next` instead of failing.
#[test]
fn scan_to_cad_builds_the_part_in_one_command_and_says_whether_it_is_done() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.fillet", json!({"edges": [[0, 0, 5], [40, 0, 5], [40, 30, 5], [0, 30, 5]], "radius": 5}));
    let expected = (1200.0 - (4.0 - std::f64::consts::PI) * 25.0) * 10.0;
    let (mut s, scan) = scanned(&part, &body, 3, "block");

    let done = run(&mut s, "scan.to_cad", json!({"square": false}));
    let solid = format!("{scan} Reconstructed");
    assert_eq!(done["solid"], json!(solid), "{done}");
    assert!(done["kept"].as_u64().is_some_and(|k| k >= 1), "{done}");
    let steps = done["steps"].as_array().unwrap();
    assert!(steps.iter().any(|st| st["command"] == "scan.extrude_it" && st["kept"] == true && st["verdict"].is_string()), "{done}");
    assert!(done["verdict"]["verdict"].is_string(), "{done}");
    // The verdict is kept for the agent chat's card, read on the design as it is now.
    let kept = s.scan_verdict.clone().expect("a verdict is kept");
    assert!(kept.current(&s), "read on the design as it is now");
    assert_eq!(kept.reply, done["verdict"]);
    assert!(done["next"].as_str().is_some_and(|n| n.contains(&solid)), "{done}");
    let v = volume(&s, &solid);
    assert!((v - expected).abs() < 0.01 * expected, "{v} against {expected}");
    // One region of it on its own: a patch brushed on the top face reads as a plane facing up, the
    // model on it within the tolerance; with the map taken away the reading has no deviation.
    run(&mut s, "scan.select", json!({"body": scan, "brush": {"points": [[20, 15, 10]], "radius": "6 mm"}}));
    let read = run(&mut s, "scan.deviation", json!({"scan": scan, "body": solid, "selected": true}));
    let region = &read["region"];
    assert!(region["area"].as_f64().is_some_and(|a| (60.0..160.0).contains(&a)), "{region}");
    let top = &region["shapes"][0];
    assert!(
        top["kind"] == "plane" && top["share"].as_f64().is_some_and(|x| x > 0.9) && top["normal"][2].as_f64().is_some_and(|z| z.abs() > 0.99),
        "{region}"
    );
    assert!(region["deviation"]["within"].as_f64().is_some_and(|w| w > 0.95), "{region}");
    run(&mut s, "scan.deviation", json!({"show": false}));
    let later = crate::cmd::scan::select::region_reading(&s).expect("still selected");
    assert!(later.get("deviation").is_none() && later.get("shapes").is_some(), "{later}");
    run(&mut s, "scan.select", json!({"body": scan, "none": true}));
    assert!(crate::cmd::scan::select::region_reading(&s).is_none(), "nothing selected");

    run(&mut s, "edit.undo", json!({}));
    assert!(s.model.state().body(&solid).is_none(), "one undo step");

    assert!(s.execute("scan.to_cad", &json!({"rest": 21})).is_err_and(|e| e.to_string().contains("`rest`")));
    assert!(s.execute("scan.to_cad", &json!({"tolerance": -1})).is_err_and(|e| e.to_string().contains("`tolerance`")));
}

/// Known Size: a size measured on the part against the scan's. The block's 10 mm thickness
/// given as 10.1 reads the scan 1 % small; applied, the scan is scaled and then agrees. A size
/// far off is refused (a wrong pick or unit, not a scale error), and a rounded corner's diameter
/// reads as a round's.
#[test]
fn a_size_measured_on_the_part_checks_and_scales_the_scan() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.fillet", json!({"edges": [[0, 0, 5], [40, 0, 5], [40, 30, 5], [0, 30, 5]], "radius": 5}));
    let (mut s, scan) = scanned(&part, &body, 3, "block");
    let between = json!([[20, 15, 10], [20, 15, 0]]);
    let read = run(&mut s, "scan.known_size", json!({"scan": scan, "between": between, "value": 10.1}));
    assert!((read["measured"].as_f64().unwrap() - 10.0).abs() < 0.02, "{read}");
    assert!((read["off"].as_f64().unwrap() + 0.0099).abs() < 0.002 && read["applied"] == false, "{read}");
    let applied = run(&mut s, "scan.known_size", json!({"scan": scan, "between": between, "value": 10.1, "apply": true}));
    assert_eq!(applied["applied"], true, "{applied}");
    let again = run(&mut s, "scan.known_size", json!({"scan": scan, "between": between, "value": 10.1}));
    assert!(again["off"].as_f64().unwrap().abs() < 0.001, "the scan agrees now: {again}");
    // Twice the size: not a scale error; nothing changes.
    let far = s.execute("scan.known_size", &json!({"scan": scan, "between": between, "value": 20.2, "apply": true})).unwrap_err().to_string();
    assert!(far.contains("more than a scanner's scale error"), "{far}");
    // A rounded corner, R 5: Ø 10 (scaled 1 % with the scan).
    let corner = 5.0 - 5.0 * std::f64::consts::FRAC_1_SQRT_2;
    let round = run(&mut s, "scan.known_size", json!({"scan": scan, "diameter": [corner, corner, 5], "value": 10.1}));
    assert!((round["measured"].as_f64().unwrap() - 10.1).abs() < 0.15, "{round}");
    let neither = s.execute("scan.known_size", &json!({"scan": scan, "value": 10})).unwrap_err().to_string();
    assert!(neither.contains("give `between`"), "{neither}");
}

/// A scan with no true scale (here twice the part's size, as a phone's can be) is scaled by a size measured on the part and a
/// second one that checks it. One size alone is refused beyond 5 %, and says to give a second. With the second, read before
/// anything is scaled: it agrees (the end to end length scaled by the thickness's factor is the length measured), and `apply`
/// scales the scan to an eighth of its volume. A second size that disagrees refuses it, and nothing is scaled.
#[test]
fn a_second_size_lets_a_scan_with_no_true_scale_be_scaled_by_more_than_five_percent() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.fillet", json!({"edges": [[0, 0, 5], [40, 0, 5], [40, 30, 5], [0, 30, 5]], "radius": 5}));
    let (mut s, scan) = scanned(&part, &body, 3, "block-twice");
    run(&mut s, "solid.scale", json!({"bodies": [scan], "factor": 2.0, "origin": [0, 0, 0]}));
    let (thickness, ends) = (json!([[40, 30, 20], [40, 30, 0]]), json!([[0, 30, 10], [80, 30, 10]]));
    let before = volume(&s, &scan);

    let alone = run_err(&mut s, "scan.known_size", json!({"scan": scan, "between": thickness, "value": 10, "apply": true}));
    assert!(alone.contains("more than a scanner's scale error") && alone.contains("`check`"), "{alone}");

    let read = run(&mut s, "scan.known_size", json!({"scan": scan, "between": thickness, "value": 10, "check": {"between": ends, "value": 40}}));
    assert!((read["factor"].as_f64().unwrap() - 0.5).abs() < 0.01 && read["applied"] == false, "{read}");
    assert_eq!(read["check"]["agrees"], true, "{read}");
    assert!((read["check"]["predicted"].as_f64().unwrap() - 40.0).abs() < 0.2, "{read}");

    let disagrees = run_err(
        &mut s,
        "scan.known_size",
        json!({"scan": scan, "between": thickness, "value": 10, "check": {"between": ends, "value": 50}, "apply": true}),
    );
    assert!(disagrees.contains("does not agree") && disagrees.contains("nothing was scaled"), "{disagrees}");
    assert_eq!(volume(&s, &scan), before, "a refusal scales nothing");
    // An allowance above the most (0.1) is refused: a loose check would pass a wrong reading.
    let loose = run_err(
        &mut s,
        "scan.known_size",
        json!({"scan": scan, "between": thickness, "value": 10, "check": {"between": ends, "value": 50}, "check_within": 0.25}),
    );
    assert!(loose.contains("`check_within`"), "{loose}");

    let applied = run(
        &mut s,
        "scan.known_size",
        json!({"scan": scan, "between": thickness, "value": 10, "check": {"between": ends, "value": 40}, "apply": true}),
    );
    assert_eq!(applied["applied"], true, "{applied}");
    assert!((volume(&s, &scan) / before - 0.125).abs() < 0.001, "scaled by a half in each direction");
    // About its middle, (40, 30, 10): the same faces are now 10 and 40 apart.
    let (thickness, ends) = (json!([[40, 30, 15], [40, 30, 5]]), json!([[20, 30, 10], [60, 30, 10]]));
    let again = run(&mut s, "scan.known_size", json!({"scan": scan, "between": thickness, "value": 10, "check": {"between": ends, "value": 40}}));
    assert!(again["off"].as_f64().unwrap().abs() < 0.002 && again["check"]["agrees"] == true, "{again}");
}

/// Regions the user marks: a region kept from a selection with its extent; "ignore" leaves its
/// part of the scan out of the verdict's share (a boss the model does not have, read worn), "keep"
/// (don't touch) stops an agent rewriting the scan there, and the plan says what the model is for.
#[test]
fn regions_marked_by_the_user_steer_the_verdict_and_what_an_agent_may_change() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.cylinder", json!({"radius": 5, "height": 8, "base": [20, 15, 10], "operation": "join"}));
    let (mut s, scan) = scanned(&part, &body, 3, "bossed");
    // The model: the block without its boss.
    let model = run(&mut s, "solid.box", json!({"length": 40, "width": 30, "height": 10}))["created_bodies"][0].as_str().unwrap().to_owned();
    let before = run(&mut s, "scan.verdict", json!({"scan": scan, "model": model}));
    let w0 = before["scan_within"].as_f64().unwrap();

    // The boss, selected and marked to ignore: the verdict reads the rest.
    run(&mut s, "scan.select", json!({"body": scan, "brush": {"points": [[20, 15, 18]], "radius": "9 mm"}}));
    let plan = run(&mut s, "scan.plan_region", json!({"scan": scan, "name": "Boss", "selected": true, "role": "ignore"}));
    let boss = &plan["regions"][0];
    assert!(boss["role"] == "ignore" && boss["state"] == "skipped" && boss["selection"] == "Region Boss", "{plan}");
    let after = run(&mut s, "scan.verdict", json!({"scan": scan, "model": model}));
    let w1 = after["scan_within"].as_f64().unwrap();
    assert!(w1 > w0 + 0.02 && w1 > 0.97, "ignoring the boss: {w0} -> {w1}");

    // Don't touch: a corner kept; rewriting the scan is refused to an agent, a selection apart from it is not.
    run(&mut s, "scan.select", json!({"body": scan, "brush": {"points": [[0, 0, 10]], "radius": "4 mm"}}));
    run(&mut s, "scan.plan_region", json!({"scan": scan, "name": "Corner", "selected": true, "role": "keep"}));
    let why = crate::cmd::scan::plan::kept_from_agent(&s, "scan.denoise", &json!({"body": scan})).expect("refused");
    assert!(why.contains("`Corner`") && why.contains("don't touch"), "{why}");
    assert!(
        crate::cmd::scan::plan::kept_from_agent(&s, "scan.denoise", &json!({"body": scan, "selected": true})).is_some(),
        "the corner is selected"
    );
    run(&mut s, "scan.select", json!({"body": scan, "brush": {"points": [[40, 30, 10]], "radius": "4 mm"}}));
    assert_eq!(crate::cmd::scan::plan::kept_from_agent(&s, "scan.denoise", &json!({"body": scan, "selected": true})), None, "apart from it");
    assert_eq!(crate::cmd::scan::plan::kept_from_agent(&s, "scan.find_all", &json!({})), None, "reading is not changing");

    // What the model is for, and a size held.
    let plan = run(&mut s, "scan.plan", json!({"scan": scan, "purpose": "replacement"}));
    assert_eq!(plan["purpose"], "replacement", "{plan}");
    let plan = run(&mut s, "scan.plan_region", json!({"scan": scan, "name": "Height", "at": [20, 15, 10], "hold": 10}));
    let height = plan["regions"].as_array().unwrap().iter().find(|r| r["name"] == "Height").unwrap();
    assert!(height["role"] == "hold" && height["hold"] == 10.0, "{plan}");
    assert!(s.execute("scan.plan", &json!({"scan": scan, "purpose": "spare"})).is_err());
    assert!(s.execute("scan.plan_region", &json!({"scan": scan, "name": "X", "at": [0, 0, 0], "role": "hold"})).is_err(), "hold needs a size");
}

/// A region's extent follows the scan through a clean-up: the boss marked to ignore is still left
/// out of the verdict after the scan is reduced to half its triangles (the kept selection is
/// laid on the new ones, in Reduce's own undo step). An extent that could not follow (here made
/// stale by hand) is said, not dropped in silence: the verdict names the region and judges it
/// with the rest, and a don't-touch region whose extent is stale is no longer assumed apart
/// from a selection.
#[test]
fn a_regions_extent_follows_the_scan_through_a_clean_up_and_a_stale_one_is_said() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.cylinder", json!({"radius": 5, "height": 8, "base": [20, 15, 10], "operation": "join"}));
    let (mut s, scan) = scanned(&part, &body, 3, "carried");
    let model = run(&mut s, "solid.box", json!({"length": 40, "width": 30, "height": 10}))["created_bodies"][0].as_str().unwrap().to_owned();
    let whole = run(&mut s, "scan.verdict", json!({"scan": scan, "model": model}))["scan_within"].as_f64().unwrap();
    run(&mut s, "scan.select", json!({"body": scan, "brush": {"points": [[20, 15, 18]], "radius": "9 mm"}}));
    run(&mut s, "scan.plan_region", json!({"scan": scan, "name": "Boss", "selected": true, "role": "ignore"}));
    run(&mut s, "scan.select", json!({"body": scan, "brush": {"points": [[0, 0, 10]], "radius": "4 mm"}}));
    run(&mut s, "scan.plan_region", json!({"scan": scan, "name": "Corner", "selected": true, "role": "keep"}));
    let ignored = run(&mut s, "scan.verdict", json!({"scan": scan, "model": model}))["scan_within"].as_f64().unwrap();
    assert!(ignored > whole + 0.02 && ignored > 0.97, "ignoring the boss: {whole} -> {ignored}");
    let count = |s: &Session| s.model.state().body(&scan).and_then(|b| b.body.triangle_mesh().map(|(_, t)| t.len())).unwrap();
    let kept_of = |s: &Session| s.doc.scan_selections.iter().map(|k| k.of()).collect::<Vec<usize>>();
    let before = count(&s);
    assert_eq!(kept_of(&s), vec![before, before]);

    // Reduced: the triangles are other ones, the regions the same places.
    run(&mut s, "scan.reduce", json!({"body": scan, "ratio": 0.5}));
    let after = count(&s);
    assert!(after < before * 6 / 10, "{before} -> {after}");
    assert_eq!(kept_of(&s), vec![after, after], "the kept selections are of the scan as it is now");
    let v = run(&mut s, "scan.verdict", json!({"scan": scan, "model": model}));
    assert!(!v["issues"].to_string().contains("region_stale"), "{v}");
    let reduced = v["scan_within"].as_f64().unwrap();
    assert!(reduced > whole + 0.02 && reduced > 0.97, "the boss is still ignored after the reduction: {whole}, {ignored} -> {reduced}");
    // The corner is still known: a selection apart from it may be changed, one on it not.
    run(&mut s, "scan.select", json!({"body": scan, "brush": {"points": [[40, 30, 10]], "radius": "4 mm"}}));
    assert_eq!(crate::cmd::scan::plan::kept_from_agent(&s, "scan.denoise", &json!({"body": scan, "selected": true})), None, "apart from it");
    run(&mut s, "scan.select", json!({"body": scan, "brush": {"points": [[0, 0, 10]], "radius": "4 mm"}}));
    assert!(crate::cmd::scan::plan::kept_from_agent(&s, "scan.denoise", &json!({"body": scan, "selected": true})).is_some(), "on the corner");

    // One undo step takes the reduction and the carried selections back together.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((count(&s), kept_of(&s)), (before, vec![before, before]));
    run(&mut s, "edit.redo", json!({}));
    assert_eq!((count(&s), kept_of(&s)), (after, vec![after, after]));

    // Extents that did not follow (kept of a scan with other triangles): said, and nothing assumed.
    for k in &mut s.doc_mut().scan_selections {
        k.triangles += 1;
    }
    let v = run(&mut s, "scan.verdict", json!({"scan": scan, "model": model}));
    let issues = v["issues"].to_string();
    assert!(issues.contains("region_stale") && issues.contains("`Boss`") && issues.contains("mark it again"), "{v}");
    let stale = v["scan_within"].as_f64().unwrap();
    assert!(stale < reduced - 0.02, "the boss is judged with the rest: {reduced} -> {stale}");
    run(&mut s, "scan.select", json!({"body": scan, "brush": {"points": [[40, 30, 10]], "radius": "4 mm"}}));
    assert!(
        crate::cmd::scan::plan::kept_from_agent(&s, "scan.denoise", &json!({"body": scan, "selected": true})).is_some(),
        "a stale don't-touch extent is not assumed apart from the selection"
    );
}

/// A size held on the scan is placed where it is (a boss: its diameter; the block's top and
/// bottom: the distance between) and the verdict measures it on the model's exact faces: a boss
/// built 10.4 wide fails "holds 10", one built 10 passes.
#[test]
fn a_held_size_is_placed_off_the_scan_and_checked_on_the_model() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.cylinder", json!({"radius": 5, "height": 8, "base": [20, 15, 10], "operation": "join"}));
    let (mut s, scan) = scanned(&part, &body, 3, "held");
    // The boss's wall selected: its diameter held at 10.
    run(&mut s, "scan.select", json!({"body": scan, "brush": {"points": [[25, 15, 14]], "radius": "2.5 mm"}}));
    let plan = run(&mut s, "scan.plan_region", json!({"scan": scan, "name": "Boss", "selected": true, "role": "hold", "hold": 10}));
    let boss = plan["regions"].as_array().unwrap().iter().find(|r| r["name"] == "Boss").unwrap().clone();
    assert_eq!(boss["hold_at"].as_array().map(Vec::len), Some(1), "a round face: one point: {plan}");
    assert!(s.scan_shapes.as_ref().is_some_and(|k| !k.shown), "Find All read the scan to place it, not shown");
    // The block's top and bottom, selected together: its thickness held at 10.
    run(&mut s, "scan.select", json!({"body": scan, "brush": {"points": [[5, 5, 10]], "radius": "3 mm"}}));
    run(&mut s, "scan.select", json!({"body": scan, "mode": "add", "brush": {"points": [[5, 5, 0]], "radius": "3 mm"}}));
    let debug = crate::cmd::scan::select::region_reading(&s);
    let plan = run(&mut s, "scan.plan_region", json!({"scan": scan, "name": "Thickness", "selected": true, "role": "hold", "hold": 10}));
    let thick = plan["regions"].as_array().unwrap().iter().find(|r| r["name"] == "Thickness").unwrap().clone();
    assert_eq!(thick["hold_at"].as_array().map(Vec::len), Some(2), "two opposite faces: {debug:?}");

    let mark = s.checkpoint();
    let wide = run(&mut s, "solid.box", json!({"length": 40, "width": 30, "height": 10}))["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut s, "solid.cylinder", json!({"radius": 5.2, "height": 8, "base": [20, 15, 10], "operation": "join"}));
    let v = run(&mut s, "scan.verdict", json!({"scan": scan, "model": wide}));
    let issues = v["issues"].to_string();
    assert!(v["verdict"] == "not_done" && issues.contains("hold_off") && issues.contains("10.400"), "{v}");
    assert!(!issues.contains("`Thickness`"), "the thickness is held: {v}");
    s.restore_checkpoint(mark).unwrap();
    let right = run(&mut s, "solid.box", json!({"length": 40, "width": 30, "height": 10}))["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut s, "solid.cylinder", json!({"radius": 5, "height": 8, "base": [20, 15, 10], "operation": "join"}));
    let v = run(&mut s, "scan.verdict", json!({"scan": scan, "model": right}));
    assert!(!v["issues"].to_string().contains("hold_"), "both sizes held: {v}");
    // Given by hand: a point that is on no round face of the model says so.
    let plan = run(&mut s, "scan.plan_region", json!({"scan": scan, "name": "Nowhere", "at": [5, 5, 10], "hold": 3, "hold_at": [[5, 5, 10]]}));
    assert!(plan["regions"].to_string().contains("Nowhere"));
    let v = run(&mut s, "scan.verdict", json!({"scan": scan, "model": right}));
    assert!(v["issues"].to_string().contains("hold_unmeasured"), "{v}");
}

/// A block 40 × 30 × 10 with two holes Ø 8 through it: the prism's profile holds the holes as
/// circles inside its outline, and Extrude from Scan extrudes the outline with the holes open, not the
/// discs inside them as well.
#[test]
fn holes_through_a_prism_stay_open_when_it_is_extruded() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    for x in [10, 30] {
        run(&mut part, "solid.hole", json!({"position": [x, 15, 10], "diameter": 8}));
    }
    let expected = 40.0 * 30.0 * 10.0 - 2.0 * std::f64::consts::PI * 16.0 * 10.0;
    assert!((volume(&part, &body) - expected).abs() < 1e-3 * expected, "{}", volume(&part, &body));
    let (mut s, _) = scanned(&part, &body, 3, "holed-block");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["proposals"][0]["command"], "scan.extrude_it", "{read}");
    let built = run(&mut s, "scan.extrude_it", json!({}));
    let v = volume(&s, built["solid"].as_str().unwrap());
    assert!((v - expected).abs() < 0.005 * expected, "{v} against {expected}: {read} {built}");
}

/// A shaft stepped from R 20 (25 long) to R 12 (15 long) with three blind holes Ø 6 × 12 drilled
/// along the radius into the wider part: Reconstruct reads it as turned with a ring of holes;
/// Revolve from Scan builds the shaft, Cut Hole from Scan the first hole and Pattern from Scan the other two. (A plain
/// cylinder, with one round face, reads as a disc extruded.)
#[test]
fn a_drilled_shaft_is_revolved_cut_and_patterned_back_from_its_scan() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.cylinder", json!({"radius": 20, "height": 25}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.cylinder", json!({"radius": 12, "height": 15, "base": [0, 0, 25], "operation": "join", "targets": [body]}));
    run(
        &mut part,
        "solid.cylinder",
        json!({"radius": 3, "height": 13, "base": [21, 0, 12.5], "axis": [-1, 0, 0], "operation": "cut", "targets": [body], "name": "Hole"}),
    );
    run(&mut part, "solid.pattern.circular", json!({"features": ["Hole"], "axis": "Z", "count": 3}));
    let hole = std::f64::consts::PI * 9.0 * 12.0;
    let shaft = std::f64::consts::PI * (400.0 * 25.0 + 144.0 * 15.0);
    assert!((volume(&part, &body) - (shaft - 3.0 * hole)).abs() < 1e-3 * shaft, "{}", volume(&part, &body));
    let (mut s, scan) = scanned(&part, &body, 3, "shaft");

    let read = run(&mut s, "scan.reconstruct", json!({"body": scan}));
    assert!(read["turned"]["share"].as_f64().is_some_and(|share| share > 0.75), "{read}");
    let holes = read["holes"].as_array().unwrap();
    assert_eq!(holes.len(), 1, "the first of the ring, the rest by its pattern: {read}");
    assert_eq!(holes[0]["repeat"], 3, "{read}");
    assert_eq!(holes[0]["layout"], "circular", "{read}");
    assert!((holes[0]["diameter"].as_f64().unwrap() - 6.0).abs() < 0.05 && (holes[0]["depth"].as_f64().unwrap() - 12.0).abs() < 0.3, "{read}");
    let commands: Vec<&str> = read["proposals"].as_array().unwrap().iter().map(|p| p["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["scan.revolve_it", "scan.cut_it", "scan.pattern_it"], "{read}");

    let turned = run(&mut s, "scan.revolve_it", json!({}));
    let solid = turned["solid"].as_str().unwrap().to_owned();
    assert!((volume(&s, &solid) - shaft).abs() < 0.005 * shaft, "{} against {shaft}", volume(&s, &solid));
    run(&mut s, "scan.cut_it", json!({}));
    assert!((volume(&s, &solid) - (shaft - hole)).abs() < 0.005 * shaft, "{}", volume(&s, &solid));
    let patterned = run(&mut s, "scan.pattern_it", json!({}));
    assert_eq!(patterned["count"], 3);
    assert!((volume(&s, &solid) - (shaft - 3.0 * hole)).abs() < 0.005 * shaft, "{}", volume(&s, &solid));
}

/// With no scan, or nothing built yet, the tools say what to do first.
#[test]
fn reconstructs_tools_say_what_comes_first() {
    let mut s = Session::default();
    let none = s.execute("scan.find_all", &json!({})).unwrap_err().to_string();
    assert!(none.contains("no scan"), "{none}");
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 20, "width": 20, "height": 20}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    let (mut s, _) = scanned(&part, &body, 3, "first");
    let cut = s.execute("scan.cut_it", &json!({})).unwrap_err().to_string();
    assert!(cut.contains("no round hole"), "{cut}");
    let beyond = s.execute("scan.extrude_it", &json!({"prism": 9})).unwrap_err().to_string();
    assert!(beyond.contains("`prism` is 0 to"), "{beyond}");
}

/// Find All computed on a copy of the design, as the window computes it beside itself, comes
/// back with the copy: the design colours the scan by it and Reconstruct reads it again for
/// nothing; a later copy starts with it.
#[test]
fn find_all_computed_on_a_copy_comes_back_with_it() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 20, "width": 20, "height": 20}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    let (mut s, _) = scanned(&part, &body, 3, "copy");
    assert!(s.scan_shapes.is_none());
    let prepared = s.scratch().compute_commands(&[("scan.find_all".into(), json!({}))], None).unwrap();
    s.accept_commands(prepared).unwrap();
    let found = s.scan_shapes.clone().expect("what Find All read is kept");
    assert!(found.shown && found.current(&s));
    assert!(s.scratch().scan_shapes.is_some_and(|k| std::sync::Arc::ptr_eq(&k, &found)), "a copy starts with it");
    // Reading again on a copy finds it current: the same, not read afresh.
    let prepared = s.scratch().compute_commands(&[("scan.reconstruct".into(), json!({}))], None).unwrap();
    s.accept_commands(prepared).unwrap();
    assert!(s.scan_shapes.is_some_and(|k| std::sync::Arc::ptr_eq(&k, &found)));
}

/// Reconstruct proposes only steps that can run in order: a hole is cut once a step before it
/// builds the body or the body is built already, and a turned part whose profile cannot be read
/// is not revolved. (On T-LESS's scans it proposed Cut Hole from Scan first, refused for want of a body.)
#[test]
fn reconstruct_proposes_no_cut_with_nothing_to_cut() {
    use solidcraft_scan::fit::Shape;
    use solidcraft_scan::reconstruct::{Axis, Face, Hole, Reading, Revolve};
    let hole = Hole { face: 0, mouth: Vec3::new(0.0, 0.0, 10.0), bottom: Vec3::ZERO, radius: 3.0, repeat: None, form: None };
    let mut reading = Reading {
        faces: vec![Face { shape: Shape::Cylinder { point: Vec3::ZERO, axis: Vec3::Z, radius: 3.0 }, area: 180.0 }],
        same: vec![0],
        in_shapes: 0.4,
        prisms: Vec::new(),
        unread_prisms: 0,
        revolve: None,
        partly_turned: None,
        spokes: None,
        turned_unread: None,
        repeats: Vec::new(),
        plans: Vec::new(),
        holes: vec![hole],
        rounds: Default::default(),
        fillets: Vec::new(),
        chamfers: Vec::new(),
        shell: None,
        size: 60.0,
        prism_repeats: Vec::new(),
        coil: None,
        thread: None,
        pipe: None,
        tubes: Vec::new(),
        loft: None,
    };
    assert!(super::proposals(&reading, false).is_empty());
    assert_eq!(super::proposals(&reading, true), vec![super::Proposal::Cut(0)]);
    reading.revolve = Some(Revolve { axis: Axis { point: Vec3::ZERO, direction: Vec3::Z }, members: vec![0], share: 1.0 });
    assert_eq!(super::proposals(&reading, false), vec![super::Proposal::Revolve, super::Proposal::Cut(0)]);
    reading.turned_unread = Some("a face between them is missing".into());
    assert!(super::proposals(&reading, false).is_empty());
}

/// A plain shaft R 20 × 40 with the same ring of holes at mid-height: one round face is a disc
/// extruded, so Extrude from Scan builds it, its holes' floors not ending it; then Cut Hole from Scan and Pattern from Scan.
#[test]
fn a_drilled_disc_is_extruded_cut_and_patterned_back_from_its_scan() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.cylinder", json!({"radius": 20, "height": 40}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(
        &mut part,
        "solid.cylinder",
        json!({"radius": 3, "height": 13, "base": [21, 0, 20], "axis": [-1, 0, 0], "operation": "cut", "targets": [body], "name": "Hole"}),
    );
    run(&mut part, "solid.pattern.circular", json!({"features": ["Hole"], "axis": "Z", "count": 3}));
    let (mut s, _) = scanned(&part, &body, 3, "disc");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert!(read.get("turned").is_none(), "{read}");
    let prisms = read["prisms"].as_array().unwrap();
    assert_eq!(prisms.len(), 1, "{read}");
    assert!((prisms[0]["depth"].as_f64().unwrap() - 40.0).abs() < 0.05, "{read}");
    let commands: Vec<&str> = read["proposals"].as_array().unwrap().iter().map(|p| p["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["scan.extrude_it", "scan.cut_it", "scan.pattern_it"], "{read}");
    let built = run(&mut s, "scan.extrude_it", json!({}));
    assert_eq!((built["lines"].as_u64(), built["arcs"].as_u64()), (Some(0), Some(2)), "one circle: {built}");
    let solid = built["solid"].as_str().unwrap().to_owned();
    let (shaft, hole) = (std::f64::consts::PI * 400.0 * 40.0, std::f64::consts::PI * 9.0 * 12.0);
    assert!((volume(&s, &solid) - shaft).abs() < 0.005 * shaft, "{}", volume(&s, &solid));
    assert_eq!(built["fit"]["verdict"], "first", "the first step makes the body: {built}");
    let cut = run(&mut s, "scan.cut_it", json!({}));
    assert_eq!(cut["fit"]["verdict"], "better", "a hole the scan has brings the body closer: {cut}");
    let pattern = run(&mut s, "scan.pattern_it", json!({}));
    assert_eq!(pattern["fit"]["verdict"], "better", "{pattern}");
    let before = pattern["fit"]["before"]["explained"].as_f64().unwrap();
    let after = pattern["fit"]["after"]["explained"].as_f64().unwrap();
    assert!(after > before && after > 0.95, "{pattern}");
    assert!((volume(&s, &solid) - (shaft - 3.0 * hole)).abs() < 0.005 * shaft, "{}", volume(&s, &solid));
    // The same hole cut again changes nothing.
    let again = run(&mut s, "scan.cut_it", json!({"hole": 0}));
    assert_eq!(again["fit"]["verdict"], "same", "{again}");
    // It left the body as it was, and says so: a step to take back.
    assert_eq!(again["fit"]["changed"], false, "{again}");
    assert!(again["fit"]["note"].as_str().is_some_and(|n| n.contains("built nothing")), "{again}");
    // No round to fillet is nothing to do, not a failure: the body is as it was, and a batch of
    // steps with Fillet All from Scan among them goes on.
    let before = volume(&s, &solid);
    let none = run(&mut s, "scan.fillet_it", json!({}));
    assert_eq!((none["changed"].as_bool(), none["fillets"].as_array().map(Vec::len)), (Some(false), Some(0)), "{none}");
    assert!(none["note"].as_str().is_some_and(|n| n.contains("reads no round")), "{none}");
    assert_eq!(none["fit"]["verdict"], "same", "{none}");
    assert_eq!(volume(&s, &solid), before);
    // The dialog's batch skips that same no-op, and the next independent command still applies.
    let batch = [("scan.fillet_it".into(), json!({})), ("solid.box".into(), json!({"length": 2, "width": 3, "height": 4}))];
    let prepared = s.scratch().compute_commands_apart(&batch, &[None, None]).unwrap();
    assert_eq!(prepared.left_out().len(), 1);
    assert_eq!(prepared.left_out()[0].0, "scan.fillet_it");
    assert!(prepared.left_out()[0].1.contains("left the model as it was"));
    let replies = s.accept_commands(prepared).unwrap();
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].0, "solid.box");
    assert_eq!(volume(&s, &solid), before);
}

/// A step that builds what the scan does not have is worse, measured both ways by area: a block
/// 40 × 30 × 10 rebuilt from its scan, then a boss R 5, 20 tall joined on top where the scan has
/// nothing. The scan is explained as well as before (the boss covers a little of the top), so read
/// one way the step was "same"; the boss's surface is far from the scan.
#[test]
fn a_boss_the_scan_does_not_have_reads_worse() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    let (mut s, scan) = scanned(&part, &body, 3, "boss");
    let built = run(&mut s, "scan.extrude_it", json!({}));
    let solid = built["solid"].as_str().unwrap().to_owned();
    let before = crate::cmd::scan::step_fit::sample(&s, &scan, &solid).unwrap();
    assert!(before.explained > 0.99 && before.added.is_some_and(|a| a < 0.01), "{before:?}");
    let top = s.model.state().body(&solid).and_then(|b| b.body.exact_bounds().ok()).map(|b| b.max.z).unwrap();
    let centre = s.model.state().body(&solid).and_then(|b| b.body.exact_bounds().ok()).map(|b| (b.min + b.max) * 0.5).unwrap();
    run(&mut s, "solid.cylinder", json!({"radius": 5, "height": 20, "base": [centre.x, centre.y, top], "operation": "join", "targets": [solid]}));
    let after = crate::cmd::scan::step_fit::sample(&s, &scan, &solid).unwrap();
    assert!((after.explained - before.explained).abs() < 0.03, "{before:?} {after:?}");
    assert!(after.added.unwrap() > 0.1, "{after:?}");
    assert_eq!(crate::cmd::scan::step_fit::verdict(Some(&before), &after), "worse", "{before:?} {after:?}");
}

/// A plan and the verdict on a block 40 × 30 × 10 rebuilt from its scan: the rebuild is met (with
/// no plan, said); a boss the scan does not have makes it not done (material not on the scan, the
/// place named as extra); a region added open keeps it not done until it is marked built by a
/// feature; the process sets the target; the verdict leaves the map shown as it was; one undo takes
/// a plan change back.
#[test]
fn a_scan_plan_and_its_verdict() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    let (mut s, scan) = scanned(&part, &body, 3, "plan");
    let built = run(&mut s, "scan.extrude_it", json!({}));
    let solid = built["solid"].as_str().unwrap().to_owned();
    let feature = built["feature"].as_str().map(str::to_owned).unwrap_or_else(|| s.doc.features.last().unwrap().name.clone());
    assert!(s.scan_deviation.is_none());
    let v = run(&mut s, "scan.verdict", json!({"model": solid}));
    assert_eq!(v["verdict"], "met", "{v}");
    assert_eq!(v["planned"], false);
    assert!(v["issues"].as_array().unwrap().iter().any(|i| i["code"] == "no_plan"), "{v}");
    assert!(s.scan_deviation.is_none(), "the verdict leaves the map shown as it was");
    // A boss on top where the scan has nothing.
    let top = s.model.state().body(&solid).and_then(|b| b.body.exact_bounds().ok()).unwrap();
    let centre = (top.min + top.max) * 0.5;
    run(
        &mut s,
        "solid.cylinder",
        json!({"radius": 6, "height": 15, "base": [centre.x, centre.y, top.max.z], "operation": "join", "targets": [solid]}),
    );
    let v = run(&mut s, "scan.verdict", json!({"model": solid}));
    assert_eq!(v["verdict"], "not_done", "{v}");
    assert!(v["issues"].as_array().unwrap().iter().any(|i| i["code"] == "not_on_the_scan"), "{v}");
    run(&mut s, "edit.undo", json!({}));
    // A region added open, then built.
    let added = run(&mut s, "scan.plan_region", json!({"name": "Block", "at": [centre.x, centre.y, top.max.z]}));
    assert_eq!((added["planned"].as_bool(), added["regions"][0]["state"].as_str()), (Some(true), Some("open")), "{added}");
    let v = run(&mut s, "scan.verdict", json!({"model": solid}));
    assert_eq!(v["verdict"], "not_done");
    assert!(v["issues"][0]["detail"].as_str().unwrap().contains("Block"), "{v}");
    assert!(s.execute("scan.plan_region", &json!({"name": "Block", "state": "built"})).is_err(), "built names its feature");
    assert!(s.execute("scan.plan_region", &json!({"name": "Block", "state": "built", "feature": "Nope"})).is_err());
    assert!(s.execute("scan.plan_region", &json!({"name": "Other"})).is_err(), "a new region needs `at`");
    run(&mut s, "scan.plan_region", json!({"name": "Block", "state": "built", "feature": feature}));
    let v = run(&mut s, "scan.verdict", json!({"model": solid}));
    assert_eq!((v["verdict"].as_str(), v["planned"].as_bool()), (Some("met"), Some(true)), "{v}");
    // The process sets the target; a target out of range is refused; one undo takes it back.
    let cast = run(&mut s, "scan.plan", json!({"process": "sand_cast_forged_or_printed"}));
    assert_eq!((cast["target"].as_f64(), cast["changed"].as_bool()), (Some(0.85), Some(true)), "{cast}");
    assert!(s.execute("scan.plan", &json!({"target": 0.3})).is_err());
    assert!(s.execute("scan.plan", &json!({"process": "glued"})).is_err());
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(run(&mut s, "scan.plan", json!({}))["target"].as_f64(), Some(0.9));
    // The tolerance set through the plan is the scan's.
    run(&mut s, "scan.plan", json!({"tolerance": 0.2}));
    assert_eq!(run(&mut s, "scan.tolerance", json!({"body": scan}))["tolerance"].as_f64(), Some(0.2));
    let gone = run(&mut s, "scan.plan", json!({"reset": true}));
    assert_eq!((gone["planned"].as_bool(), gone["tolerance"].as_f64()), (Some(false), Some(0.2)), "the tolerance stays");
}

/// A hexagon with a recessed web (as a gear is, its teeth aside, evenly round its axis): 40 across
/// its corners, 15 thick, bored R 4, a round recess 4 deep between the hub (R 8) and the rim (R 16)
/// on each face. The rim's inside reads as a hole, and the hexagon's ends and the hub's all lie
/// square to it, centred on its axis: none of those is its floor but the web, which closes the
/// recess's low end. Taken for floors, they left no face facing along the axis and no prism was read
/// (CADENA's gears, nothing proposed); it is a prism along its axis.
#[test]
fn a_hexagon_with_a_recessed_web_is_a_prism_along_its_axis() {
    let mut part = Session::default();
    run(&mut part, "sketch.create", json!({"plane": "XY", "name": "Hex"}));
    let corners: Vec<[f64; 2]> =
        (0..=6).map(|i| f64::from(i % 6) * std::f64::consts::PI / 3.0).map(|a| [20.0 * a.det_cos(), 20.0 * a.det_sin()]).collect();
    run(&mut part, "sketch.line", json!({"points": corners}));
    run(&mut part, "sketch.finish", json!({}));
    let made = run(&mut part, "solid.extrude", json!({"sketch": "Hex", "distance": 15, "operation": "new"}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    for (z, h) in [(11.0, 4.0), (0.0, 4.0)] {
        run(&mut part, "solid.cylinder", json!({"radius": 16, "height": h, "base": [0, 0, z], "operation": "cut", "targets": [body]}));
        run(&mut part, "solid.cylinder", json!({"radius": 8, "height": h, "base": [0, 0, z], "operation": "join", "targets": [body]}));
    }
    run(&mut part, "solid.cylinder", json!({"radius": 4, "height": 15, "operation": "cut", "targets": [body]}));
    let (mut s, _) = scanned(&part, &body, 3, "web");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let prisms = read["prisms"].as_array().unwrap();
    let along = |p: &Value| p["direction"].as_array().and_then(|d| d.get(2)).and_then(Value::as_f64).is_some_and(|z| z.abs() > 0.99);
    assert!(prisms.iter().any(along), "{read}");
    let first = read["proposals"].as_array().and_then(|p| p.first()).and_then(|p| p["command"].as_str());
    assert_eq!(first, Some("scan.extrude_it"), "{read}");
}

/// A block 80 × 60 × 20 whose four top edges are rounded R 2: the rounds run across the prism
/// Reconstruct reads, so no profile holds them, and it proposes Fillet All from Scan after Extrude from Scan. Fillet
/// It measures each round off the scan at the built block's edge and fillets the four at R 2, one
/// Fillet, the part's own volume back.
#[test]
fn rounds_across_a_prism_are_filleted_back_from_its_scan() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 80, "width": 60, "height": 20}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.fillet", json!({"edges": [[40, 0, 20], [80, 30, 20], [40, 60, 20], [0, 30, 20]], "radius": 2, "tangent_chain": false}));
    let expected = volume(&part, &body);
    let (mut s, _) = scanned(&part, &body, 2, "rounded-top");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let commands: Vec<&str> = read["proposals"].as_array().unwrap().iter().map(|p| p["command"].as_str().unwrap()).collect();
    assert_eq!(commands.first(), Some(&"scan.extrude_it"), "{read}");
    assert_eq!(commands.last(), Some(&"scan.fillet_it"), "{read}");
    let rounds = read["fillets"].as_array().unwrap();
    assert_eq!(rounds.len(), 4, "{read}");
    assert!(rounds.iter().all(|r| (r["radius"].as_f64().unwrap() - 2.0).abs() < 0.1), "{read}");
    for step in &read["proposals"].as_array().unwrap()[..commands.len() - 1] {
        run(&mut s, step["command"].as_str().unwrap(), step["params"].clone());
    }
    let solid = format!("{} Reconstructed", read["body"].as_str().unwrap());
    let sharp = volume(&s, &solid);
    let filleted = run(&mut s, "scan.fillet_it", json!({}));
    assert_eq!(filleted["set_aside"], 0, "{filleted}");
    // As measured, not snapped to 0.5 mm (scan audit, rank 34): one radius for the four, and R 2
    // offered only when the radius measured is not already it (to the hundredth it is built at).
    let fillets = filleted["fillets"].as_array().unwrap();
    assert_eq!(fillets.len(), 1, "{filleted}");
    let radius = fillets[0]["radius"].as_f64().unwrap();
    assert!((radius - 2.0).abs() < 0.25 && (radius * 100.0 - (radius * 100.0).round()).abs() < 1e-6, "{filleted}");
    assert_eq!(fillets[0]["suggested"], if radius == 2.0 { Value::Null } else { json!(2.0) }, "{filleted}");
    let v = volume(&s, &solid);
    assert!(v < sharp && (v - expected).abs() < 0.002 * expected, "{v} against {expected} (sharp {sharp})");
}

/// A block 80 × 60 × 20 whose four top edges are chamfered 2 mm: the chamfers run across the
/// prism Reconstruct reads (they are no wall of it, and no profile holds them), so it proposes
/// Chamfer All from Scan after Extrude from Scan, which cuts the four at 2 mm, one Chamfer, the part's own volume
/// back. Read before the chamfers were told apart, they made two side prisms of the block.
#[test]
fn chamfers_across_a_prism_are_chamfered_back_from_its_scan() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 80, "width": 60, "height": 20}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.chamfer", json!({"edges": [[40, 0, 20], [80, 30, 20], [40, 60, 20], [0, 30, 20]], "distance": 2, "tangent_chain": false}));
    let expected = volume(&part, &body);
    let (mut s, _) = scanned(&part, &body, 2, "chamfered-top");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let commands: Vec<&str> = read["proposals"].as_array().unwrap().iter().map(|p| p["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["scan.extrude_it", "scan.chamfer_it"], "{read}");
    assert_eq!(read["prisms"].as_array().unwrap().len(), 1, "{read}");
    let cuts = read["chamfers"].as_array().unwrap();
    assert_eq!(cuts.len(), 4, "{read}");
    assert!(cuts.iter().all(|c| (c["distance"].as_f64().unwrap() - 2.0).abs() < 0.1), "{read}");
    run(&mut s, "scan.extrude_it", read["proposals"][0]["params"].clone());
    let solid = format!("{} Reconstructed", read["body"].as_str().unwrap());
    let sharp = volume(&s, &solid);
    let chamfered = run(&mut s, "scan.chamfer_it", json!({}));
    assert_eq!(chamfered["set_aside"], 0, "{chamfered}");
    let distances: Vec<f64> = chamfered["chamfers"].as_array().unwrap().iter().map(|f| f["distance"].as_f64().unwrap()).collect();
    assert_eq!(distances.len(), 1, "{chamfered}");
    assert!((distances[0] - 2.0).abs() < 0.1, "{chamfered}");
    let v = volume(&s, &solid);
    assert!(v < sharp && (v - expected).abs() < 0.01 * expected, "{v} against {expected} (sharp {sharp})");
}

/// The same chamfered block scanned with 0.02 mm of noise: each of the four chamfers reads a few
/// microns off 2 (2.007, 2.000, 2.005, 2.004), and they are still one Chamfer of the distance as
/// designed, 2, all four edges built. Grouped to the micron they were four Chamfers of an edge
/// each, and the kernel refused two of them once the edges they end on were cut.
#[test]
fn a_noisy_scans_chamfers_that_read_alike_are_one_chamfer_as_designed() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 80, "width": 60, "height": 20}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.chamfer", json!({"edges": [[40, 0, 20], [80, 30, 20], [40, 60, 20], [0, 30, 20]], "distance": 2, "tangent_chain": false}));
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned_with_noise(&part, &body, 0.02, "chamfered");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let cuts = read["chamfers"].as_array().unwrap();
    assert_eq!(cuts.len(), 4, "{read}");
    assert!(cuts.iter().any(|c| c["distance"].as_f64().unwrap() != 2.0), "the noise shows in what is read: {read}");
    run(&mut s, "scan.extrude_it", read["proposals"][0]["params"].clone());
    let chamfered = run(&mut s, "scan.chamfer_it", json!({}));
    assert_eq!(chamfered["set_aside"], 0, "{chamfered}");
    assert_eq!(chamfered["chamfers"], json!([{"distance": 2.0, "edges": 4}]), "{chamfered}");
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.002 * expected, "{v} against {expected}");
}

/// The chamfered block under 0.1 mm of noise, which Find All reads on a smoothed copy: smoothing
/// rounds a chamfer 2.8 mm wide over at its edges, and on the copy it read as strips of cylinder
/// and cone. Each is the flat face the scan's own points lie on, so all four chamfers are read
/// and built as the one Chamfer.
#[test]
fn a_narrow_chamfer_under_noise_is_read_flat_as_the_scan_has_it() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 80, "width": 60, "height": 20}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.chamfer", json!({"edges": [[40, 0, 20], [80, 30, 20], [40, 60, 20], [0, 30, 20]], "distance": 2, "tangent_chain": false}));
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned_with_noise(&part, &body, 0.1, "chamfered-noisy");
    let found = run(&mut s, "scan.find_all", json!({}));
    let kinds: Vec<&str> = found["shapes"].as_array().unwrap().iter().map(|f| f["kind"].as_str().unwrap()).collect();
    assert!(kinds.iter().all(|k| *k == "plane"), "a block of flat faces: {kinds:?}");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["chamfers"].as_array().map(Vec::len), Some(4), "{read}");
    run(&mut s, "scan.extrude_it", read["proposals"][0]["params"].clone());
    let chamfered = run(&mut s, "scan.chamfer_it", json!({}));
    assert_eq!(chamfered["set_aside"], 0, "{chamfered}");
    assert_eq!(chamfered["chamfers"], json!([{"distance": 2.0, "edges": 4}]), "{chamfered}");
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.002 * expected, "{v} against {expected}");
}

/// The same block and noise, tidied and given the tolerance Survey advises (Repair, then three
/// times the noise). Repair moves a few triangles, and on the smoothed copy parts of two chamfers
/// then read as strips of a cone that, fitted to the scan itself, is no cone at all (as steep as
/// a plane). Such a strip is not dropped: it is the plane its own points lie on, and all four
/// chamfers are read.
#[test]
fn a_chamfer_strip_no_curved_shape_fits_is_still_the_flat_face_it_lies_on() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 80, "width": 60, "height": 20}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.chamfer", json!({"edges": [[40, 0, 20], [80, 30, 20], [40, 60, 20], [0, 30, 20]], "distance": 2, "tangent_chain": false}));
    let (mut s, scan) = scanned_with_noise(&part, &body, 0.1, "chamfered-tidied");
    run(&mut s, "scan.repair", json!({"body": scan}));
    run(&mut s, "scan.tolerance", json!({"scan": scan, "tolerance": 0.3}));
    let found = run(&mut s, "scan.find_all", json!({}));
    assert!(found["in_shapes"].as_f64().is_some_and(|share| share > 0.995), "{}", found["in_shapes"]);
    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["chamfers"].as_array().map(Vec::len), Some(4), "{read}");
}

/// A block 40 × 30 × 10 with its upright edges rounded R 5, scanned with 0.02 mm of noise, against
/// the block modelled with R 4, R 5 and R 6: Scan Deviation is least at R 5 (0.020 root mean
/// square, the noise, against 0.093 and 0.108) and passes that one only. A radius 1 mm out leaves the corner 0.41 mm off ((√2 − 1) × 1), four times the
/// tolerance.
#[test]
fn deviation_tells_the_fillet_radius_the_scan_has_from_one_a_millimetre_out() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    let uprights = json!([[0, 0, 5], [40, 0, 5], [40, 30, 5], [0, 30, 5]]);
    run(&mut part, "solid.fillet", json!({"edges": uprights, "radius": 5}));
    let (mut s, scan) = scanned_with_noise(&part, &body, 0.02, "fillet-radius");
    let mut read = Vec::new();
    for radius in [4, 5, 6] {
        let name = format!("R{radius}");
        run(&mut s, "solid.box", json!({"length": 40, "width": 30, "height": 10, "body_name": name, "operation": "new"}));
        run(&mut s, "solid.fillet", json!({"edges": uprights, "radius": radius, "body": name}));
        let d = run(&mut s, "scan.deviation", json!({"scan": scan, "body": name}));
        read.push((d["rms"].as_f64().unwrap(), d["model_max"].as_f64().unwrap(), d["passes"] == true, d["why_not"].clone()));
        run(&mut s, "scan.deviation", json!({"show": false}));
    }
    assert!(read[1].0 < 0.5 * read[0].0 && read[1].0 < 0.5 * read[2].0, "least at R 5: {read:?}");
    // At R 5 the model is nowhere far from the scan (under three tolerances: 0.2, where the scan's
    // 0.5 mm triangles cut the block's sharp edges); a millimetre out, the corner is.
    assert!(read[1].1 < 0.3 && read[0].1 > 0.35 && read[2].1 > 0.35, "the corner (√2 − 1) off: {read:?}");
    assert_eq!((read[0].2, read[1].2, read[2].2), (false, true, false), "{read:?}");
}

/// A plate 60 × 40 × 8 with a hole Ø 8, scanned with 0.1 mm of noise, and the plate built without
/// its hole: Reconstruct the Rest reads the hole off what the plate leaves unexplained and cuts
/// it. The hole's wall beside each face of the plate lies within the tolerance of that face and
/// is not left over, so the hole reads a little short at both ends; it is cut through all the
/// same, with no skin left over its mouth at either face.
#[test]
fn a_hole_read_off_what_the_body_leaves_is_cut_through_not_left_with_a_skin() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 8}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.cylinder", json!({"base": [20, 20, -1], "radius": 4, "height": 10, "operation": "cut", "targets": [body]}));
    let (mut s, scan) = scanned_with_noise(&part, &body, 0.1, "skin");
    let solid = format!("{scan} Reconstructed");
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 8, "body_name": solid, "operation": "new"}));
    run(&mut s, "scan.find_all", json!({}));
    let rest = run(&mut s, "scan.reconstruct_rest", json!({}));
    assert!(rest["kept"].as_u64().is_some_and(|k| k >= 1), "{rest}");
    let state = s.model.state();
    let built = &state.body(&solid).unwrap().body;
    for z in [0.05, 4.0, 7.95] {
        let at = Vec3::new(20.0, 20.0, z);
        assert!(matches!(built.classify_point(at), Ok(solidcraft_kernel::PointClass::Outside)), "the hole is open at z = {z}: {rest}");
    }
    assert!(matches!(built.classify_point(Vec3::new(40.0, 20.0, 4.0)), Ok(solidcraft_kernel::PointClass::Inside)), "the plate is there");
    // Cut Through All, as a designer means a through hole: it stays through when the plate is
    // made thicker, not a fixed depth that leaves it blind (RE-UX research 2026-12-10).
    let cut = s.doc.features.iter().find(|f| f.name.starts_with("Cut Hole from Scan")).expect("Cut Hole from Scan's feature");
    assert!(matches!(&cut.kind, solidcraft_doc::FeatureKind::Extrude { extent, .. } if extent.through_all), "{:?}", cut.kind);
}

/// A plate 60 × 40 × 8 with two holes Ø 8, scanned with 0.1 mm of noise on half-millimetre
/// triangles: noise that tilts each triangle some twenty degrees. Read as it is, its faces break
/// into dozens of small planes, cones and tori that still hold over half of it; Find All reads it
/// again on a smoothed copy and fits the shapes found there to the scan itself: its six faces and
/// two holes, all of it, and Extrude from Scan builds the plate with its holes back.
#[test]
fn a_plate_under_noise_that_tilts_its_triangles_reads_as_its_faces_and_holes() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 8}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    for x in [15, 45] {
        run(&mut part, "solid.cylinder", json!({"base": [x, 20, -1], "radius": 4, "height": 10, "operation": "cut", "targets": [body]}));
    }
    let expected = 19200.0 - 2.0 * std::f64::consts::PI * 16.0 * 8.0;
    assert!((volume(&part, &body) - expected).abs() < 1e-3 * expected);
    let (mut s, scan) = scanned_with_noise(&part, &body, 0.1, "plate");
    let found = run(&mut s, "scan.find_all", json!({}));
    let kinds: Vec<&str> = found["shapes"].as_array().unwrap().iter().map(|f| f["kind"].as_str().unwrap()).collect();
    assert_eq!(
        (kinds.iter().filter(|k| **k == "plane").count(), kinds.iter().filter(|k| **k == "cylinder").count(), kinds.len()),
        (6, 2, 8),
        "{kinds:?}"
    );
    assert!(found["in_shapes"].as_f64().unwrap() > 0.99, "{found}");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["proposals"].as_array().map(Vec::len), Some(1), "{read}");
    let built = run(&mut s, "scan.extrude_it", read["proposals"][0]["params"].clone());
    // The outline's four sides, and each hole two half circles.
    assert_eq!((built["lines"].as_u64(), built["arcs"].as_u64()), (Some(4), Some(4)), "{built} {read}");
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.005 * expected, "{v} against {expected}");
}

/// The same plate under 0.3 mm of noise, as a hand-held scanner gives, cut by Section to Sketch
/// with no tolerance given: the cut is fitted at the scan's own tolerance (read off its noise,
/// as Scan Section reads it), so the sketch is the plate's four sides and two holes. Fitted at
/// the cut's noise alone it traced the noise: 185 lines and 104 arcs on a plate scanned like
/// this, and 785 parameters in the design (RE-UX research 2026-12-10).
#[test]
fn section_to_sketch_on_a_noisy_plate_fits_at_the_scans_tolerance() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 8}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    for x in [15, 45] {
        run(&mut part, "solid.cylinder", json!({"base": [x, 20, -1], "radius": 4, "height": 10, "operation": "cut", "targets": [body]}));
    }
    let (mut s, scan) = scanned_with_noise(&part, &body, 0.3, "section-noisy");
    let own = super::super::tolerance::of(&s, &scan);
    let cut = run(&mut s, "scan.section_sketch", json!({"body": scan, "plane": "XY", "offset": 4}));
    assert!(cut["tolerance"].as_f64().is_some_and(|t| t >= own), "at least the scan's {own}: {cut}");
    // The four sides (a side may come out as two runs where the noise bends it) and the two holes.
    assert!(cut["lines"].as_u64().is_some_and(|n| (4..=8).contains(&n)), "{cut}");
    assert_eq!((cut["circles"].as_u64(), cut["arcs"].as_u64()), (Some(2), Some(0)), "{cut}");
}

/// Fit Plane and the 3-2-1 of Align to Datum Planes by click on a plate 60 × 40 × 8 under 0.3 mm
/// of noise:
/// each click takes the whole face it is on, at about the noise. The start round the click was
/// 0.75 mm across, which the noise tilted 10° to 30°; half the clicks on a hand-held scan's
/// faces were refused and the rest took a few triangles, and the 3-2-1 was refused outright (RE-UX
/// research 2026-12-10).
#[test]
fn clicks_on_a_noisy_plates_faces_fit_each_whole_face() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 8}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    for x in [15, 45] {
        run(&mut part, "solid.cylinder", json!({"base": [x, 20, -1], "radius": 4, "height": 10, "operation": "cut", "targets": [body]}));
    }
    let (mut s, scan) = scanned_with_noise(&part, &body, 0.3, "click-noisy");
    let top_area = 60.0 * 40.0 - 2.0 * std::f64::consts::PI * 16.0;
    for at in [[30.0, 20.0, 8.0], [5.0, 5.0, 8.0], [55.0, 35.0, 8.0]] {
        let top = run(&mut s, "scan.fit_plane", json!({"body": scan, "point": at, "keep": false}));
        let area = top["area"].as_f64().unwrap();
        assert!(area > 0.85 * top_area && area < 1.1 * top_area, "the whole top from {at:?}: {top}");
    }
    let side = run(&mut s, "scan.fit_plane", json!({"body": scan, "point": [30, 0, 4], "keep": false}));
    // The noise blurs a band about 1.4 mm wide along each of the side's long edges.
    assert!(side["area"].as_f64().unwrap() > 0.6 * 60.0 * 8.0, "the side: {side}");
    assert!(side["plane"]["normal"][1].as_f64().is_some_and(|y| y.abs() > 0.9999), "square to Y: {side}");
    // A plane kept from the top before the 3-2-1 goes with the scan: on the new XY, not left
    // where the top was (as a plane did when the scan was moved by Align Scan, a component's move).
    run(&mut s, "scan.fit_plane", json!({"body": scan, "point": [30, 20, 8]}));
    let squared =
        run(&mut s, "scan.align_datum", json!({"body": scan, "planes": [{"point": [30, 20, 8]}, {"point": [30, 0, 4]}, {"point": [0, 20, 4]}]}));
    assert!(squared["planes"].as_array().unwrap().iter().all(|p| p["fitted"] == true), "{squared}");
    let state = s.model.state();
    let kept = state
        .construct
        .iter()
        .rev()
        .find_map(|c| match &c.geom {
            solidcraft_doc::construct::ConstructGeom::Plane(p) => Some(*p),
            _ => None,
        })
        .expect("the kept plane");
    let normal = kept.x.cross(kept.y);
    assert!(kept.origin.z.abs() < 0.3 && normal.z.abs() > 0.999, "the kept plane on the new XY: {kept:?}");
}

/// Extrude up to kept regions of a scan, both sides: a plate under 0.1 mm of noise, its top and
/// bottom kept by name, a rectangle sketched half way up extruded to the one and the other. Each
/// region has a plane fitted to it, and the planes, a few hundredths of a degree off parallel as
/// fitted planes are, are taken as parallel: the body is the plate's 8 mm, the reply says how. A
/// fitted plane's slant refused the second side, and no extent took a region (RE-UX research
/// 2026-12-10). With `parallel: false` the slant is kept, and the second side refused as before.
#[test]
fn extrude_runs_to_kept_regions_of_a_scan_on_both_sides() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 8, "body_name": "Part"}));
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.1, "extrude-regions");
    run(&mut s, "scan.find_all", json!({"body": scan}));
    for (name, z) in [("Top", 8.0), ("Bottom", 0.0)] {
        run(&mut s, "scan.select", json!({"body": scan, "shape": {"point": [30, 20, z]}}));
        run(&mut s, "scan.keep_selection", json!({"name": name}));
    }
    run(&mut s, "sketch.create", json!({"plane": "XY", "offset": 4, "name": "Mid"}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": [10, 10], "p1": [50, 30]}));
    run(&mut s, "sketch.finish", json!({}));
    let made = run(
        &mut s,
        "solid.extrude",
        json!({"sketch": "Mid", "to": {"region": "Top"}, "to2": {"region": "Bottom"}, "operation": "new", "body_name": "Block"}),
    );
    let warning = made["warning"].as_str().unwrap_or_default();
    assert!(warning.contains("fitted to the kept region `Top`") && warning.contains("off parallel"), "{made}");
    let b = s.model.state().body("Block").and_then(|b| b.body.exact_bounds().ok()).expect("the block");
    assert!(b.min.z.abs() < 0.1 && (b.max.z - 8.0).abs() < 0.1, "the plate's 8 mm: {b:?}");
    run(&mut s, "edit.undo", json!({}));
    let kept_slant = s.execute(
        "solid.extrude",
        &json!({"sketch": "Mid", "to": {"region": "Top"}, "to2": {"region": "Bottom"}, "parallel": false, "operation": "new"}),
    );
    assert!(kept_slant.is_err(), "the slanted second side is refused: {kept_slant:?}");
}

/// A command that changes the scan says that Find All's shapes are gone with it: a Denoise after
/// Find All left them behind unseen, and the next Select by shape was refused (RE-UX research
/// 2026-12-10). A command that leaves the scan as it is says nothing of them.
#[test]
fn changing_the_scan_says_find_alls_shapes_are_gone() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 8, "body_name": "Part"}));
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.1, "shapes-gone");
    run(&mut s, "scan.find_all", json!({"body": scan}));
    let looked = run(&mut s, "scan.fit_plane", json!({"body": scan, "point": [30, 20, 8], "keep": false}));
    assert!(looked["warning"].as_str().is_none_or(|w| !w.contains("Find All")), "{looked}");
    let smoothed = run(&mut s, "scan.denoise", json!({"body": scan}));
    assert!(smoothed["warning"].as_str().is_some_and(|w| w.contains("Find All found on it are gone")), "{smoothed}");
}

/// An Extrude that names no operation, of a profile sketched inside a scan, makes a new body: the
/// scan is a reference, not material to cut. It opened on Cut, the scan's closed mesh read as
/// the solid the profile starts in (RE-UX screenshots 2026-12-11).
#[test]
fn an_extrude_inside_a_scan_makes_a_new_body() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 8, "body_name": "Part"}));
    let (mut s, scan) = scanned(&part, "Part", 1, "extrude-in-scan");
    run(&mut s, "sketch.create", json!({"plane": "XY", "offset": 0, "name": "Base"}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": [5, 5], "p1": [55, 35]}));
    run(&mut s, "sketch.finish", json!({}));
    let made = run(&mut s, "solid.extrude", json!({"sketch": "Base", "distance": 8}));
    let created = made["created_bodies"].as_array().map(Vec::len).unwrap_or(0);
    assert_eq!(created, 1, "a new body: {made}");
    assert!(s.model.state().body(&scan).is_some_and(|b| b.body.is_mesh()), "the scan as it was");
}

/// One hole of a plate under 0.3 mm of noise, picked as the shape Find All found it as, kept by a
/// name and fitted as a cylinder: its axis and radius, as Find All read them. A noisy hole's own
/// triangle directions mislead an axis; fitted as a region with them it was refused ("pick the
/// middle of a flat face", wrong for a region) though Find All had read it r 3.99 (RE-UX
/// research 2026-12-10).
#[test]
fn a_noisy_hole_kept_from_find_all_fits_as_a_cylinder() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 8}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    for x in [15, 45] {
        run(&mut part, "solid.cylinder", json!({"base": [x, 20, -1], "radius": 4, "height": 10, "operation": "cut", "targets": [body]}));
    }
    let (mut s, scan) = scanned_with_noise(&part, &body, 0.3, "hole-region");
    run(&mut s, "scan.find_all", json!({"body": scan}));
    run(&mut s, "scan.select", json!({"body": scan, "shape": {"point": [11, 20, 4]}}));
    run(&mut s, "scan.keep_selection", json!({"name": "Hole A"}));
    let hole = run(&mut s, "scan.fit_cylinder", json!({"body": scan, "saved": "Hole A", "keep": false}));
    let r = hole["cylinder"]["radius"].as_f64().unwrap();
    assert!((r - 4.0).abs() < 0.15, "r 4: {hole}");
    let z = hole["cylinder"]["axis"][2].as_f64().unwrap();
    assert!(z.abs() > 0.999, "the hole's axis is Z: {hole}");
}

/// A block 60 × 40 × 10 with a turned boss on top, R 8 for 10 and coned in to R 5 over 3 more:
/// read whole, the boss is a disc extruded and its cone is lost (no prism has a cone for a wall).
/// The block built from the whole reading, then the boss selected and read alone (Reconstruct
/// Selection) is a turned part, and Revolve from Scan on that reading joins it, cone and all: the part's
/// own volume.
#[test]
fn a_turned_boss_selected_on_a_block_is_revolved_onto_it() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.cylinder", json!({"radius": 8, "height": 10, "base": [30, 20, 10], "operation": "join", "targets": [body]}));
    run(&mut part, "solid.cone", json!({"radius": 8, "top_radius": 5, "height": 3, "base": [30, 20, 20], "operation": "join", "targets": [body]}));
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned(&part, &body, 2, "boss-on-block");

    let whole = run(&mut s, "scan.reconstruct", json!({}));
    assert!(whole.get("turned").is_none(), "{whole}");
    assert_eq!(whole["proposals"][0]["command"], "scan.extrude_it", "{whole}");
    run(&mut s, "scan.extrude_it", json!({"prism": 0}));
    let solid = format!("{scan} Reconstructed");
    let block = volume(&s, &solid);
    assert!((block - 24000.0).abs() < 0.005 * 24000.0, "the block first: {block}");

    // Nothing selected: refused, and says how to go on.
    let none = s.execute("scan.reconstruct_selection", &json!({})).unwrap_err().to_string();
    assert!(none.contains("nothing is selected"), "{none}");
    // The boss: every triangle above the block's top.
    let boss: Vec<usize> = {
        let state = s.model.state();
        let (positions, triangles) = state.body(&scan).and_then(|b| b.body.triangle_mesh()).unwrap();
        (0..triangles.len()).filter(|&t| triangles[t].iter().map(|&i| positions[i as usize].z).sum::<f64>() / 3.0 > 10.05).collect()
    };
    run(&mut s, "scan.select", json!({"body": scan, "triangles": boss}));
    let read = run(&mut s, "scan.reconstruct_selection", json!({}));
    assert!(read.get("turned").is_some(), "the boss alone is turned: {read}");
    let first = &read["proposals"][0];
    assert_eq!(first["command"], "scan.revolve_it", "{read}");
    assert_eq!(first["params"]["selected"], true, "{read}");
    let built = run(&mut s, "scan.revolve_it", first["params"].clone());
    assert_eq!(built["operation"], "join", "{built}");
    let v = volume(&s, &solid);
    assert!((v - expected).abs() < 0.005 * expected, "{v} against the part's {expected} (block {block})");
}

/// A flanged shaft, the flange R 30 × 8 with four bolt holes Ø 6 through it at R 22 and the shaft
/// R 10 × 30: a turned part with a ring of holes. The flange's walls (its round and the holes) also
/// make a slab along the axis; extruded, it would lie on the turned body's own faces (the kernel
/// refused that join, or left the body broken for the cuts after it). Reconstruct proposes the
/// revolve, the cut and the pattern only, and they build the part.
#[test]
fn a_flange_with_bolt_holes_is_revolved_and_cut_not_extruded_again() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.cylinder", json!({"radius": 30, "height": 8}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.cylinder", json!({"radius": 10, "height": 30, "base": [0, 0, 8], "operation": "join", "targets": [body]}));
    run(&mut part, "solid.cylinder", json!({"radius": 3, "height": 8, "base": [22, 0, 0], "operation": "cut", "targets": [body], "name": "Bolt"}));
    run(&mut part, "solid.pattern.circular", json!({"features": ["Bolt"], "axis": "Z", "count": 4}));
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned(&part, &body, 2, "flange");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let commands: Vec<&str> = read["proposals"].as_array().unwrap().iter().map(|p| p["command"].as_str().unwrap()).collect();
    assert_eq!(commands.first(), Some(&"scan.revolve_it"), "{read}");
    assert!(!commands.contains(&"scan.extrude_it"), "no slab of the turned body again: {read}");
    assert!(commands.contains(&"scan.cut_it") && commands.contains(&"scan.pattern_it"), "{read}");
    for step in read["proposals"].as_array().unwrap() {
        if step["command"] != "scan.fillet_it" {
            run(&mut s, step["command"].as_str().unwrap(), step["params"].clone());
        }
    }
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.005 * expected, "{v} against {expected}");
}

/// A shaft R 20 × 25 with a spigot, and three flat-bottomed holes Ø 6 drilled 13 deep into its
/// side, their bottoms 8 from the axis; scanned with 0.1 mm of noise. A hole's wall ends, on the
/// scan, at the farthest of its corners, which the noise at the bottom's rim carries past the
/// bottom (the hole read 13.22 deep). The bottom is read at its flat face: 8 from the axis within
/// 0.05, half the noise.
#[test]
fn a_blind_holes_bottom_is_at_its_flat_face_not_the_noisiest_corner_of_its_wall() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.cylinder", json!({"radius": 20, "height": 25}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.cylinder", json!({"radius": 12, "height": 15, "base": [0, 0, 25], "operation": "join", "targets": [body]}));
    run(
        &mut part,
        "solid.cylinder",
        json!({"base": [21, 0, 12.5], "radius": 3, "height": 13, "axis": [-1, 0, 0], "operation": "cut", "targets": [body], "name": "Hole"}),
    );
    run(&mut part, "solid.pattern.circular", json!({"features": ["Hole"], "axis": "Z", "count": 3}));
    let (mut s, _) = scanned_with_noise(&part, &body, 0.1, "blind-bottom");
    run(&mut s, "scan.find_all", json!({}));
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let holes = read["holes"].as_array().unwrap();
    assert_eq!(holes.len(), 1, "one hole, repeated: {read}");
    let bottom: Vec<f64> = holes[0]["bottom"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let from_axis = bottom[0].det_hypot(bottom[1]);
    assert!((from_axis - 8.0).abs() < 0.05, "{from_axis}: {read}");
}

/// A moulded housing: an 80 × 60 × 30 box, its sides drafted 2° in toward the top, its upright
/// corners R 6, shelled 2 mm open at the bottom, its outer top rim R 3. Reconstruct reads one
/// drafted prism off the outside (the inside set aside as the shell's), walls 2 mm thick open at
/// the bottom and the rim's rounds; Extrude from Scan, Shell from Scan and Fillet All from Scan build it back.
#[test]
fn a_drafted_shelled_housing_is_extruded_shelled_and_filleted_back_from_its_scan() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 80, "width": 60, "height": 30, "center": [0, 0, 15]}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(
        &mut part,
        "solid.draft",
        json!({"faces": [[40, 0, 15], [-40, 0, 15], [0, 30, 15], [0, -30, 15]], "angle": "2 deg", "neutral": "XY", "pull": [0, 0, 1]}),
    );
    let lean = 15.0 * 2f64.to_radians().det_tan();
    let (x, y) = (40.0 - lean, 30.0 - lean);
    run(&mut part, "solid.fillet", json!({"edges": [[x, y, 15], [-x, y, 15], [x, -y, 15], [-x, -y, 15]], "radius": 6}));
    run(&mut part, "solid.shell", json!({"faces": [[0, 0, 0]], "thickness": 2}));
    run(&mut part, "solid.fillet", json!({"edges": [[0, 30.0 - 2.0 * lean, 30]], "radius": 3}));
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned(&part, &body, 2, "housing");

    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["prisms"].as_array().unwrap().len(), 1, "{read}");
    let prism = &read["prisms"][0];
    assert!((prism["draft"].as_f64().unwrap() - 2.0).abs() < 0.05, "drafted 2°: {read}");
    assert_eq!(prism["direction"], json!([0.0, 0.0, 1.0]), "along the grid's Z: {read}");
    let shell = &read["shell"];
    assert!((shell["thickness"].as_f64().unwrap() - 2.0).abs() < 0.02, "{read}");
    assert_eq!(shell["open"].as_array().unwrap().len(), 1, "open at the bottom only: {read}");
    let commands: Vec<&str> = read["proposals"].as_array().unwrap().iter().map(|p| p["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["scan.extrude_it", "scan.shell_it", "scan.fillet_it"], "{read}");
    for step in read["proposals"].as_array().unwrap() {
        let done = run(&mut s, step["command"].as_str().unwrap(), step["params"].clone());
        assert_ne!(done["fit"]["verdict"], "worse", "{done}");
        if step["command"] == "scan.extrude_it" {
            assert_eq!((done["lines"].as_u64(), done["arcs"].as_u64()), (Some(4), Some(0)), "the profile is drawn sharp: {done}");
        }
    }
    // Its draft and depth read as designed: 2° and 30, not the hundredths the scan measures.
    let extrude = s.doc.features.iter().find(|f| f.name.starts_with("Extrude from Scan")).map(|f| serde_json::to_string(f).unwrap()).unwrap();
    assert!(extrude.contains("\"-2 deg\"") && extrude.contains("30"), "{extrude}");
    // So does the wall: 2 mm, not the 2.00002 the scan's two skins measure.
    let shell = s.doc.features.iter().find(|f| f.name == "Shell from Scan").map(|f| serde_json::to_string(f).unwrap()).unwrap();
    assert!(shell.contains("\"2 mm\""), "{shell}");
    // The corners, drafted and then rounded with one radius: extruded sharp and filleted R 6, not
    // sketched as arcs that would taper with the walls.
    let names: Vec<&str> = s.doc.features.iter().map(|f| f.name.as_str()).collect();
    assert!(names.iter().any(|n| n.starts_with("Extrude from Scan 1 Rounds")), "the corners are filleted: {names:?}");
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.01 * expected, "{v} against the housing's {expected}");
}

/// The moulded housing above turned 5° about X before it is scanned: its drafted prism runs along
/// the turned Z, (0, -sin 5°, cos 5°), off the grid's axes. Reconstruct reads it along that
/// direction (within 0.5°, the draft's own sameness) and Extrude from Scan, Shell from Scan and Fillet All from Scan build it
/// back within the upright housing's 1 %. The kernel shells a tapered body off the axes as it does
/// on them (a drafted box shelled upright, 0.001° and 5° off: one volume to 1e-11), so the
/// prism is not first stood on the grid.
#[test]
fn a_drafted_housing_off_the_grids_axes_is_built_back_along_its_own_direction() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 80, "width": 60, "height": 30, "center": [0, 0, 15]}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(
        &mut part,
        "solid.draft",
        json!({"faces": [[40, 0, 15], [-40, 0, 15], [0, 30, 15], [0, -30, 15]], "angle": "2 deg", "neutral": "XY", "pull": [0, 0, 1]}),
    );
    let lean = 15.0 * 2f64.to_radians().det_tan();
    let (x, y) = (40.0 - lean, 30.0 - lean);
    run(&mut part, "solid.fillet", json!({"edges": [[x, y, 15], [-x, y, 15], [x, -y, 15], [-x, -y, 15]], "radius": 6}));
    run(&mut part, "solid.shell", json!({"faces": [[0, 0, 0]], "thickness": 2}));
    run(&mut part, "solid.fillet", json!({"edges": [[0, 30.0 - 2.0 * lean, 30]], "radius": 3}));
    run(&mut part, "solid.move", json!({"bodies": [body], "axis": [1, 0, 0], "angle": 5, "origin": [0, 0, 0]}));
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned(&part, &body, 2, "housing-turned");

    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["prisms"].as_array().unwrap().len(), 1, "{read}");
    let prism = &read["prisms"][0];
    assert!((prism["draft"].as_f64().unwrap() - 2.0).abs() < 0.05, "drafted 2°: {read}");
    let d: Vec<f64> = prism["direction"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let turned = Vec3::new(0.0, -5f64.to_radians().det_sin(), 5f64.to_radians().det_cos());
    let along = Vec3::new(d[0], d[1], d[2]).dot(turned).abs();
    assert!(along >= 0.5f64.to_radians().det_cos(), "along the turned Z: {read}");
    assert!((read["shell"]["thickness"].as_f64().unwrap() - 2.0).abs() < 0.02, "{read}");
    for step in read["proposals"].as_array().unwrap() {
        let done = run(&mut s, step["command"].as_str().unwrap(), step["params"].clone());
        assert_ne!(done["fit"]["verdict"], "worse", "{done}");
    }
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.01 * expected, "{v} against the housing's {expected}");
}

/// A square bar's outline repeats four times round its middle, and Reconstruct says so of its
/// prism (`rotational`: the order, the middle, the diameters across its corners and its flats); a
/// bar 40 × 30 repeats only twice, which is no pattern, and says nothing.
#[test]
fn reconstruct_says_how_a_prisms_outline_repeats_round_its_middle() {
    let read_of = |length: f64, width: f64| {
        let mut part = Session::default();
        let made = run(&mut part, "solid.box", json!({"length": length, "width": width, "height": 12, "center": [7, -3, 6]}));
        let body = made["created_bodies"][0].as_str().unwrap().to_owned();
        let (mut s, _) = scanned(&part, &body, 3, "bar");
        run(&mut s, "scan.reconstruct", json!({}))
    };
    let square = read_of(30.0, 30.0);
    let prism = &square["prisms"][0];
    assert!((prism["depth"].as_f64().unwrap() - 12.0).abs() < 0.05, "upright: {square}");
    let repeats = &prism["rotational"];
    assert_eq!(repeats["order"], 4, "{square}");
    let centre: Vec<f64> = repeats["centre"].as_array().unwrap().iter().filter_map(Value::as_f64).collect();
    assert!((centre[0] - 7.0).abs() < 0.05 && (centre[1] + 3.0).abs() < 0.05 && (centre[2] - 6.0).abs() < 0.05, "{square}");
    let (tip, root) = (repeats["tip_diameter"].as_f64().unwrap(), repeats["root_diameter"].as_f64().unwrap());
    assert!((tip - 30.0 * std::f64::consts::SQRT_2).abs() < 0.1 && (root - 30.0).abs() < 0.1, "across corners and across flats: {square}");
    let oblong = read_of(40.0, 30.0);
    assert!((oblong["prisms"][0]["depth"].as_f64().unwrap() - 12.0).abs() < 0.05, "{oblong}");
    assert!(oblong["prisms"][0].get("rotational").is_none(), "{oblong}");
}

/// A nest for a turned part: a shaft Ø 20 × 40 with a step Ø 12 × 20 on it lies on its side in
/// a cradle. Its profile is revolved, every face offset by the clearance, and cut from a block
/// 10 mm beyond it all round whose top is at the axis (half the part held). No point of the scan
/// is in the nest's material and the least gap is the clearance, which follows its parameter.
#[test]
fn a_turned_part_is_nested_on_its_side_with_its_clearance() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.cylinder", json!({"radius": 10, "height": 40}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.cylinder", json!({"base": [0, 0, 40], "radius": 6, "height": 20, "operation": "join", "targets": [body]}));
    let (mut s, scan) = scanned(&part, &body, 2, "nest-turned");
    run(&mut s, "parameters.add", json!({"name": "clearance", "expression": "0.3 mm"}));
    let built = run(&mut s, "scan.nest", json!({"clearance": "clearance", "turned": true}));
    let nest = built["solid"].as_str().unwrap().to_owned();
    assert_eq!(nest, format!("{scan} Nest"), "{built}");
    assert!(s.model.state().body(&format!("{scan} Nest Part")).is_none(), "the part is cut from the block, not left: {built}");
    let gap_at = |s: &mut Session| {
        let d = run(s, "scan.deviation", json!({"body": nest, "tolerance": "0.02 mm", "limit": 2}));
        assert_eq!(d["clearance"]["fits"], true, "{d}");
        d["clearance"]["gap"].as_f64().unwrap()
    };
    let gap = gap_at(&mut s);
    assert!((gap - 0.3).abs() < 0.03, "the gap is the clearance: {gap}");
    // The block: 60 + 2 × 10.3 along the axis, 2 × (10 + 10.3) across, 10 + 10.3 deep below the
    // axis; less half the part grown by 0.3 (Ø 20.6 × 40.3 and Ø 12.6 × 20.3, end to end).
    let pi = std::f64::consts::PI;
    let block = 80.6 * 40.6 * 20.3;
    let pocket = 0.5 * pi * (10.3f64.det_powi(2) * 40.3 + 6.3f64.det_powi(2) * 20.3);
    let v = volume(&s, &nest);
    assert!((v - (block - pocket)).abs() < 0.01 * (block - pocket), "{v} against {}", block - pocket);
    run(&mut s, "parameters.change", json!({"name": "clearance", "expression": "0.5 mm"}));
    let gap = gap_at(&mut s);
    assert!((gap - 0.5).abs() < 0.03, "{gap}");
}

/// A nest for the slotted disc (R 20 × 10, eight slots in its rim): a block 10 mm wider than the
/// disc all round, with a pocket half the disc deep that is the disc's outline grown by the
/// clearance, and that much deeper. No point of the scan is in the nest's material, and the least
/// gap between them is the clearance. `clearance` a parameter: changed from 0.3 to 0.5 the nest
/// rebuilds, with less material and the wider gap.
#[test]
fn a_nest_is_cut_from_a_prisms_outline_and_follows_its_clearance() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.cylinder", json!({"radius": 20, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(
        &mut part,
        "solid.box",
        json!({"length": 12, "width": 8, "height": 10, "center": [20, 0, 5], "operation": "cut", "targets": [body], "name": "Slot"}),
    );
    run(&mut part, "solid.pattern.circular", json!({"features": ["Slot"], "axis": "Z", "count": 8}));
    let (mut s, scan) = scanned(&part, &body, 3, "nest");
    run(&mut s, "parameters.add", json!({"name": "clearance", "expression": "0.3 mm"}));
    let built = run(&mut s, "scan.nest", json!({"clearance": "clearance"}));
    let nest = built["solid"].as_str().unwrap().to_owned();
    assert_eq!(nest, format!("{scan} Nest"), "{built}");
    assert!((built["depth"].as_f64().unwrap() - 5.0).abs() < 0.05, "{built}");
    let gap_at = |s: &mut Session| {
        let d = run(s, "scan.deviation", json!({"body": nest, "tolerance": "0.02 mm", "limit": 2}));
        assert_eq!(d["clearance"]["fits"], true, "{d}");
        d["clearance"]["gap"].as_f64().unwrap()
    };
    let tight = volume(&s, &nest);
    let gap = gap_at(&mut s);
    assert!((gap - 0.3).abs() < 0.03, "the gap is the clearance: {gap}");
    // The scan lies on the outline read from it, so nothing to speak of is allowed for; and the
    // gap is no less than the clearance for what is.
    let allowed = built["allowance"].as_f64().unwrap();
    assert!((0.0..0.02).contains(&allowed) && gap > 0.3 + allowed - 0.01, "{built}, gap {gap}");
    // The block: 10 wider all round than the disc is across its tips beside the slots (a slot lies
    // on each axis, 8 wide, so that is 2 × √(20² − 4²)), 15 tall. Less the pocket: the disc's
    // outline grown by 0.3, 5.3 deep (its own section is a tenth of its volume, its outline about
    // 250 long with the slots).
    let across = 2.0 * (20.0f64 * 20.0 - 4.0 * 4.0).sqrt() + 20.0;
    let (block, section) = (across * across * 15.0, volume(&part, &body) / 10.0);
    let pocket = block - tight;
    assert!(pocket > section * 5.3 && pocket < (section + 250.0 * 0.3) * 5.3 * 1.05, "{pocket} for a section of {section}");
    run(&mut s, "parameters.change", json!({"name": "clearance", "expression": "0.5 mm"}));
    let loose = volume(&s, &nest);
    assert!(loose < tight - 20.0, "a wider pocket leaves less: {loose} against {tight}");
    let gap = gap_at(&mut s);
    assert!((gap - 0.5).abs() < 0.03, "{gap}");
    // A second nest of the same scan is refused in words, as is a clearance that is none.
    assert!(run_err(&mut s, "scan.nest", json!({})).contains("already"));
    assert!(run_err(&mut s, "scan.nest", json!({"clearance": 0})).contains("`clearance`"));
    assert!(run_err(&mut s, "scan.nest", json!({"allowance": -0.1})).contains("`allowance`"));
    // An allowance given is added to the clearance, round the part and under it: 0.3 and 0.2 cut
    // the pocket the clearance of 0.5 did (less what that one allowed for by itself).
    let (mut s, _) = scanned(&part, &body, 3, "nest-allowed");
    let built = run(&mut s, "scan.nest", json!({"allowance": 0.2}));
    assert_eq!(built["allowance"], 0.2, "{built}");
    let same = volume(&s, built["solid"].as_str().unwrap());
    assert!((same - loose).abs() < (section + 250.0 * 5.5) * (allowed + 0.001), "{same} against {loose}");
    let d = run(&mut s, "scan.deviation", json!({"body": built["solid"], "tolerance": "0.02 mm", "limit": 2}));
    assert!((d["clearance"]["gap"].as_f64().unwrap() - 0.5).abs() < 0.03, "{d}");
}

/// A plate 50 × 30 × 8 centred on the origin, from its scan: its outline is its own mirror image
/// both ways, so the sketch holds each corner to its image across a centre line and the profile
/// has two sizes, its length and its width, where four corners placed one by one had eight.
/// Changing the length moves both ends.
#[test]
fn a_symmetric_prism_is_sketched_with_one_size_for_both_sides() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 50, "width": 30, "height": 8, "center": [0, 0, 4]}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    let (mut s, _) = scanned(&part, &body, 3, "plate");
    let built = run(&mut s, "scan.extrude_it", json!({}));
    let solid = built["solid"].as_str().unwrap().to_owned();
    let listed = run(&mut s, "parameters.list", json!({"filter": "sketch"}));
    let sizes: Vec<(String, f64)> =
        listed["parameters"].as_array().unwrap().iter().map(|p| (p["name"].as_str().unwrap().to_owned(), p["value"].as_f64().unwrap())).collect();
    assert_eq!(sizes.len(), 2, "{listed}");
    let length = sizes.iter().find(|(_, v)| (v - 50.0).abs() < 0.05).unwrap_or_else(|| panic!("the length is a size: {listed}"));
    assert!(sizes.iter().any(|(_, v)| (v - 30.0).abs() < 0.05), "the width is a size: {listed}");
    assert!((volume(&s, &solid) - 50.0 * 30.0 * 8.0).abs() < 30.0, "{built}");
    run(&mut s, "parameters.change", json!({"name": length.0, "expression": "60 mm"}));
    let state = s.model.state();
    let bbox = solidcraft_kernel::measure(&state.body(&solid).unwrap().body).unwrap().bbox;
    assert!((bbox.min.x + 30.0).abs() < 0.05 && (bbox.max.x - 30.0).abs() < 0.05, "both ends moved: {bbox:?}");
    assert!((bbox.min.y + 15.0).abs() < 0.05 && (bbox.max.y - 15.0).abs() < 0.05, "{bbox:?}");
}

/// A disc R 20 × 10 with eight slots cut into its rim (8 wide, 6 deep) comes back from its scan
/// as the disc extruded, one slot cut through it and the cut patterned eight times: the count is
/// a number in the design. With `pattern` false it is one outline extruded; the same solid.
#[test]
fn a_prism_that_repeats_round_its_middle_is_one_gap_cut_and_patterned() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.cylinder", json!({"radius": 20, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(
        &mut part,
        "solid.box",
        json!({"length": 12, "width": 8, "height": 10, "center": [20, 0, 5], "operation": "cut", "targets": [body], "name": "Slot"}),
    );
    run(&mut part, "solid.pattern.circular", json!({"features": ["Slot"], "axis": "Z", "count": 8}));
    let expected = volume(&part, &body);
    let (mut s, _) = scanned(&part, &body, 3, "slotted");
    let built = run(&mut s, "scan.extrude_it", json!({}));
    assert_eq!(built["count"], 8, "{built}");
    let solid = built["solid"].as_str().unwrap().to_owned();
    let got = volume(&s, &solid);
    assert!((got - expected).abs() < 0.005 * expected, "{got} against {expected}: {built}");
    let listed = run(&mut s, "parameters.list", json!({"filter": "feature"}));
    let count = listed["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["feature"] == "Extrude from Scan 1 Pattern" && p["input"] == "Quantity")
        .unwrap_or_else(|| panic!("the pattern's count is a parameter: {listed}"));
    assert_eq!(count["value"].as_f64(), Some(8.0), "{listed}");
    // Asked not to: the whole outline in one sketch.
    let (mut s, _) = scanned(&part, &body, 3, "slotted-plain");
    let plain = run(&mut s, "scan.extrude_it", json!({"pattern": false}));
    assert!(plain.get("count").is_none_or(Value::is_null), "{plain}");
    let got = volume(&s, plain["solid"].as_str().unwrap());
    assert!((got - expected).abs() < 0.005 * expected, "{got} against {expected}: {plain}");
}

/// A spun cover scanned from outside only: of a tube R 30 × 20 with a bore R 12 and its top edge
/// chamfered 5, the scanner saw the outer wall, the chamfer and the top, not the bore or the
/// underside. Revolve from Scan closes what it saw straight across into a solid and says it is one side
/// of a skin; given the skin's `wall`, it revolves what was seen as a surface and thickens it
/// inward: the outside stays where the scan has it, and the body is a shell, far lighter.
#[test]
fn one_side_of_a_skin_is_revolved_as_a_surface_and_thickened() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.cylinder", json!({"radius": 30, "height": 20}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.chamfer", json!({"edges": [[30, 0, 20]], "distance": 5}));
    run(&mut part, "solid.hole", json!({"position": [0, 0, 20], "diameter": 24}));
    let outside = |[a, b, c]: [Vec3; 3]| {
        let m = (a + b + c) / 3.0;
        m.z > 1e-3 && m.x.det_hypot(m.y) > 12.5
    };
    let (mut drum, _) = scanned_where(&part, &body, 3, "skin-drum", outside);
    let closed = run(&mut drum, "scan.revolve_it", json!({}));
    assert!(closed["skin"].as_str().is_some_and(|t| t.contains("`wall`")), "{closed}");
    let solid = volume(&drum, closed["solid"].as_str().unwrap());
    let (mut s, _) = scanned_where(&part, &body, 3, "skin-wall", outside);
    let built = run(&mut s, "scan.revolve_it", json!({"wall": 2}));
    assert!(built["skin"].as_str().is_some_and(|t| t.contains("thickened 2 mm")), "{built}");
    let name = built["solid"].as_str().unwrap().to_owned();
    let shell = volume(&s, &name);
    assert!(shell < 0.5 * solid && shell > 0.1 * solid, "a shell of the solid: {shell} against {solid}");
    // Thickened inward: no wider or taller than the part.
    let state = s.model.state();
    let bbox = solidcraft_kernel::measure(&state.body(&name).unwrap().body).unwrap().bbox;
    assert!(bbox.max.x < 30.05 && bbox.max.z < 20.05 && bbox.min.x > -30.05, "{bbox:?}");
    assert!(run_err(&mut s, "scan.revolve_it", json!({"wall": -1})).contains("`wall`"));
}

/// A cup (a cylinder R 30 × 60, shelled 3 thick, open at the top) from its scan in two calls:
/// Section to Sketch about its axis draws the half of the cut on one side of it, closed along the
/// axis through the bottom's thickness and fully dimensioned, and a Revolve about the sketch's X
/// turns it back into the cup. Either side gives the same cup; `side` and `angle` go with `axis`,
/// which gives the plane itself.
#[test]
fn a_cups_half_profile_about_its_axis_revolves_back_into_the_cup() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.cylinder", json!({"radius": 30, "height": 60}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.shell", json!({"faces": [[0, 0, 60]], "thickness": 3}));
    let expected = volume(&part, &body);
    let (mut s, _) = scanned(&part, &body, 1, "cup");
    let axis = json!({"origin": [0, 0, 0], "dir": [0, 0, 1]});
    for (side, name) in [("positive", "Cup"), ("negative", "Other Side")] {
        let half = run(&mut s, "scan.section_sketch", json!({"axis": axis, "side": side, "angle": 30}));
        assert_eq!((half["outlines"].as_u64(), half["closed_on_axis"].as_u64(), half["left_open"].as_u64()), (Some(1), Some(1), Some(0)), "{half}");
        assert_eq!((half["lines"].as_u64(), half["arcs"].as_u64(), half["dof"].as_u64()), (Some(6), Some(0), Some(0)), "{half}");
        run(&mut s, "solid.revolve", json!({"sketch": half["sketch"], "axis": "x", "operation": "new", "body_name": name}));
        let v = volume(&s, name);
        assert!((v - expected).abs() < 0.01 * expected, "{side}: {v} against the cup's {expected}");
    }
    let with_plane = s.execute("scan.section_sketch", &json!({"axis": axis, "plane": "XY"})).unwrap_err().to_string();
    assert!(with_plane.contains("leave `plane`"), "{with_plane}");
    let no_axis = s.execute("scan.section_sketch", &json!({"side": "negative"})).unwrap_err().to_string();
    assert!(no_axis.contains("go with `axis`"), "{no_axis}");
    let off = s.execute("scan.section_sketch", &json!({"axis": {"origin": [500, 0, 0], "dir": [0, 0, 1]}})).unwrap_err().to_string();
    assert!(off.contains("does not cut the scan"), "{off}");
}

/// A plate 100 × 60 × 12 drilled as a designer drills one: two counterbores (Ø 6.6, Ø 11 × 6.5),
/// a countersink (Ø 5.5, Ø 10.4 at 90°), a tapped M6 and a blind Ø 8 × 8 with its drill point.
/// Reconstruct reads the plate as one prism (no counterbore step or blind hole's end cuts it into
/// slabs) and each hole as a Hole feature makes it; Extrude from Scan and Hole from Scan build the plate back.
#[test]
fn a_plate_with_counterbores_countersinks_and_blind_holes_is_drilled_back_with_hole_it() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 100, "width": 60, "height": 12, "center": [0, 0, 6]}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    for y in [-15, 15] {
        run(&mut part, "solid.hole", json!({"position": [-35, y, 12], "diameter": 6.6, "type": "counterbore", "cb_diameter": 11, "cb_depth": 6.5}));
    }
    run(&mut part, "solid.hole", json!({"position": [0, 15, 12], "diameter": 5.5, "type": "countersink", "cs_diameter": 10.4, "cs_angle": 90}));
    run(&mut part, "solid.hole", json!({"position": [35, 15, 12], "thread": "M6"}));
    run(&mut part, "solid.hole", json!({"position": [35, -15, 12], "diameter": 8, "depth": 8, "type": "drilled"}));
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned(&part, &body, 2, "drilled-plate");

    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["prisms"].as_array().unwrap().len(), 1, "one plate: {read}");
    assert!((read["prisms"][0]["depth"].as_f64().unwrap() - 12.0).abs() < 0.05, "{read}");
    let forms: Vec<&str> = read["holes"].as_array().unwrap().iter().filter_map(|h| h["form"]["kind"].as_str()).collect();
    for kind in ["counterbore", "countersink", "tapped", "drilled"] {
        assert!(forms.contains(&kind), "{kind}: {read}");
    }
    let counterbore = read["holes"].as_array().unwrap().iter().find(|h| h["form"]["kind"] == "counterbore").unwrap();
    assert_eq!((counterbore["form"]["diameter"].as_f64(), counterbore["form"]["cb_diameter"].as_f64()), (Some(6.6), Some(11.0)), "{read}");
    assert_eq!(counterbore["form"]["cb_depth"].as_f64(), Some(6.5), "{read}");
    let blind = read["holes"].as_array().unwrap().iter().find(|h| h["form"]["kind"] == "drilled").unwrap();
    assert_eq!((blind["form"]["depth"].as_f64(), blind["form"]["through"].as_bool()), (Some(8.0), Some(false)), "{read}");
    let commands: Vec<&str> = read["proposals"].as_array().unwrap().iter().map(|p| p["command"].as_str().unwrap()).collect();
    assert_eq!(commands[0], "scan.extrude_it", "{read}");
    assert_eq!(commands.iter().filter(|c| **c == "scan.hole_it").count(), 5, "{read}");
    let mut log = Vec::new();
    for step in read["proposals"].as_array().unwrap() {
        let done = run(&mut s, step["command"].as_str().unwrap(), step["params"].clone());
        assert_ne!(done["fit"]["verdict"], "worse", "{done}");
        log.push(format!("{} {} {}", step["params"], volume(&s, &format!("{scan} Reconstructed")), done["feature"]));
    }
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.003 * expected, "{v} against the plate's {expected}: {log:#?} {} {}", read["holes"][2], read["holes"][3]);
    // The tap-drill-sized bore is drilled plain unless asked (scan audit, rank 34).
    let features = serde_json::to_string(&s.doc.features).unwrap();
    assert!(!features.contains("M6"), "no thread unasked");
}

/// Runs every step Reconstruct proposes on `s`, none worse; the commands run.
fn build_all(s: &mut Session) -> Vec<String> {
    let read = run(s, "scan.reconstruct", json!({}));
    let mut done = Vec::new();
    for step in read["proposals"].as_array().unwrap() {
        let command = step["command"].as_str().unwrap();
        let built = run(s, command, step["params"].clone());
        assert_ne!(built["fit"]["verdict"], "worse", "{built} {read}");
        done.push(command.to_owned());
    }
    done
}

/// A Ø 16 bar up 50, round a quarter bend R 30 and along 60: Find All finds its two straight runs
/// and the bend; Reconstruct reads one bar along a flat path, and Pipe from Scan sweeps it back (not two
/// prisms extruded along the runs).
#[test]
fn a_bent_bar_is_swept_back_along_its_path_with_pipe_it() {
    let mut part = Session::default();
    run(&mut part, "sketch.create", json!({"plane": "XZ", "name": "Path"}));
    run(&mut part, "sketch.line", json!({"points": [[0, 0], [0, -50]]}));
    run(&mut part, "sketch.arc.center_point", json!({"center": [30, -50], "start": [0, -50], "end": [30, -80]}));
    run(&mut part, "sketch.line", json!({"points": [[30, -80], [90, -80]]}));
    run(&mut part, "sketch.finish", json!({}));
    let made = run(&mut part, "solid.pipe", json!({"path_sketch": "Path", "path": ["l1", "a1", "l2"], "diameter": 16}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned(&part, &body, 1, "bent-bar");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert!((read["pipe"]["diameter"].as_f64().unwrap() - 16.0).abs() < 0.05, "{read}");
    assert_eq!((read["pipe"]["lines"].as_u64(), read["pipe"]["arcs"].as_u64()), (Some(2), Some(1)), "{read}");
    assert_eq!(build_all(&mut s), ["scan.pipe_it"], "{read}");
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.01 * expected, "{v} against the bar's {expected}");
}

/// A Ø 16 tube bent in two planes (along X, a quarter bend R 30 up, a quarter bend R 40 across,
/// along Y), as a manifold's runner is: no flat path, so no Pipe from Scan; Reconstruct reads one tube
/// bent through space, and Tubes from Scan sweeps it back along a 3D spline through its axis.
#[test]
fn a_tube_bent_in_two_planes_is_swept_back_with_tubes_it() {
    let mut part = Session::default();
    run(&mut part, "sketch.create", json!({"plane": "XY", "name": "Path"}));
    run(&mut part, "sketch.options", json!({"sketch_3d": true}));
    let mut path: Vec<Value> = Vec::new();
    for (command, params) in [
        ("sketch.line3d", json!({"points": [[0, 0, 0], [50, 0, 0]]})),
        ("sketch.arc3d", json!({"start": [50, 0, 0], "through": [71.21320343559643, 0, 8.786796564403573], "end": [80, 0, 30]})),
        ("sketch.arc3d", json!({"start": [80, 0, 30], "through": [80, 11.715728752538098, 58.2842712474619], "end": [80, 40, 70]})),
        ("sketch.line3d", json!({"points": [[80, 40, 70], [80, 100, 70]]})),
    ] {
        path.extend(run(&mut part, command, params)["curves"].as_array().unwrap().iter().cloned());
    }
    run(&mut part, "sketch.finish", json!({}));
    let made = run(&mut part, "solid.pipe", json!({"path_sketch": "Path", "path": path, "diameter": 16}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned(&part, &body, 1, "bent-tube");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert!(read["pipe"].is_null(), "{read}");
    let tubes = read["tubes"].as_array().unwrap();
    assert_eq!(tubes.len(), 1, "{read}");
    assert!((tubes[0]["diameter"].as_f64().unwrap() - 16.0).abs() < 0.1, "{read}");
    assert_eq!(tubes[0]["bends"].as_u64(), Some(2), "{read}");
    assert_eq!(build_all(&mut s), ["scan.tubes_it"], "{read}");
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.02 * expected, "{v} against the tube's {expected}");
}

/// A spring: a Ø 4 wire wound Ø 30, 5 turns at 8 a turn. Find All fits short stretches of it as
/// tori; Reconstruct reads the coil off them, and Coil from Scan winds it back.
#[test]
fn a_spring_is_wound_back_with_coil_it() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.coil", json!({"diameter": 30, "revolutions": 5, "pitch": 8, "section_size": 4, "section": "circular"}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned(&part, &body, 0, "spring");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let coil = &read["coil"];
    assert_eq!((coil["diameter"].as_f64(), coil["wire"].as_f64(), coil["pitch"].as_f64()), (Some(30.0), Some(4.0), Some(8.0)), "{read}");
    assert_eq!((coil["turns"].as_f64(), coil["clockwise"].as_bool()), (Some(5.0), Some(false)), "{read}");
    assert_eq!(build_all(&mut s), ["scan.coil_it"], "{read}");
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.02 * expected, "{v} against the spring's {expected}");
}

/// A blade lofted through three sections, each narrower and turned further than the one below:
/// no prism, turned part, pipe or coil, so Reconstruct reads sections lofted between its flat
/// ends, and Loft from Scan lofts them back.
#[test]
fn a_twisted_blade_is_lofted_back_with_loft_it() {
    let mut part = Session::default();
    let section = |chord: f64, turn: f64| -> Vec<[f64; 2]> {
        (0..16)
            .map(|k| {
                let t = std::f64::consts::TAU * f64::from(k) / 16.0;
                let (x, y) = (0.5 * chord * t.det_cos(), 0.12 * chord * t.det_sin());
                let a = turn.to_radians();
                [x * a.det_cos() - y * a.det_sin(), x * a.det_sin() + y * a.det_cos()]
            })
            .collect()
    };
    for (k, (z, chord, turn)) in [(0, 60.0, 0.0), (50, 50.0, 15.0), (100, 40.0, 30.0)].into_iter().enumerate() {
        run(&mut part, "sketch.create", json!({"plane": "XY", "offset": z, "name": format!("Section{k}")}));
        run(&mut part, "sketch.spline.fit_point", json!({"points": section(chord, turn), "periodic": true}));
        run(&mut part, "sketch.finish", json!({}));
    }
    let made = run(&mut part, "solid.loft", json!({"sections": [{"sketch": "Section0"}, {"sketch": "Section1"}, {"sketch": "Section2"}]}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned(&part, &body, 1, "blade");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["loft"]["capped"], true, "between its flat ends: {read}");
    assert!((read["loft"]["length"].as_f64().unwrap() - 100.0).abs() < 0.1, "{read}");
    // Each section as a blade's is described: the chord 60 at one end and 40 at the other (read a
    // hundredth of the way in from each: 59.8 and 40.2), turned 30° between them (29.4° between
    // the slices), 24 % thick at mid chord, alike both sides of its chord where it was drawn, and
    // no NACA section.
    let stations = read["loft"]["stations"].as_array().unwrap();
    assert_eq!(stations.len(), 5, "{read}");
    let number = |k: usize, key: &str| stations[k][key].as_f64().unwrap();
    let (first, last) = (number(0, "chord"), number(4, "chord"));
    let (wide, narrow) = (first.max(last), first.min(last));
    assert!((wide - 59.8).abs() < 0.3 && (narrow - 40.2).abs() < 0.3, "{read}");
    assert!((number(2, "chord") - 50.0).abs() < 0.3, "{read}");
    assert!(
        number(0, "twist").abs() < 1e-9 && (number(4, "twist").abs() - 29.4).abs() < 0.3 && (number(2, "twist").abs() - 14.7).abs() < 0.3,
        "{read}"
    );
    // Between the drawn sections (stations 1 and 3) the loft itself bows and swells: the part's
    // own section there, cut from its STL at 0.002 mm, is 24.99 % thick with a camber of 0.75 %
    // (z 25.5) and 23.56 % thick with 0.86 % (z 74.5), where the three sections it was drawn
    // through are 24.0 % thick with 0.14 %.
    for (k, station) in stations.iter().enumerate().take(5) {
        let (thickness, camber) = if k % 2 == 0 { (0.005, 0.003) } else { (0.012, 0.012) };
        assert!((number(k, "thickness_share") - 0.24).abs() < thickness && (number(k, "thickest_at") - 0.5).abs() < 0.05, "station {k}: {read}");
        assert!(number(k, "camber_share") < camber && station.get("naca").is_none(), "station {k}: {read}");
    }
    assert_eq!(build_all(&mut s), ["scan.loft_it"], "{read}");
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - expected).abs() < 0.02 * expected, "{v} against the blade's {expected}");
    // The sections' splines are held where the scan has them: no size for each of their points.
    let listed = run(&mut s, "parameters.list", json!({"filter": "sketch"}));
    assert_eq!(listed["parameters"].as_array().map(Vec::len), Some(0), "{listed}");
}

/// A plate 60 × 40 × 10 with a block 20 × 14 × 12 on its top: with only the plate built, Reconstruct
/// the Rest finds the block the plate leaves unexplained, reads it on its own and builds it, all
/// one undo step, and leaves nothing selected.
#[test]
fn reconstruct_the_rest_builds_what_the_body_leaves_unexplained() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 10, "center": [0, 0, 5]}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    run(&mut part, "solid.box", json!({"length": 20, "width": 14, "height": 12, "center": [10, 0, 16], "operation": "join", "targets": [body]}));
    let expected = volume(&part, &body);
    let (mut s, scan) = scanned(&part, &body, 2, "rest");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let plate = read["prisms"].as_array().unwrap().iter().position(|p| (p["depth"].as_f64().unwrap() - 10.0).abs() < 0.1).unwrap();
    run(&mut s, "scan.extrude_it", json!({"prism": plate}));
    let solid = format!("{scan} Reconstructed");
    let plate_only = volume(&s, &solid);
    assert!((plate_only - 24000.0).abs() < 0.01 * 24000.0, "{plate_only}");
    let rest = run(&mut s, "scan.reconstruct_rest", json!({}));
    assert!(rest["kept"].as_u64().unwrap() >= 1, "{rest}");
    let v = volume(&s, &solid);
    assert!((v - expected).abs() < 0.01 * expected, "{v} against the part's {expected}: {rest}");
    assert!(super::super::select::selected(&s).is_none_or(|k| k.count == 0), "nothing left selected");
    run(&mut s, "edit.undo", json!({}));
    assert!((volume(&s, &solid) - plate_only).abs() < 1e-6, "one undo takes the rest back");
}

/// A solid rebuilt from a scan's prism moves with the scan exactly once: its sketch is placed again
/// by the move, and the extrude built on it follows the sketch, not the Move as well.
#[test]
fn a_reconstructed_solid_moves_with_its_scan_once() {
    let mut part = Session::default();
    let made = run(&mut part, "solid.box", json!({"length": 40, "width": 30, "height": 10}));
    let body = made["created_bodies"][0].as_str().unwrap().to_owned();
    let (mut s, scan) = scanned(&part, &body, 2, "made-from-once");
    run(&mut s, "scan.find_all", json!({}));
    run(&mut s, "scan.reconstruct", json!({}));
    let solid = run(&mut s, "scan.extrude_it", json!({}))["solid"].as_str().unwrap().to_owned();
    let lowest = |s: &Session, name: &str| -> Vec3 {
        let state = s.model.state();
        let b = state.body(name).unwrap();
        let positions = match b.body.triangle_mesh() {
            Some((p, _)) => p.to_vec(),
            None => b.body.mesh(&solidcraft_kernel::MeshTolerance { chord: 0.01, angle: None }).unwrap().positions,
        };
        positions.iter().fold(Vec3::new(f64::MAX, f64::MAX, f64::MAX), |lo, p| lo.min(*p))
    };
    let (solid0, scan0, v0) = (lowest(&s, &solid), lowest(&s, &scan), volume(&s, &solid));
    let moved = run(&mut s, "solid.move", json!({"bodies": [scan], "translate": [5, 0, 3]}));
    assert!(!moved.get("carried").is_some_and(|c| c.to_string().contains(&solid)), "the solid follows its sketch, not the Move: {moved}");
    assert!(moved["placed"].as_array().is_some_and(|p| !p.is_empty()), "{moved}");
    let shift = Vec3::new(5.0, 0.0, 3.0);
    assert!((lowest(&s, &scan) - scan0 - shift).len() < 1e-9);
    assert!((lowest(&s, &solid) - solid0 - shift).len() < 1e-6, "moved once: {:?} -> {:?}", solid0, lowest(&s, &solid));
    assert!((volume(&s, &solid) - v0).abs() < 1e-6 * v0);
}

/// A prism's profile read a few thousandths of a millimetre off the body it joins is put on it:
/// a straight corner onto the body's vertex, a rounded corner's arc moved whole with both its
/// ends, and an outline that would collapse is left as read. A drafted prism counts only what lies
/// in its sketch's plane.
#[test]
fn a_profile_a_hair_off_the_body_is_put_on_it() {
    use cad_values::{Plane, Vec2};
    use solidcraft_geom::prelude::*;
    use solidcraft_scan::profile::{Outline, Piece};
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 20, "width": 10, "height": 5, "corner": [0, 0, 0], "body_name": "Body"}));
    // Seen from above, sketched 3 mm over the box: its corners at (0,0), (20,0), (20,10), (0,10).
    let plane = Plane { origin: Vec3::new(0.0, 0.0, 8.0), x: Vec3::X, y: Vec3::Y };
    let off = Vec2::new(4e-3, -3e-3);
    let square = |at: [f64; 2]| Vec2::new(at[0], at[1]) + off;
    let mut outlines = vec![Outline {
        corners: vec![square([0.0, 0.0]), square([20.0, 0.0]), square([20.0, 10.0]), square([0.0, 10.0])],
        pieces: vec![Piece::Line; 4],
        faces: vec![None; 4],
    }];
    super::snap_to_body(&s, "Body", &plane, &mut outlines, 0.1, true);
    assert_eq!(outlines[0].corners, vec![Vec2::new(0.0, 0.0), Vec2::new(20.0, 0.0), Vec2::new(20.0, 10.0), Vec2::new(0.0, 10.0)]);
    // A half disc on the box's long side: the arc's ends both move by one offset, its centre too.
    let mut arc = vec![Outline {
        corners: vec![square([0.0, 0.0]), square([20.0, 0.0])],
        pieces: vec![Piece::Line, Piece::Arc { center: square([10.0, 0.0]), ccw: true }],
        faces: vec![None; 2],
    }];
    super::snap_to_body(&s, "Body", &plane, &mut arc, 0.1, true);
    assert_eq!(arc[0].corners, vec![Vec2::new(0.0, 0.0), Vec2::new(20.0, 0.0)]);
    assert!(matches!(arc[0].pieces[1], Piece::Arc { center, .. } if center.dist(Vec2::new(10.0, 0.0)) < 1e-12), "{:?}", arc[0].pieces);
    // Drafted: the box's vertices are 3 mm off the sketch's plane, so nothing moves.
    let mut drafted = vec![Outline {
        corners: vec![square([0.0, 0.0]), square([20.0, 0.0]), square([20.0, 10.0])],
        pieces: vec![Piece::Line; 3],
        faces: vec![None; 3],
    }];
    let read = drafted[0].corners.clone();
    super::snap_to_body(&s, "Body", &plane, &mut drafted, 0.1, false);
    assert_eq!(drafted[0].corners, read);
    // Two corners onto one vertex: the outline stays as read.
    let mut thin = vec![Outline {
        corners: vec![square([0.0, 0.0]), square([0.02, 0.0]), square([0.0, 5.0])],
        pieces: vec![Piece::Line; 3],
        faces: vec![None; 3],
    }];
    let read = thin[0].corners.clone();
    super::snap_to_body(&s, "Body", &plane, &mut thin, 0.1, true);
    assert_eq!(thin[0].corners, read);
}

/// Hole from Scan starts its hole where the hole's axis enters the body built so far: a mouth read a
/// little above the body's face, or a little inside it, is moved onto the face.
#[test]
fn hole_it_starts_where_the_axis_enters_the_body() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 20, "width": 20, "height": 10, "corner": [0, 0, 0], "body_name": "Body"}));
    let down = Vec3::new(0.0, 0.0, -1.0);
    for mouth_z in [10.3, 9.8] {
        let at = super::entry_on_body(&s, "Body", Vec3::new(10.0, 10.0, mouth_z), down, 5.0).expect("the axis enters the body");
        // On the face within the body's tolerance (where the kernel calls a point on it).
        assert!((at.z - 10.0).abs() < 1e-4 && at.x == 10.0 && at.y == 10.0, "{at:?}");
    }
    assert!(super::entry_on_body(&s, "Body", Vec3::new(40.0, 10.0, 10.0), down, 5.0).is_none(), "beside the body: nothing to drill");
}

/// A prism's profile running well past the scan is misread and refused before anything is built
/// (T-LESS 06: a stray corner 75 mm past a 92 mm part was built and replied `first`). The check:
/// a 92 × 54 × 57 box; a profile inside it, or past it by under 5 % of its diagonal, passes; one
/// corner 75 mm out is named with how far.
#[test]
fn a_profile_running_well_past_the_scan_is_refused() {
    use solidcraft_scan::profile::{Outline, Piece};
    let plane = cad_values::Plane { origin: Vec3::new(0.0, 0.0, 0.0), x: Vec3::X, y: Vec3::Y };
    let bounds = (Vec3::new(-46.0, -27.0, -28.5), Vec3::new(46.0, 27.0, 28.5));
    let square = |corners: Vec<cad_values::Vec2>| Outline { pieces: vec![Piece::Line; corners.len()], faces: vec![None; corners.len()], corners };
    let v = cad_values::Vec2::new;
    let inside = square(vec![v(-45.0, -26.0), v(45.0, -26.0), v(45.0, 26.0), v(-45.0, 26.0)]);
    assert!(super::past_scan(&plane, &[inside], bounds).is_none());
    let a_little = square(vec![v(-48.0, -26.0), v(45.0, -26.0), v(45.0, 26.0), v(-45.0, 26.0)]);
    assert!(super::past_scan(&plane, &[a_little], bounds).is_none(), "2 mm past a 132 mm diagonal");
    let stray = square(vec![v(-121.0, -26.0), v(45.0, -26.0), v(45.0, 26.0), v(-45.0, 26.0)]);
    let (at, by) = super::past_scan(&plane, &[stray], bounds).expect("refused");
    assert!((by - 75.0).abs() < 1e-9 && (at.x + 121.0).abs() < 1e-9, "{at:?} {by}");
}

/// A plate 80 × 50 × 8 with a round boss (diameter 10, 6 high) standing on it, scanned and rebuilt
/// by Extrude from Scan for each prism: the plate's thickness is changed, and the plate keeps its lower
/// face where it was (z = 0) while the boss stands on the plate's new top, not at the old number.
/// (Before, each prism was sketched at a world number: the plate grew both ways and the boss
/// stayed put.)
#[test]
fn a_boss_stands_on_the_plate_when_the_plate_is_made_thicker() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"corner": [0, 0, 0], "length": 80, "width": 50, "height": 8, "body_name": "Part"}));
    run(&mut part, "solid.cylinder", json!({"diameter": 10, "height": 6, "base": [20, 25, 8], "operation": "join", "targets": ["Part"]}));
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.0, "boss-on-plate");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let prisms = read["prisms"].as_array().unwrap().len();
    for k in 0..prisms {
        run(&mut s, "scan.extrude_it", json!({"prism": k}));
    }
    let built = format!("{scan} Reconstructed");
    let span = |s: &Session| {
        let state = s.model.state();
        let b = state.body(&built).unwrap();
        let m = solidcraft_kernel::measure(&b.body).unwrap();
        (m.bbox.min.z, m.bbox.max.z)
    };
    let (lo, hi) = span(&s);
    assert!(lo.abs() < 0.05 && (hi - 14.0).abs() < 0.05, "as scanned: {lo} to {hi} ({prisms} prisms)");
    // Every prism's plane is an expression of the thicknesses now, not numbers.
    let expressed = s
        .doc
        .features
        .iter()
        .filter(|f| matches!(f.kind, solidcraft_doc::FeatureKind::Sketch { plane: solidcraft_doc::PlaneRef::Placed { .. }, .. }))
        .count();
    assert_eq!(expressed, prisms, "every prism is anchored");
    // The plate is the first extrude: its thickness parameter.
    let thick = s
        .doc
        .features
        .iter()
        .find(|f| matches!(f.kind, solidcraft_doc::FeatureKind::Extrude { .. }))
        .and_then(|f| f.param_names.first().cloned())
        .unwrap();
    run(&mut s, "parameters.change", json!({"name": thick, "expression": "10 mm"}));
    let (lo, hi) = span(&s);
    assert!(lo.abs() < 0.05, "the plate's lower face stayed: {lo}");
    assert!((hi - 16.0).abs() < 0.05, "the boss stands on the new top, 10 + 6: {hi}");
    let v = volume(&s, &built);
    let expected = 80.0 * 50.0 * 10.0 + std::f64::consts::PI * 25.0 * 6.0;
    assert!((v - expected).abs() < 0.01 * expected, "{v} against {expected}");
}

/// A bracket (a plate 80 × 50 × 8, a round boss on it, a pocket and a through and a blind hole) rebuilt
/// from its scan: Cut Hole from Scan's sketch is on a plane that is an expression of the prisms it opens on
/// (not the number it was cut by), so the blind hole's mouth rises with the plate when the plate's
/// thickness is raised, and the part as scanned is the same part.
#[test]
fn a_cut_opens_on_the_face_it_opened_on_when_the_plate_is_made_thicker() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 80, "width": 50, "height": 8, "body_name": "Part"}));
    run(&mut part, "solid.cylinder", json!({"diameter": 10, "height": 6, "base": [20, 25, 8], "operation": "join", "targets": ["Part"]}));
    run(&mut part, "solid.box", json!({"length": 20, "width": 15, "height": 3, "corner": [45, 10, 5], "operation": "cut", "targets": ["Part"]}));
    run(&mut part, "solid.cylinder", json!({"diameter": 6, "height": 10, "base": [70, 40, -1], "operation": "cut", "targets": ["Part"]}));
    run(&mut part, "solid.cylinder", json!({"diameter": 4, "height": 6, "base": [10, 10, 3], "operation": "cut", "targets": ["Part"]}));
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.0, "bracket-anchor");
    let read = run(&mut s, "scan.reconstruct", json!({}));
    let proposals = read["proposals"].as_array().unwrap().clone();
    let built = format!("{scan} Reconstructed");
    for c in &proposals {
        run(&mut s, c["command"].as_str().unwrap(), c["params"].clone());
    }
    // What the prisms leave of the scan unexplained is built piece by piece: the holes.
    run(&mut s, "scan.reconstruct_rest", json!({}));
    let anchored_cut = |s: &Session| {
        s.doc.features.iter().find(|f| f.name.starts_with("Cut Hole from Scan")).and_then(|f| match &f.kind {
            solidcraft_doc::FeatureKind::Extrude { sketch, .. } => match s.doc.feature(sketch.0).map(|k| &k.kind) {
                Some(solidcraft_doc::FeatureKind::Sketch { plane: solidcraft_doc::PlaneRef::Placed { origin, .. }, .. }) => {
                    Some(origin.iter().map(|e| s.doc.eval(e, solidcraft_doc::expr::Kind::Length).unwrap()).collect::<Vec<f64>>())
                }
                _ => None,
            },
            _ => None,
        })
    };
    let at = anchored_cut(&s).expect("the cut's sketch is on an expressed plane");
    // Its one Cut Hole from Scan is the blind hole, cut to its depth, not Through All.
    assert!(
        s.doc
            .features
            .iter()
            .filter(|f| f.name.starts_with("Cut Hole from Scan"))
            .all(|f| matches!(&f.kind, solidcraft_doc::FeatureKind::Extrude { extent, .. } if !extent.through_all)),
        "the blind hole keeps its depth"
    );
    let before = volume(&s, &built);
    // The plate's thickness: the parameter of the first prism, the one the others stand on.
    let thick = s
        .doc
        .features
        .iter()
        .find(|f| matches!(f.kind, solidcraft_doc::FeatureKind::Extrude { .. }))
        .and_then(|f| f.param_names.first().cloned())
        .unwrap();
    let value = s.doc.eval(&thick, solidcraft_doc::expr::Kind::Length).unwrap();
    run(&mut s, "parameters.change", json!({"name": thick, "expression": format!("{} mm", value + 1.0)}));
    let moved = anchored_cut(&s).unwrap();
    let rise: Vec<f64> = moved.iter().zip(&at).map(|(a, b)| a - b).collect();
    assert!(
        rise.iter().any(|d| (d - 1.0).abs() < 1e-9) && rise.iter().all(|d| d.abs() < 1e-9 || (d - 1.0).abs() < 1e-9),
        "the mouth rose with the plate: {rise:?}"
    );
    assert!(volume(&s, &built) > before, "a thicker plate holds more");
}

/// One of the known-answer parts in `tests/fixtures/rulercraft-known` (RulerCraft's, MIT OR Apache-2.0) as a scan,
/// run through Scan to CAD: the design, the rebuilt body's name and the scan's own volume. Clean meshes of parts
/// whose answers are fixed in advance.
fn known_part_rebuilt(name: &str) -> (Session, String, f64) {
    let (s, built, scan_volume, _) = known_part_to_cad(name, json!({}));
    (s, built, scan_volume)
}

/// [`known_part_rebuilt`] with `params` for Scan to CAD, and its reply.
fn known_part_to_cad(name: &str, params: Value) -> (Session, String, f64, Value) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/fixtures/rulercraft-known/{name}.stl"));
    let mut s = Session::default();
    run(&mut s, "file.insert_mesh", json!({"path": path.to_string_lossy()}));
    let scan = s.model.state().bodies.iter().find(|b| b.body.is_mesh()).map(|b| b.name.clone()).unwrap();
    let scan_volume = volume(&s, &scan);
    // Where the part is, as the known design has it: not squared to the world first.
    let mut params = params;
    if params.get("square").is_none() {
        params["square"] = json!(false);
    }
    let reply = run(&mut s, "scan.to_cad", params);
    (s, format!("{scan} Reconstructed"), scan_volume, reply)
}

/// How far Scan to CAD's rebuilt volume is from the scan's own, as a share of it, for a known-answer part; a part
/// nothing was built from is infinitely far.
fn known_part_off(name: &str) -> f64 {
    let (s, built, scan_volume) = known_part_rebuilt(name);
    match s.model.state().body(&built).and_then(|b| b.body.volume_at(0.01)) {
        Some(v) => ((v - scan_volume) / scan_volume).abs(),
        None => f64::INFINITY,
    }
}

/// The known-answer parts of `tests/fixtures/rulercraft-known`.
const KNOWN_PARTS: [&str; 14] = [
    "bracket",
    "chamfer",
    "counterbore",
    "countersink",
    "fillet",
    "hole-block",
    "l-chamfer",
    "l-fillet",
    "l-plate",
    "parallel-bracket",
    "round-plate",
    "sphere-seat",
    "stepped-cylinder",
    "window",
];

/// Scan to CAD on every known-answer part: the rebuilt volume within a quarter of a percent of the scan's. Plates with
/// holes, pockets, bosses and a window; chamfers of one distance and of two; a plate with three holes of three sizes
/// (a coarse CAD mesh's long triangles read as noise, and its small holes were smoothed away); a stepped cylinder.
#[test]
fn scan_to_cad_rebuilds_the_known_parts_to_their_volume() {
    let wrong: Vec<(&str, f64)> = KNOWN_PARTS.into_iter().map(|name| (name, known_part_off(name))).filter(|(_, off)| *off >= 0.0025).collect();
    assert!(wrong.is_empty(), "off by more than 0.25 % of the scan's volume: {wrong:?}");
}

/// The known-answer parts whose answer is the design they were made from (`<name>.solidcraft.json`,
/// RulerCraft's commands, which SolidCraft runs as they are).
const KNOWN_DESIGNS: [&str; 10] =
    ["bracket", "chamfer", "counterbore", "countersink", "fillet", "l-chamfer", "l-fillet", "l-plate", "round-plate", "window"];

/// The known-answer parts `generate_known.py` makes (their answer a `<name>.json` of bounds and
/// fits, not a design), each as the commands that make the exact part its STL facets: read off the
/// script, which never changes the answers.
const KNOWN_MADE: [(&str, &str); 4] = [
    // A 60 × 30 × 10 block, through holes R 1.5, 2.5 and 4 at x 10, 30 and 50 on y 15.
    (
        "hole-block",
        r#"[["solid.box", {"length": 60, "width": 30, "height": 10, "body_name": "Part"}],
            ["solid.cylinder", {"radius": 1.5, "height": 12, "base": [10, 15, -1], "operation": "cut", "targets": ["Part"]}],
            ["solid.cylinder", {"radius": 2.5, "height": 12, "base": [30, 15, -1], "operation": "cut", "targets": ["Part"]}],
            ["solid.cylinder", {"radius": 4, "height": 12, "base": [50, 15, -1], "operation": "cut", "targets": ["Part"]}]]"#,
    ),
    // The U of corners (0, 0), (40, 0), (40, 20), (32, 20), (32, 8), (8, 8), (8, 20), (0, 20) in
    // x and z, 20 deep along y: a block with a slot 24 wide and 12 deep through it.
    (
        "parallel-bracket",
        r#"[["solid.box", {"length": 40, "width": 20, "height": 20, "body_name": "Part"}],
            ["solid.box", {"corner": [8, -1, 8], "length": 24, "width": 22, "height": 13, "operation": "cut", "targets": ["Part"]}]]"#,
    ),
    // A disc R 15 from z -3 to 6, a bowl of the ball R 12 about (0, 0, 12) cut in its top.
    (
        "sphere-seat",
        r#"[["solid.cylinder", {"radius": 15, "height": 9, "base": [0, 0, -3], "body_name": "Part"}],
            ["solid.sphere", {"radius": 12, "center": [0, 0, 12], "operation": "cut", "targets": ["Part"]}]]"#,
    ),
    // R 10 from z 0 to 10, then R 6 to 20.
    (
        "stepped-cylinder",
        r#"[["solid.cylinder", {"radius": 10, "height": 10, "base": [0, 0, 0], "body_name": "Part"}],
            ["solid.cylinder", {"radius": 6, "height": 10, "base": [0, 0, 10], "operation": "join", "targets": ["Part"]}]]"#,
    ),
];

/// The true part of a known-answer design, made from its commands in a session of its own and kept
/// as a STEP file at the returned path.
fn known_part_truth(name: &str) -> std::path::PathBuf {
    let mut truth = Session::default();
    if let Some((_, steps)) = KNOWN_MADE.iter().find(|(n, _)| *n == name) {
        let steps: Value = serde_json::from_str(steps).unwrap();
        for step in steps.as_array().unwrap() {
            run(&mut truth, step[0].as_str().unwrap(), step[1].clone());
        }
    } else {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/fixtures/rulercraft-known/{name}.solidcraft.json"));
        let design: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for step in design["commands"].as_array().unwrap() {
            run(&mut truth, step["command"].as_str().unwrap(), step["params"].clone());
        }
    }
    let dir = std::env::temp_dir().join(format!("solidcraft-known-truth-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("truth.step");
    run(&mut truth, "file.export", json!({"path": out}));
    out
}

/// Scan to CAD on each known-answer part, the ten designs and the four `generate_known.py` makes
/// ([`KNOWN_MADE`]), is held to the part itself, both ways: nowhere farther
/// off than 0.05 mm, the `position` bar `tests/scan-bench.toml` holds a prismatic part to at its
/// least noise (sigma 0.02). These scans have no noise at all (their points lie on the part; only
/// the facets between them cut its curves), so they meet at least the least-noise bar. Volume alone
/// passed a chamfer cut the wrong way round and would pass a hole put in the wrong place.
#[test]
fn scan_to_cad_rebuilds_the_known_designs_where_the_part_is() {
    let mut off = Vec::new();
    for name in KNOWN_DESIGNS.into_iter().chain(KNOWN_MADE.map(|(n, _)| n)) {
        let truth = known_part_truth(name);
        let (mut s, built, _) = known_part_rebuilt(name);
        if s.model.state().body(&built).is_none() {
            off.push(format!("{name}: nothing built"));
            continue;
        }
        let part = run(&mut s, "file.insert_step", json!({"path": truth}))["created_bodies"][0].as_str().unwrap().to_string();
        let _ = std::fs::remove_dir_all(truth.parent().unwrap());
        let r = run(&mut s, "inspect.compare", json!({"a": part, "b": built}));
        let (ab, ba) = (
            r["deviation"]["a_to_b"]["max_mm"].as_f64().unwrap_or(f64::INFINITY),
            r["deviation"]["b_to_a"]["max_mm"].as_f64().unwrap_or(f64::INFINITY),
        );
        if ab > 0.05 || ba > 0.05 {
            off.push(format!(
                "{name}: part to model {ab:.3} mm at {}, model to part {ba:.3} mm at {}",
                r["deviation"]["a_to_b"]["at"], r["deviation"]["b_to_a"]["at"]
            ));
        }
    }
    assert!(off.is_empty(), "farther than 0.05 mm from the part:\n{}", off.join("\n"));
}

/// A chamfer of two distances is cut the right way round. The known plate's four top edges are cut 2 mm along the top
/// and 1 mm down the side: a probe 1.5 mm in from a side, straight down, meets the chamfer's slope (7.75 mm up), not
/// the top (8), and the volume cannot tell the two ways round apart.
#[test]
fn a_chamfer_of_two_distances_is_cut_with_its_longer_leg_along_the_top() {
    let (s, built, _) = known_part_rebuilt("chamfer");
    let down = Vec3::new(0.0, 0.0, -1.0);
    // 1.5 mm in from each of the four sides of the 50 x 30 plate.
    for (x, y) in [(25.0, 1.5), (25.0, 28.5), (1.5, 15.0), (48.5, 15.0)] {
        let at = super::entry_on_body(&s, &built, Vec3::new(x, y, 10.0), down, 5.0).expect("the probe meets the plate");
        assert!((at.z - 7.75).abs() < 0.02, "at ({x}, {y}) the chamfer's slope is 7.75 mm up, not {}", at.z);
    }
}

/// What Scan to CAD builds is edited by name: a plate's depth is `thickness`, a hole's size `hole1_diameter`. An L
/// bracket's thickness read as 5 and then 10 mm gives exactly twice the volume; a smaller `hole1_diameter` leaves
/// more of the counterbore plate: each name drives the feature it names.
#[test]
fn scan_to_cad_names_a_plates_thickness_and_a_holes_diameter() {
    let (mut s, built, _) = known_part_rebuilt("l-plate");
    run(&mut s, "parameters.change", json!({"name": "thickness", "expression": "5 mm"}));
    let thin = volume(&s, &built);
    run(&mut s, "parameters.change", json!({"name": "thickness", "expression": "10 mm"}));
    let thick = volume(&s, &built);
    assert!((thick / thin - 2.0).abs() < 1e-6, "{thin} then {thick}");

    let (mut s, built, _) = known_part_rebuilt("counterbore");
    let before = volume(&s, &built);
    run(&mut s, "parameters.change", json!({"name": "hole1_diameter", "expression": "1 mm"}));
    assert!(volume(&s, &built) > before, "a smaller hole leaves more of the plate");
}

/// Scan to CAD's loss report is built from what the steps, the rest rounds and the verdict say, each loss with a code, a
/// severity and where, and a tolerance that is a large share of the part's size is named (a verdict read at it cannot
/// see what it hides).
#[test]
fn the_loss_report_lists_steps_pieces_places_and_a_coarse_tolerance() {
    let rest = json!({"rounds": [
        {"piece": 0, "area": 31.5, "proposed": ["scan.cut_it"], "kept": []},
        {"piece": 1, "area": 9.0, "proposed": [], "kept": [], "note": "the shapes make no prism"},
        {"piece": 2, "area": 5.0, "proposed": ["scan.cut_it"], "kept": ["scan.cut_it"], "note": "built"},
    ]});
    let verdict = json!({
        "issues": [{"code": "no_plan", "detail": "no plan"}, {"code": "out_of_tolerance", "detail": "78 % of the scan is within"}],
        "places": [{"at": [1, 2, 3], "depth": 0.9, "area": 40.0, "kind": "missing"}, {"at": [4, 5, 6], "depth": 0.3, "area": 10.0, "kind": "extra"}],
    });
    let losses = super::rest::losses_after(Some(&rest), Some(&verdict));
    let codes: Vec<&str> = losses.iter().map(|l| l.code.as_str()).collect();
    assert_eq!(codes, ["rest_step_not_kept", "unexplained_piece", "out_of_tolerance", "missing_feature", "extra_material"]);
    assert_eq!((losses[0].area, losses[0].subject.as_str()), (Some(31.5), "piece 1"));
    assert_eq!((losses[3].at, losses[3].severity.as_str()), (Some([1.0, 2.0, 3.0]), "lost"));
    assert_eq!(losses[4].severity, "degraded");
    assert!(super::rest::losses_after(None, None).is_empty());
    assert!(super::rest::coarse_tolerance(5.1, 67.0).is_some(), "5.1 mm on a 67 mm plate hides its small holes");
    assert!(super::rest::coarse_tolerance(0.1, 67.0).is_none());
    assert_eq!(super::rest::subject_of("scan.hole_it", &json!({"hole": 1})), "hole 2");
    assert_eq!(super::rest::subject_of("scan.extrude_it", &json!({})), "scan.extrude_it");
}

/// A part Scan to CAD rebuilds has no losses to list. The plate with three holes read at a tolerance of 5 mm (what
/// Survey advised before it stopped reading a CAD mesh's long triangles as noise) loses two of them, and the report
/// says why first: the tolerance is too coarse to see them.
#[test]
fn scan_to_cad_reports_no_losses_on_a_clean_rebuild_and_a_coarse_tolerance_on_a_lossy_one() {
    // Every known part: nothing lost or degraded (a step taken back that the model did not need is only a note).
    for name in KNOWN_PARTS {
        let (_, _, _, reply) = known_part_to_cad(name, json!({}));
        let serious: Vec<&Value> = reply["losses"].as_array().into_iter().flatten().filter(|l| l["severity"] != "note").collect();
        assert!(serious.is_empty(), "{name}: {serious:?}");
    }
    let (s, built, scan_volume, reply) = known_part_to_cad("hole-block", json!({"tolerance": 5.0}));
    assert_eq!(reply["losses"][0]["code"], "coarse_tolerance", "{reply}");
    assert_eq!(reply["losses"][0]["severity"], "note", "{reply}");
    let off = (volume(&s, &built) - scan_volume).abs() / scan_volume;
    assert!(off > 0.01, "the holes are lost at that tolerance ({off}), which the note names");
}

/// Stacked Extrudes from Scan decides which of a slice's profiles are material from the cut itself (a point inside
/// each lies inside an odd number of the cut's loops), not from which outline is another's hole.
/// Two circles that cross make a lens and two crescents, none any other's hole: read by holes,
/// all three were material, and a wheel's lip a slice grazed was extruded whole into a lid
/// (2026-11-29). The lens, inside both loops, is not material.
#[test]
fn stack_its_slice_of_two_crossing_loops_keeps_the_crescents_and_not_the_lens() {
    let mut s = Session::default();
    let made = run(&mut s, "sketch.create", json!({"plane": "XY", "name": "Crossing"}));
    let id = made["sketch"].as_u64().expect("a sketch id");
    run(&mut s, "sketch.circle.center", json!({"center": [0, 0], "radius": 10}));
    run(&mut s, "sketch.circle.center", json!({"center": [12, 0], "radius": 10}));
    run(&mut s, "sketch.finish", json!({}));
    let ring = |cx: f64| -> Vec<cad_values::Vec2> {
        (0..64)
            .map(|k| std::f64::consts::TAU * f64::from(k) / 64.0)
            .map(|a| cad_values::Vec2::new(cx + 10.0 * a.det_cos(), 10.0 * a.det_sin()))
            .collect()
    };
    s.refresh();
    let areas: Vec<f64> = s.model.state().sketch(id).expect("the sketch").profiles.iter().map(|p| p.area).collect();
    assert_eq!(areas.len(), 3, "a lens and two crescents: {areas:?}");
    let material = super::shapes::material_in_section(&mut s, id, &[ring(0.0), ring(12.0)], 0.0);
    let kept: Vec<f64> = material.iter().map(|&k| areas[k]).collect();
    let lens = areas.iter().copied().fold(f64::INFINITY, f64::min);
    assert_eq!(kept.len(), 2, "the two crescents: {kept:?} of {areas:?}");
    assert!(kept.iter().all(|a| *a > lens), "not the lens: {kept:?} of {areas:?}");
}

/// A tube whose outside narrows 14° (Ø 60 to 50 over 20 mm) and whose bore widens 5.7° (Ø 40 to
/// 44), scanned and stacked: one slab whose outline is extruded tapered by its own lean
/// and whose bore is cut tapered by its own. Its sides are where the part's are at every height
/// (within 0.05 mm), where slabs cut by a share of the part's size made seven straight steps
/// standing up to 0.37 mm off (a wheel's 8° barrel, 2026-11-29: steps 2–4 mm off).
#[test]
fn stack_it_builds_a_tube_drafted_both_ways_tapered_not_in_steps() {
    let mut part = Session::default();
    run(&mut part, "sketch.create", json!({"plane": "XY"}));
    run(&mut part, "sketch.circle.center", json!({"center": [0, 0], "radius": 30}));
    run(&mut part, "sketch.finish", json!({}));
    run(&mut part, "solid.extrude", json!({"distance": 20, "taper": -(0.25f64.det_atan().to_degrees()), "body_name": "Tube"}));
    run(&mut part, "sketch.create", json!({"plane": "XY"}));
    run(&mut part, "sketch.circle.center", json!({"center": [0, 0], "radius": 20}));
    run(&mut part, "sketch.finish", json!({}));
    run(&mut part, "solid.extrude", json!({"distance": 20, "taper": 0.1f64.det_atan().to_degrees(), "operation": "cut", "targets": ["Tube"]}));
    let truth = volume(&part, "Tube");
    let (mut s, scan) = scanned(&part, "Tube", 1, "stacked-tube");
    let done = run(&mut s, "scan.stack_it", json!({"body": scan}));
    let built = format!("{scan} Reconstructed");
    let v = volume(&s, &built);
    assert!((v - truth).abs() < 0.01 * truth, "{v} mm³ against the part's {truth}: {done}");
    assert!(done["note"].as_str().is_some_and(|n| n.starts_with("2 features by loop")), "its outline and its bore: {done}");
    for z in 1..20 {
        let z = f64::from(z);
        let (want_out, want_bore) = (30.0 - 0.25 * z, 20.0 + 0.1 * z);
        // Each probe runs 2 mm either side of where the wall should be.
        let outside = super::entry_on_body(&s, &built, Vec3::new(want_out, 0.0, z), Vec3::new(-1.0, 0.0, 0.0), 2.0).expect("the outside");
        let bore = super::entry_on_body(&s, &built, Vec3::new(want_bore, 0.0, z), Vec3::new(1.0, 0.0, 0.0), 2.0).expect("the bore");
        assert!((outside.x - want_out).abs() < 0.05, "outside at z {z}: {} against {want_out}: {done}", outside.x);
        assert!((bore.x - want_bore).abs() < 0.05, "bore at z {z}: {} against {want_bore}: {done}", bore.x);
    }
}

/// A D-shaped pad (a disc of r 30 cut flat at x 15) whose walls lean 4° about its middle height,
/// scanned and stacked. Its round wall meets its flat one at a corner, which the kernel would not
/// extrude tapered both ways from one sketch, and Stacked Extrudes from Scan built such a loop square without a
/// word (a cast flange, 2026-12-08: ten drafted loops of nineteen), then as two tapered extrudes
/// from the one sketch. The kernel tapers it now (2026-12-09): one tapered extrude, the walls
/// the part's at every height, where square ones stand up to 0.7 mm off.
#[test]
fn stack_it_builds_a_drafted_loop_whose_arc_meets_a_line_at_a_corner() {
    let mut part = Session::default();
    run(&mut part, "sketch.create", json!({"plane": "XY"}));
    run(&mut part, "sketch.circle.center", json!({"center": [0, 0], "radius": 30}));
    run(&mut part, "sketch.finish", json!({}));
    run(&mut part, "solid.extrude", json!({"distance": 20, "body_name": "Pad"}));
    run(&mut part, "solid.box", json!({"corner": [15, -40, -1], "length": 30, "width": 80, "height": 22, "operation": "cut", "targets": ["Pad"]}));
    run(
        &mut part,
        "solid.draft",
        json!({"faces": [[-30, 0, 10], [15, 0, 10]], "angle": "4 deg", "neutral": {"origin": [0, 0, 10], "normal": [0, 0, 1]}, "body": "Pad"}),
    );
    let (mut s, scan) = scanned(&part, "Pad", 1, "stacked-drafted-d");
    let done = run(&mut s, "scan.stack_it", json!({"body": scan}));
    let built = format!("{scan} Reconstructed");
    let note = done["note"].as_str().unwrap_or_default();
    assert!(!note.contains("two tapered extrudes from one sketch") && !note.contains("Built square") && !note.contains("Draft feature"), "{done}");
    let wall = |s: &Session, body: &str, from: f64, way: f64, z: f64| {
        super::entry_on_body(s, body, Vec3::new(from, 0.0, z), Vec3::new(way, 0.0, 0.0), 3.0).map(|p| p.x)
    };
    for z in [2.0, 6.0, 10.0, 14.0, 18.0] {
        for (from, way) in [(-30.0, 1.0), (15.0, -1.0)] {
            let (want, got) = (wall(&part, "Pad", from, way, z).expect("the part's wall"), wall(&s, &built, from, way, z).expect("the wall built"));
            assert!((got - want).abs() < 0.1, "the wall from x {from} at z {z}: {got} against the part's {want}: {done}");
        }
    }
    let lean = wall(&part, "Pad", 15.0, -1.0, 18.0).unwrap() - wall(&part, "Pad", 15.0, -1.0, 2.0).unwrap();
    assert!((lean.abs() - 16.0 * 4f64.to_radians().det_tan()).abs() < 0.01, "the part's own wall leans 4°: {lean}");
}

/// Fit Features to Scan sets a value a builder read wrong back to the part's: a pad 60 × 40 ×
/// 10 scanned, modelled 9.6 tall, comes back 10.0 tall (its depth stepped a tolerance at a time),
/// the scan and the model agreeing better both ways, and no feature added. A pad modelled right
/// is left as it is.
#[test]
fn fit_features_sets_a_depth_read_wrong_back_to_the_parts() {
    let pad = |s: &mut Session, height: f64| {
        run(s, "sketch.create", json!({"plane": "XY"}));
        run(s, "sketch.rectangle.two_point", json!({"p0": [0, 0], "p1": [60, 40]}));
        run(s, "sketch.finish", json!({}));
        run(s, "solid.extrude", json!({"distance": height, "body_name": "Pad", "name": "Pad"}));
    };
    let mut part = Session::default();
    pad(&mut part, 10.0);
    let (mut s, scan) = scanned(&part, "Pad", 1, "fit-features");
    run(&mut s, "scan.tolerance", json!({"body": scan, "tolerance": 0.1}));
    pad(&mut s, 9.6);
    let features = s.doc.features.len();
    let done = run(&mut s, "scan.fit_features", json!({"scan": scan, "body": "Pad"}));
    let changed = done["changed"].as_array().unwrap_or_else(|| panic!("{done}"));
    assert!(changed.iter().any(|c| c["feature"] == "Pad" && (c["to"].as_f64().unwrap() - 10.0).abs() < 1e-6), "{done}");
    assert!(done["after"]["scan"].as_f64().unwrap() > done["before"]["scan"].as_f64().unwrap(), "{done}");
    assert!(done["after"]["model"].as_f64().unwrap() > done["before"]["model"].as_f64().unwrap(), "{done}");
    assert_eq!(s.doc.features.len(), features, "values only: {done}");
    // Right already: nothing to change.
    let again = run(&mut s, "scan.fit_features", json!({"scan": scan, "body": "Pad"}));
    assert!(again["changed"].as_array().is_some_and(Vec::is_empty), "{again}");
}

/// With a round after it, the pad's depth is searched with the timeline rolled back to before the
/// round (the round is not built again at every try), then the whole built again and judged: the
/// depth comes back 10.0, the round still builds, and the design ends with every feature active.
#[test]
fn fit_features_searches_before_the_rounds_and_judges_the_whole() {
    let pad = |s: &mut Session, height: f64| {
        run(s, "sketch.create", json!({"plane": "XY"}));
        run(s, "sketch.rectangle.two_point", json!({"p0": [0, 0], "p1": [60, 40]}));
        run(s, "sketch.finish", json!({}));
        run(s, "solid.extrude", json!({"distance": height, "body_name": "Pad", "name": "Pad"}));
        run(s, "solid.fillet", json!({"edges": [[30, 0, height], [30, 40, height]], "radius": 2, "name": "Pad Round"}));
    };
    let mut part = Session::default();
    pad(&mut part, 10.0);
    let (mut s, scan) = scanned(&part, "Pad", 1, "fit-features-rounds");
    run(&mut s, "scan.tolerance", json!({"body": scan, "tolerance": 0.1}));
    pad(&mut s, 9.6);
    let done = run(&mut s, "scan.fit_features", json!({"scan": scan, "body": "Pad"}));
    let changed = done["changed"].as_array().unwrap_or_else(|| panic!("{done}"));
    assert!(changed.iter().any(|c| c["feature"] == "Pad" && (c["to"].as_f64().unwrap() - 10.0).abs() < 1e-6), "{done}");
    assert!(done["after"]["model"].as_f64().unwrap() > done["before"]["model"].as_f64().unwrap(), "{done}");
    assert!(s.doc.marker.is_none(), "rolled to the end again: {done}");
    assert!(s.model.results.iter().all(|r| r.error.is_none()), "{done}");
}

/// Fit Features to Scan weighs a try by the edges on a spline or traced curve it builds again: a
/// box and a post joined (lines and circles) count none, the cross pin joined to the post last
/// (two cylinders meeting on a traced curve) counts its own, and building from the first feature
/// counts the same as building the pin alone.
#[test]
fn fit_features_counts_only_the_freeform_edges_a_try_builds_again() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"corner": [0, 0, 0], "length": 40, "width": 40, "height": 10, "body_name": "Pad"}));
    run(&mut s, "solid.cylinder", json!({"radius": 10, "height": 30, "base": [20, 20, 0], "axis": "Z", "operation": "join", "targets": ["Pad"]}));
    let plain = s.doc.features.len();
    assert_eq!(crate::cmd::scan::fit_features::freeform_rebuilt(&s, 0), 0, "lines and circles only");
    run(&mut s, "solid.cylinder", json!({"radius": 6, "height": 40, "base": [0, 20, 22], "axis": "X", "operation": "join", "targets": ["Pad"]}));
    let pin = crate::cmd::scan::fit_features::freeform_rebuilt(&s, plain);
    assert!(pin > 0, "the pin meets the post on a traced curve");
    assert_eq!(crate::cmd::scan::fit_features::freeform_rebuilt(&s, 0), pin, "the features before it add none");
    assert_eq!(crate::cmd::scan::fit_features::freeform_rebuilt(&s, s.doc.features.len()), 0, "nothing built again");
}

/// A feature the kernel refuses is taken out of the timeline again when a scan step goes on
/// another way: a round of 100 mm on a 10 mm box's edge is refused, and the 1 mm round tried after
/// it is the only feature added. Refused, a feature stays in the design, failed: Stacked Extrudes from Scan left 12
/// of its slabs' tapered extrudes so in a wheel's timeline, built straight after, and the design
/// would not save (2026-11-30).
#[test]
fn a_feature_the_kernel_refuses_is_taken_out_and_leaves_no_failed_feature() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 10, "width": 10, "height": 10, "body_name": "Box"}));
    let features = |s: &Session| s.doc.features.len();
    let before = features(&s);
    let too_big = json!({"edges": [[5, 0, 10]], "radius": 100});
    assert!(super::shapes::feature_or_take_back(&mut s, "solid.fillet", too_big).is_err(), "a 100 mm round on a 10 mm box");
    assert_eq!(features(&s), before, "the refused round is taken out");
    super::shapes::feature_or_take_back(&mut s, "solid.fillet", json!({"edges": [[5, 0, 10]], "radius": 1})).unwrap();
    assert_eq!(features(&s), before + 1);
    assert!(s.doc.features.iter().all(|f| s.model.result(f.id).is_none_or(|r| r.error.is_none())), "no failed feature left");
}

/// A bracket with no round shape (an L, 60 × 40 × 30), turned 25° and 17° off the grid: no axis,
/// so Stacked Extrudes from Scan was refused. Stacked along whichever way its walls stand, it is one slab, its
/// volume the part's within 1 %: its cut (a CAD mesh's, a point or two along each side) keeps its
/// corners, where an arc through three points rounded one into a half circle, 7 % too much.
#[test]
fn stack_it_stacks_a_part_with_no_axis_along_its_walls() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"corner": [0, 0, 0], "length": 60, "width": 10, "height": 30, "body_name": "Bracket"}));
    run(&mut part, "solid.box", json!({"corner": [0, 10, 0], "length": 10, "width": 30, "height": 30, "operation": "join", "targets": ["Bracket"]}));
    run(&mut part, "solid.move", json!({"bodies": ["Bracket"], "axis": [1, 0, 0], "angle": "25 deg"}));
    run(&mut part, "solid.move", json!({"bodies": ["Bracket"], "axis": [0, 1, 0], "angle": "17 deg"}));
    let truth = volume(&part, "Bracket");
    let (mut s, scan) = scanned(&part, "Bracket", 1, "stacked-bracket");
    let done = run(&mut s, "scan.stack_it", json!({"body": scan}));
    let v = volume(&s, &format!("{scan} Reconstructed"));
    assert!((v - truth).abs() < 0.01 * truth, "{v} mm³ against the part's {truth}: {done}");
    assert!(done["note"].as_str().is_some_and(|n| n.starts_with("1 features by loop")), "one outline: {done}");
    // Asked for slabs, it is the one slab it was.
    let (mut s, scan) = scanned(&part, "Bracket", 1, "stacked-bracket-slabs");
    let done = run(&mut s, "scan.stack_it", json!({"body": scan, "features": false}));
    assert!(done["note"].as_str().is_some_and(|n| n.starts_with("1 slabs")), "one slab: {done}");
}

/// A plate 60 x 40 x 8 with a pocket 5 mm deep, a hole through it and a block on top whose top
/// edges are rounded by 2 mm: stacked, it is four features, one for each loop of its slices for
/// as long as the loop lasts (the plate, the block, the pocket, the hole), and the block's round
/// is a fillet. As slabs it is cut wherever any loop changes, each slab sketching every loop
/// again, and the round is a slab for each slice (a cast flange 19 mm tall: 23 slabs, 11 of them
/// steps 0.4 mm apart, 1,618 faces; by its loops 19 features and 278 faces, 2026-12-07).
#[test]
fn stack_it_builds_a_feature_for_each_loop_and_fillets_a_rounded_edge() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"corner": [0, 0, 0], "length": 60, "width": 40, "height": 8, "body_name": "Part"}));
    run(&mut part, "solid.box", json!({"corner": [6, 8, 3], "length": 20, "width": 12, "height": 5, "operation": "cut", "targets": ["Part"]}));
    run(&mut part, "solid.cylinder", json!({"base": [50, 30, -1], "radius": 4, "height": 10, "operation": "cut", "targets": ["Part"]}));
    run(&mut part, "solid.box", json!({"corner": [32, 6, 8], "length": 16, "width": 14, "height": 6, "operation": "join", "targets": ["Part"]}));
    run(&mut part, "solid.fillet", json!({"edges": [[40, 6, 14], [40, 20, 14], [32, 13, 14], [48, 13, 14]], "radius": 2, "body": "Part"}));
    let truth = volume(&part, "Part");
    let (mut s, scan) = scanned(&part, "Part", 1, "stacked-features");
    let done = run(&mut s, "scan.stack_it", json!({"body": scan, "direction": [0, 0, 1]}));
    let built = format!("{scan} Reconstructed");
    let note = done["note"].as_str().unwrap_or_default();
    assert!(note.starts_with("4 features by loop"), "the plate, the block, the pocket and the hole: {done}");
    let v = volume(&s, &built);
    assert!((v - truth).abs() < 0.01 * truth, "{v} mm³ against the part's {truth}: {done}");
    let names: Vec<&str> = s.doc.features.iter().map(|f| f.name.as_str()).collect();
    assert!(names.iter().any(|n| n.starts_with("Fillet from Scan")), "the block's round is a fillet: {names:?}");
    assert_eq!(names.iter().filter(|n| n.starts_with("Pocket from Scan")).count(), 2, "the pocket's sketch and its cut: {names:?}");
    assert!(s.doc.features.iter().all(|f| s.model.result(f.id).is_none_or(|r| r.error.is_none())), "no failed feature left");
    // The pocket's floor is where the part's is, and the block's top.
    let floor = super::entry_on_body(&s, &built, Vec3::new(16.0, 14.0, 6.0), Vec3::new(0.0, 0.0, -1.0), 5.0).expect("the pocket's floor");
    let top = super::entry_on_body(&s, &built, Vec3::new(40.0, 13.0, 16.0), Vec3::new(0.0, 0.0, -1.0), 5.0).expect("the block's top");
    assert!((floor.z - 3.0).abs() < 0.1 && (top.z - 14.0).abs() < 0.1, "floor {} top {}: {done}", floor.z, top.z);
}

/// A plate with three pockets 5 mm deep and one 2 mm deep, and a block on top: stacked, the three
/// alike in depth cut to one named depth, `pocket_depth`, and the shallow one keeps its own
/// number, so editing the depth (or Fit Features to Scan) moves the three together. As three
/// literal copies Fit Features to Scan moved one of a bracket's three pockets alone (2026-12-14).
#[test]
fn stack_it_names_one_depth_for_pockets_alike() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"corner": [0, 0, 0], "length": 80, "width": 50, "height": 8, "body_name": "Part"}));
    for x in [4.0, 22.0, 40.0] {
        run(&mut part, "solid.box", json!({"corner": [x, 6, 3], "length": 12, "width": 10, "height": 5, "operation": "cut", "targets": ["Part"]}));
    }
    run(&mut part, "solid.box", json!({"corner": [60, 6, 6], "length": 12, "width": 10, "height": 2, "operation": "cut", "targets": ["Part"]}));
    run(&mut part, "solid.box", json!({"corner": [20, 28, 8], "length": 30, "width": 14, "height": 6, "operation": "join", "targets": ["Part"]}));
    let (mut s, scan) = scanned(&part, "Part", 1, "stacked-pockets-alike");
    let done = run(&mut s, "scan.stack_it", json!({"body": scan, "direction": [0, 0, 1]}));
    let built = format!("{scan} Reconstructed");
    let note = done["note"].as_str().unwrap_or_default();
    let listed = run(&mut s, "parameters.list", json!({}));
    let params = listed["parameters"].as_array().cloned().unwrap_or_default();
    let named_by = |user: &str| params.iter().filter(|p| p["expression"].as_str() == Some(user)).count();
    assert!(params.iter().any(|p| p["name"] == "pocket_depth" && p["source"] == "user"), "one named depth: {listed}\n{done}");
    assert!(params.iter().all(|p| p["name"] != "pocket_depth_2"), "the shallow pocket keeps its own number: {listed}");
    assert_eq!(named_by("pocket_depth"), 3, "the three deep pockets name it: {listed}");
    assert!(note.contains("share one depth, `pocket_depth`"), "said: {note}");
    // Made deeper by name, the three floors go down together; the shallow one stays.
    let floor = |s: &Session, x: f64| super::entry_on_body(s, &built, Vec3::new(x, 11.0, 7.9), Vec3::new(0.0, 0.0, -1.0), 8.0).map(|p| p.z);
    let before: Vec<f64> = [10.0, 28.0, 46.0, 66.0].iter().filter_map(|x| floor(&s, *x)).collect();
    assert_eq!(before.len(), 4, "four floors: {before:?}");
    let depth = params.iter().find(|p| p["name"] == "pocket_depth").and_then(|p| p["value"].as_f64()).unwrap_or_default();
    run(&mut s, "parameters.change", json!({"name": "pocket_depth", "expression": format!("{} mm", depth + 1.0)}));
    let after: Vec<f64> = [10.0, 28.0, 46.0, 66.0].iter().filter_map(|x| floor(&s, *x)).collect();
    assert_eq!(after.len(), 4, "four floors after: {after:?}");
    for i in 0..3 {
        assert!((before[i] - after[i] - 1.0).abs() < 1e-6, "pocket {i} 1 mm deeper: {before:?} -> {after:?}");
    }
    assert!((before[3] - after[3]).abs() < 1e-6, "the shallow pocket stays: {before:?} -> {after:?}");
}

/// A plate with a hole, a pin standing in the hole clear of its wall (a pump's impeller seen
/// through its opening) and a boss apart from it: cut through, Section to Sketch draws all four
/// loops, and each became a body when the cut was extruded (2026-11-29: a disc in the adaptor
/// plate's opening and five stray bodies). `loops: main` draws the plate and its hole alone;
/// `loops` at a point on the pin draws the pin.
#[test]
fn section_to_sketch_draws_the_main_loop_and_its_holes_or_the_loops_picked() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"corner": [0, 0, 0], "length": 60, "width": 40, "height": 8, "body_name": "Part"}));
    run(&mut part, "solid.cylinder", json!({"base": [20, 20, -1], "radius": 10, "height": 10, "operation": "cut", "targets": ["Part"]}));
    run(&mut part, "solid.cylinder", json!({"base": [20, 20, 0], "radius": 4, "height": 8, "operation": "join", "targets": ["Part"]}));
    run(&mut part, "solid.cylinder", json!({"base": [80, 20, 0], "radius": 3, "height": 8, "operation": "join", "targets": ["Part"]}));
    let (mut s, scan) = scanned(&part, "Part", 1, "section-loops");
    let all = run(&mut s, "scan.section_sketch", json!({"body": scan, "plane": "XY", "offset": 4}));
    assert_eq!(all["outlines"], 4, "{all}");
    let main = run(&mut s, "scan.section_sketch", json!({"body": scan, "plane": "XY", "offset": 4, "loops": "main"}));
    assert!(main["outlines"] == 2 && main["left_out"] == 2, "the plate and its hole: {main}");
    let picked = run(&mut s, "scan.section_sketch", json!({"body": scan, "plane": "XY", "offset": 4, "loops": [[20, 20, 4]]}));
    assert!(picked["outlines"] == 1 && picked["circles"] == 1, "the pin: {picked}");
    assert!(s.execute("scan.section_sketch", &json!({"body": scan, "plane": "XY", "offset": 4, "loops": "some"})).is_err());
}

/// Scan to CAD on a part its route builds badly: a block 60 × 40 × 10 with a ball R 22 through
/// it, a smaller ball on a corner and a ring on its top. The route reads the block and extrudes
/// it, which holds under half of the scan. That model of features is the result all the same,
/// shown, with nothing wrapped: someone running Scan to CAD came for CAD, and a wrap shown in its
/// place hid the draft behind a body with no features (block_s03, RE-UX research 2026-12-10).
/// `next` points to the closest copy. Asked for it (`want: exact`), the scan is wrapped too and
/// the wrap, holding nearly all of it both ways, shown in the route's place: `second_try` says
/// which and why, the route's model hidden with its features kept to edit, the verdict the
/// wrap's, and the loss says the body is freeform. One undo takes it all back.
#[test]
fn scan_to_cad_keeps_the_model_it_built_and_wraps_only_when_asked() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 10, "body_name": "Part"}));
    run(&mut part, "solid.sphere", json!({"radius": 22, "center": [30, 20, -4], "operation": "join", "targets": ["Part"]}));
    run(&mut part, "solid.sphere", json!({"radius": 9, "center": [8, 8, 9], "operation": "join", "targets": ["Part"]}));
    run(&mut part, "solid.torus", json!({"major": 12, "minor": 4, "center": [45, 28, 10], "operation": "join", "targets": ["Part"]}));
    let (mut s, scan) = scanned(&part, "Part", 1, "to-cad-second-try");
    let route_body = format!("{scan} Reconstructed");
    let features = s.doc.features.len();

    let plain = run(&mut s, "scan.to_cad", json!({"clean": false}));
    assert!(plain.get("second_try").is_none() && plain["solid"] == json!(route_body), "{plain}");
    assert!(plain["steps"].as_array().unwrap().iter().all(|st| st["command"] != "scan.wrap_scan"), "nothing wrapped: {plain}");
    assert!(s.body_visible(&route_body), "the route's model shown");
    let route_share = plain["verdict"]["scan_within"].as_f64().unwrap();
    assert!(route_share < 0.6, "the block alone holds under half of the scan: {plain}");
    assert!(plain["next"].as_str().unwrap().contains("\"want\": \"exact\""), "the closest copy is pointed to: {plain}");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc.features.len(), features);
    let told = run(&mut s, "scan.to_cad", json!({"clean": false, "second_try": false}));
    assert!(told.get("second_try").is_none() && told["solid"] == json!(route_body), "{told}");
    run(&mut s, "edit.undo", json!({}));

    let done = run(&mut s, "scan.to_cad", json!({"clean": false, "want": "exact"}));
    let second = &done["second_try"];
    assert_eq!(second["kept"], "wrap", "{done}");
    let wrap_share = second["wrap"].as_f64().unwrap();
    assert!(wrap_share > 0.9, "{done}");
    let wrap_body = second["wrap_body"].as_str().unwrap().to_owned();
    assert_eq!((second["route_body"].as_str(), done["solid"].as_str()), (Some(route_body.as_str()), Some(wrap_body.as_str())), "{done}");
    assert!(second["why"].as_str().unwrap().contains(&wrap_body) && done["next"].as_str().unwrap().contains(&wrap_body), "{done}");
    assert!(s.model.state().body(&wrap_body).is_some() && s.model.state().body(&route_body).is_some(), "both are in the design");
    assert!(s.body_visible(&wrap_body) && !s.body_visible(&route_body), "the wrap shown, the route's model hidden");
    assert!(s.doc.features.len() > features + 1, "the route's features are kept: {done}");
    let (scan_within, model_within) = (done["verdict"]["scan_within"].as_f64().unwrap(), done["verdict"]["model_within"].as_f64().unwrap());
    assert!((scan_within.min(model_within) - wrap_share).abs() < 1e-9, "the verdict is the wrap's: {done}");
    assert!(done.get("rest").is_none(), "the rest rounds were the route's: {done}");
    assert!(
        done["losses"].as_array().unwrap().iter().any(|l| l["code"] == "freeform" && l["message"].as_str().unwrap().contains("second_try")),
        "{done}"
    );
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc.features.len(), features, "one undo step");
    assert!(s.execute("scan.to_cad", &json!({"second_try": "yes"})).is_err_and(|e| e.to_string().contains("`second_try`")));
}

/// Scan to CAD on a plate scanned lying tilted (turned 20° about X and 30° about Z, off the
/// origin): the scan is squared to the world first, as its own step, so the part is built on its
/// own axes, 60 × 40 × 8 along X, Y and Z, its sizes the plate's. It was built where the scan lay,
/// its sketch dimensioned from the world's origin (RE-UX research 2026-12-10). `square: false`
/// builds it where the scan lies, and a scan placed already (a Move of it) is left as it is.
#[test]
fn scan_to_cad_squares_a_tilted_scan_to_the_world_first() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 8, "body_name": "Part"}));
    run(&mut part, "solid.cylinder", json!({"base": [20, 20, -1], "radius": 4, "height": 10, "operation": "cut", "targets": ["Part"]}));
    run(&mut part, "solid.move", json!({"bodies": ["Part"], "translate": [15, -10, 25], "axis": [1, 0, 0], "angle": "20 deg"}));
    run(&mut part, "solid.move", json!({"bodies": ["Part"], "translate": [0, 0, 0], "axis": [0, 0, 1], "angle": "30 deg"}));
    let (mut s, scan) = scanned(&part, "Part", 1, "to-cad-square");
    let size = |s: &Session, body: &str| {
        let b = s.model.state().body(body).and_then(|b| b.body.exact_bounds().ok()).expect("bounds");
        let d = b.max - b.min;
        let mut v = [d.x, d.y, d.z];
        v.sort_by(f64::total_cmp);
        (d, v)
    };
    let built = format!("{scan} Reconstructed");
    let done = run(&mut s, "scan.to_cad", json!({"clean": false}));
    assert!(done["steps"].as_array().unwrap().iter().any(|st| st["command"] == "scan.quick_align" && st["kept"] == true), "{done}");
    let (d, _) = size(&s, &built);
    assert!((d.x - 60.0).abs() < 0.5 && (d.y - 40.0).abs() < 0.5 && (d.z - 8.0).abs() < 0.5, "on its own axes: {d:?} {done}");
    run(&mut s, "edit.undo", json!({}));

    let tilted = run(&mut s, "scan.to_cad", json!({"clean": false, "square": false}));
    assert!(tilted["steps"].as_array().unwrap().iter().all(|st| st["command"] != "scan.quick_align"), "{tilted}");
    let (_, sorted) = size(&s, &built);
    assert!(sorted[0] > 9.0, "built where the scan lies, tilted: {sorted:?}");
    run(&mut s, "edit.undo", json!({}));

    // Placed by hand first: left as it is.
    run(&mut s, "solid.move", json!({"bodies": [scan], "translate": [1, 0, 0]}));
    let placed = run(&mut s, "scan.to_cad", json!({"clean": false}));
    assert!(placed["steps"].as_array().unwrap().iter().all(|st| st["command"] != "scan.quick_align"), "{placed}");
}

/// A freeform part (a pebble: an ellipsoid 60 × 40 × 30 with shallow waves over it, no plane,
/// no axis) through Scan to CAD. Its route is the wrap alone, and the wrap is the model: named
/// in `solid`, judged by the verdict, with the loss saying it is freeform. It was answered
/// "nothing was built", with no model and no verdict, beside the wrap just kept (a water pump's
/// housing, 2026-12-08).
#[test]
fn scan_to_cad_names_the_wrap_its_route_made_as_the_model() {
    let dir = std::env::temp_dir().join(format!("solidcraft-scan-pebble-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (round, up) = (96u32, 48u32);
    let at = |i: u32, j: u32| {
        let (a, b) = (std::f64::consts::TAU * f64::from(i % round) / f64::from(round), std::f64::consts::PI * f64::from(j) / f64::from(up));
        let wave = 1.0 + 0.04 * (3.0 * a).det_sin() * (2.0 * b).det_sin() + 0.03 * (5.0 * b).det_cos() * (2.0 * a).det_cos();
        Vec3::new(30.0 * wave * b.det_sin() * a.det_cos(), 20.0 * wave * b.det_sin() * a.det_sin(), 15.0 * wave * b.det_cos())
    };
    let mut stl = String::from("solid pebble\n");
    let mut facet = |t: [Vec3; 3]| {
        stl += "facet normal 0 0 0\nouter loop\n";
        for p in t {
            stl += &format!("vertex {} {} {}\n", p.x, p.y, p.z);
        }
        stl += "endloop\nendfacet\n";
    };
    for j in 0..up {
        for i in 0..round {
            if j > 0 {
                facet([at(i, j), at(i, j + 1), at(i + 1, j)]);
            }
            if j + 1 < up {
                facet([at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)]);
            }
        }
    }
    let path = dir.join("pebble.stl");
    std::fs::write(&path, stl + "endsolid pebble\n").unwrap();
    let mut s = Session::default();
    run(&mut s, "file.insert_mesh", json!({"path": path.to_string_lossy()}));
    let done = run(&mut s, "scan.to_cad", json!({"clean": false, "tolerance": 0.2}));
    let steps = done["steps"].as_array().unwrap();
    assert!(steps.iter().any(|st| st["command"] == "scan.wrap_scan" && st["kept"] == true), "the route wraps it: {done}");
    assert!(done.get("second_try").is_none(), "the wrap is the route's own step, not a second try: {done}");
    let wrap = done["solid"].as_str().unwrap_or_else(|| panic!("the wrap is the model: {done}")).to_owned();
    assert!(s.model.state().body(&wrap).is_some_and(|b| !b.body.is_mesh()), "{done}");
    assert!(done["verdict"]["scan_within"].as_f64().is_some_and(|w| w > 0.9), "the verdict is the wrap's: {done}");
    let losses = done["losses"].as_array().unwrap();
    assert!(losses.iter().all(|l| l["code"] != "nothing_built"), "{done}");
    assert!(losses.iter().any(|l| l["code"] == "freeform" && l["message"].as_str().unwrap().contains(&wrap)), "{done}");
    assert!(done["next"].as_str().unwrap().contains(&wrap), "{done}");
}

/// The kind of model wanted, on a part the route builds well (a block with a boss): asked for
/// nothing, or for features to edit, Scan to CAD keeps the route's model and wraps nothing; asked
/// for the closest copy (`want: exact`, here or kept in the plan) the scan is wrapped as well,
/// whatever the route holds, and the one that holds more is shown with the other hidden beside
/// it, `second_try` saying which. Exact with `second_try` false is refused, as is a kind there is not.
#[test]
fn scan_to_cad_builds_the_kind_of_model_asked_for_or_the_plans() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 10, "body_name": "Part"}));
    run(&mut part, "solid.cylinder", json!({"radius": 8, "height": 6, "center": [30, 20, 10], "operation": "join", "targets": ["Part"]}));
    let (mut s, scan) = scanned(&part, "Part", 1, "to-cad-want");
    let route_body = format!("{scan} Reconstructed");
    let wrapped = |r: &Value| r["steps"].as_array().unwrap().iter().any(|st| st["command"] == "scan.wrap_scan");

    for params in [json!({"clean": false}), json!({"clean": false, "want": "best"}), json!({"clean": false, "want": "editable"})] {
        let done = run(&mut s, "scan.to_cad", params.clone());
        assert!(!wrapped(&done) && done.get("second_try").is_none() && done["solid"] == json!(route_body), "{params}: {done}");
        assert_eq!(done["verdict"]["verdict"], "met", "{params}: {done}");
        run(&mut s, "edit.undo", json!({}));
    }

    let exact = run(&mut s, "scan.to_cad", json!({"clean": false, "want": "exact"}));
    let second = &exact["second_try"];
    assert!(wrapped(&exact) && second["route_body"] == json!(route_body), "{exact}");
    let (route, wrap) = (second["route"].as_f64().unwrap(), second["wrap"].as_f64().unwrap());
    let wrap_body = second["wrap_body"].as_str().expect("the wrap is kept, shown or hidden").to_owned();
    assert_eq!(second["kept"], if wrap >= route { "wrap" } else { "route" }, "the one that holds more: {exact}");
    let shown = if wrap >= route { &wrap_body } else { &route_body };
    let hidden = if wrap >= route { &route_body } else { &wrap_body };
    assert!(exact["solid"] == json!(shown) && s.body_visible(shown) && !s.body_visible(hidden), "{exact}");
    run(&mut s, "edit.undo", json!({}));

    // Kept in the plan, it is what Scan to CAD builds when it is not told; told, it builds that.
    let plan = run(&mut s, "scan.plan", json!({"want": "exact"}));
    assert!(plan["want"] == "exact" && plan["changed"] == true, "{plan}");
    assert!(wrapped(&run(&mut s, "scan.to_cad", json!({"clean": false}))));
    run(&mut s, "edit.undo", json!({}));
    assert!(!wrapped(&run(&mut s, "scan.to_cad", json!({"clean": false, "want": "editable"}))));
    run(&mut s, "edit.undo", json!({}));
    let plan = run(&mut s, "scan.plan", json!({"want": "best"}));
    assert!(plan.get("want").is_none() && plan["changed"] == true, "{plan}");

    assert!(s.execute("scan.to_cad", &json!({"want": "exact", "second_try": false})).is_err_and(|e| e.to_string().contains("give one")));
    assert!(s.execute("scan.to_cad", &json!({"want": "pretty"})).is_err_and(|e| e.to_string().contains("`want`")));
    assert!(s.execute("scan.plan", &json!({"want": "pretty"})).is_err_and(|e| e.to_string().contains("`want`")));
}

// Measurements on real scans. Each prints and asserts nothing, is `#[ignore]`d, and needs the
// scans folder of `cargo xtask scan-jobs` in `SOLIDCRAFT_SCANS`:
// `SOLIDCRAFT_SCANS=DIR cargo test -p solidcraft-engine --lib <name> -- --ignored --nocapture`.

/// A scan of the corpus, by the first of `paths` found under `SOLIDCRAFT_SCANS`.
fn corpus_scan(paths: &[&str]) -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("SOLIDCRAFT_SCANS")?);
    paths.iter().map(|p| dir.join(p)).find(|p| p.exists())
}

/// A wheel's scan inserted, laid down and read by Find All at 0.2 mm, as the rim's jobs do.
fn rim_read(limit: Option<u32>) -> Option<(Session, String)> {
    let path = corpus_scan(&["car-rim.stl", "artec-open/car-rim.stl"])?;
    let mut s = Session::default();
    run(&mut s, "file.insert_mesh", json!({"path": path.to_string_lossy()}));
    run(&mut s, "scan.quick_align", json!({}));
    run(&mut s, "scan.tolerance", json!({"tolerance": 0.2}));
    let mut find = json!({"tolerance": 0.2});
    if let Some(limit) = limit {
        find["limit"] = json!(limit);
    }
    run(&mut s, "scan.find_all", find);
    let scan = s.model.state().bodies.iter().find(|b| b.body.is_mesh()).map(|b| b.name.clone())?;
    Some((s, scan))
}

/// A point's height along an axis, its distance from it and its angle about it (degrees, 0 to 360).
fn about(axis: &solidcraft_scan::reconstruct::Axis, x: Vec3, y: Vec3, p: Vec3) -> (f64, f64, f64) {
    let q = p - axis.point;
    let h = q.dot(axis.direction);
    let radial = q - axis.direction * h;
    (h, radial.len(), radial.dot(y).det_atan2(radial.dot(x)).to_degrees().rem_euclid(360.0))
}

/// Stacked Extrudes from Scan on the rim (job `rim-whole`), then its join and speck steps taken out again so each
/// slab's bodies stand alone: each body's heights along the axis and how far it stands past the
/// scan, measured against the scan's largest radius in the same half millimetre of height and 10°
/// of turn (the scan audit's lip, 2026-12-02: which slab is past the scan, all round or one side).
#[test]
#[ignore = "a measurement on the corpus rim: needs SOLIDCRAFT_SCANS, about 3 minutes"]
fn the_rims_stack_slab_by_slab_against_the_scan() {
    let Some((mut s, scan)) = rim_read(Some(5)) else { return eprintln!("no rim under SOLIDCRAFT_SCANS: not run") };
    let started = std::time::Instant::now();
    let done = run(&mut s, "scan.stack_it", json!({}));
    println!("stack_it {:.0} s; fit {}", started.elapsed().as_secs_f64(), done["fit"]);
    println!("note: {}", done["note"].as_str().unwrap_or(""));
    let solid = format!("{scan} Reconstructed");
    let axis = {
        let view = super::view(&mut s, &json!({"body": scan}), "probe", false).unwrap();
        let reading = view.reading();
        reading.revolve.as_ref().or(reading.partly_turned.as_ref()).map(|r| r.axis).expect("the rim reads an axis")
    };
    use solidcraft_geom::prelude::*;
    let x = axis.direction.any_perp().normalized().unwrap();
    let y = axis.direction.cross(x);
    println!("axis through {:?} along {:?}", axis.point, axis.direction);
    // The scan's largest radius in each cell of (half a millimetre of height, 10° of turn).
    const H: f64 = 0.5;
    const TURN: f64 = 10.0;
    let mesh = super::super::shown_mesh(&s, &scan).unwrap();
    let mut cells: HashMap<(i64, i64), f64> = HashMap::new();
    let (mut h_low, mut h_high, mut r_most) = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
    let (mut low, mut high) =
        (Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY), Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY));
    for p in &mesh.positions {
        let (h, r, t) = about(&axis, x, y, *p);
        let cell = cells.entry(((h / H).floor() as i64, (t / TURN).floor() as i64)).or_insert(0.0);
        *cell = cell.max(r);
        (h_low, h_high, r_most) = (h_low.min(h), h_high.max(h), r_most.max(r));
        low = Vec3::new(low.x.min(p.x), low.y.min(p.y), low.z.min(p.z));
        high = Vec3::new(high.x.max(p.x), high.y.max(p.y), high.z.max(p.z));
    }
    println!("scan: heights {h_low:.2} to {h_high:.2}, largest radius {r_most:.2}; box {low:?} to {high:?}");
    // A body's points against those cells: its heights, largest radius, and the worst it stands past.
    let measure = |s: &Session, name: &str| -> Option<String> {
        let state = s.model.state();
        let body = &state.body(name)?.body;
        let m = body.mesh(&solidcraft_kernel::MeshTolerance { chord: 0.02, angle: Some(4f64.to_radians()) }).ok()?;
        let (mut lo, mut hi, mut most) = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
        let (mut blow, mut bhigh) =
            (Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY), Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY));
        let (mut worst, mut worst_at, mut bare) = (f64::NEG_INFINITY, (0.0, 0.0), 0usize);
        let mut past = [0usize; 4];
        for p in &m.positions {
            let (h, r, t) = about(&axis, x, y, *p);
            (lo, hi, most) = (lo.min(h), hi.max(h), most.max(r));
            blow = Vec3::new(blow.x.min(p.x), blow.y.min(p.y), blow.z.min(p.z));
            bhigh = Vec3::new(bhigh.x.max(p.x), bhigh.y.max(p.y), bhigh.z.max(p.z));
            let (i, j) = ((h / H).floor() as i64, (t / TURN).floor() as i64);
            let near = (-2..=2).filter_map(|di| cells.get(&(i + di, j))).fold(f64::NEG_INFINITY, |a, b| a.max(*b));
            if !near.is_finite() {
                bare += 1;
                continue;
            }
            if r - near > worst {
                (worst, worst_at) = (r - near, (h, t));
            }
            if r - near > 0.4 {
                past[(t / 90.0) as usize % 4] += 1;
            }
        }
        Some(format!(
            "{name}: heights {lo:.2} to {hi:.2} (past the scan's ends by {:.2} below, {:.2} above), largest radius {most:.2} ({:+.2} to the scan's), worst past the scan {worst:+.2} mm at height {:.2}, {:.0}°; points over 0.4 mm past, by quarter turn {past:?}; {bare} of {} points where the scan has none; box {blow:?} to {bhigh:?}",
            (h_low - lo).max(0.0),
            (hi - h_high).max(0.0),
            most - r_most,
            worst_at.0,
            worst_at.1,
            m.positions.len()
        ))
    };
    println!("joined: {}", measure(&s, &solid).unwrap_or_default());
    // The join and the specks taken out again: the slabs' bodies as they were built.
    let last: Vec<(u64, String)> = s.doc.features.iter().map(|f| (f.id, f.name.clone())).collect();
    for (id, name) in last.iter().rev() {
        if name.starts_with("Join from Scan") || name.starts_with("Remove Specks from Scan") {
            run(&mut s, "timeline.delete", json!({"feature": id}));
        }
    }
    let mut bodies: Vec<String> = s.model.state().bodies.iter().filter(|b| !b.body.is_mesh()).map(|b| b.name.clone()).collect();
    bodies.sort_by_key(|b| b.rsplit(' ').next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0));
    for name in bodies {
        println!("slab body {}", measure(&s, &name).unwrap_or_else(|| format!("{name}: cannot be meshed")));
    }
}

/// Revolve from Scan on the rim (job `rim-revolve`): the scan's distance from the body by region (hub,
/// spokes, barrel; faces and walls; the barrel by height), the table of 2026-12-01's zone script
/// taken again on this build, with the reply's own note, windows and fit.
#[test]
#[ignore = "a measurement on the corpus rim: needs SOLIDCRAFT_SCANS, about 8 minutes"]
fn the_rims_revolve_by_region_against_the_scan() {
    let Some((mut s, scan)) = rim_read(None) else { return eprintln!("no rim under SOLIDCRAFT_SCANS: not run") };
    run(&mut s, "scan.reconstruct", json!({}));
    let started = std::time::Instant::now();
    let done = run(&mut s, "scan.revolve_it", json!({}));
    println!("revolve_it {:.0} s; fit {}", started.elapsed().as_secs_f64(), done["fit"]);
    println!("note: {}; count {}; openings: {}; skin: {}", done["note"], done["count"], done["openings"], done["skin"]);
    println!("lofted: {}; fallbacks: {}", done["wheel"]["lofted"], done["fallbacks"]);
    let solid = format!("{scan} Reconstructed");
    let axis = {
        let view = super::view(&mut s, &json!({"body": scan}), "probe", false).unwrap();
        let reading = view.reading();
        reading.revolve.as_ref().or(reading.partly_turned.as_ref()).map(|r| r.axis).expect("the rim reads an axis")
    };
    use solidcraft_geom::prelude::*;
    let x = axis.direction.any_perp().normalized().unwrap();
    let y = axis.direction.cross(x);
    let mesh = super::super::shown_mesh(&s, &scan).unwrap();
    // Every third triangle's middle, weighed by its area, with how far its normal lies along the axis.
    let mut points = Vec::new();
    let mut facts: Vec<(f64, f64, f64, f64, f64)> = Vec::new();
    // The same normal's share along the axis with its sign: which side of the wheel a face is on.
    let mut ways: Vec<f64> = Vec::new();
    for t in mesh.triangles.iter().step_by(3) {
        let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
        let cross = (b - a).cross(c - a);
        let twice = cross.len();
        if !(twice > 0.0 && twice.is_finite()) {
            continue;
        }
        let middle = (a + b + c) / 3.0;
        let (h, r, turn) = about(&axis, x, y, middle);
        points.push(middle);
        facts.push((twice / 2.0, h, r, turn, (cross / twice).dot(axis.direction).abs()));
        ways.push((cross / twice).dot(axis.direction));
    }
    let surface = {
        let state = s.model.state();
        state.body(&solid).unwrap().body.mesh(&solidcraft_kernel::MeshTolerance::chord(0.05)).unwrap()
    };
    let d = solidcraft_scan::deviation::measure(&points, &surface, 0.2, 1.0e6);
    let total: f64 = facts.iter().map(|f| f.0).sum();
    let row = |name: &str, keep: &dyn Fn(f64, f64, f64, f64) -> bool| {
        let mut area = 0.0;
        let mut bands = [0.0f64; 5];
        for (v, (a, h, r, turn, along)) in d.values.iter().zip(&facts) {
            if !keep(*h, *r, *turn, *along) {
                continue;
            }
            area += a;
            let off = f64::from(v.abs());
            let band = if !off.is_finite() || off > 3.0 {
                4
            } else if off > 1.0 {
                3
            } else if off > 0.5 {
                2
            } else if off > 0.2 {
                1
            } else {
                0
            };
            bands[band] += a;
        }
        if area > 0.0 {
            println!(
                "  {name:<36} {:5.1} % of scan | within 0.2: {:5.1} % | 0.2-0.5 {:5.1} | 0.5-1 {:5.1} | 1-3 {:5.1} | >3 {:5.1} | out share of all {:5.1}",
                100.0 * area / total,
                100.0 * bands[0] / area,
                100.0 * bands[1] / area,
                100.0 * bands[2] / area,
                100.0 * bands[3] / area,
                100.0 * bands[4] / area,
                100.0 * (area - bands[0]) / total
            );
        }
    };
    row("all", &|_, _, _, _| true);
    row("hub r<110", &|_, r, _, _| r < 110.0);
    row("spokes 110-195", &|_, r, _, _| (110.0..195.0).contains(&r));
    row("barrel r>=195", &|_, r, _, _| r >= 195.0);
    row("spokes: faces (normal along axis)", &|_, r, _, n| (110.0..195.0).contains(&r) && n >= 0.7);
    row("spokes: flanks / window walls", &|_, r, _, n| (110.0..195.0).contains(&r) && n < 0.7);
    row("hub: faces along axis", &|_, r, _, n| r < 110.0 && n >= 0.7);
    row("hub: walls", &|_, r, _, n| r < 110.0 && n < 0.7);
    row("barrel: skins (normal radial)", &|_, r, _, n| r >= 195.0 && n < 0.5);
    row("barrel: lips/flanges", &|_, r, _, n| r >= 195.0 && n >= 0.5);
    let (lowest, highest) = facts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), f| (l.min(f.1), h.max(f.1)));
    println!("barrel by height along the axis:");
    let mut from = (lowest / 20.0).floor() * 20.0;
    while from < highest {
        row(&format!("  h {from:5.0}..{:5.0}", from + 20.0), &|h, r, _, _| r >= 195.0 && h >= from && h < from + 20.0);
        from += 20.0;
    }
    println!("spokes by angle (12° of each 72°):");
    for k in 0..6 {
        let (a, b) = (12.0 * f64::from(k), 12.0 * f64::from(k + 1));
        row(&format!("  turn mod 72 in {a:2.0}..{b:2.0}"), &|_, r, turn, _| (110.0..195.0).contains(&r) && (a..b).contains(&turn.rem_euclid(72.0)));
    }
    // The spokes' faces with the sign kept (the scan outside the body positive, inside negative),
    // the wheel's two sides apart: a crown reads as the scan inside the body away from the spoke's
    // middle line on one side, a pocket as the scan inside it in the middle of a face.
    let signed = |name: &str, keep: &dyn Fn(f64, f64, f64, f64) -> bool| {
        let mut of: Vec<(f64, f64, f64)> = d
            .values
            .iter()
            .zip(&facts)
            .zip(&ways)
            .filter(|((v, f), way)| v.is_finite() && keep(f.1, f.2, f.3, **way))
            .map(|((v, f), _)| (f64::from(*v), f.0, f.1))
            .collect();
        of.sort_by(|a, b| a.0.total_cmp(&b.0));
        let area: f64 = of.iter().map(|v| v.1).sum();
        if area <= 0.0 {
            return;
        }
        let at = |share: f64| {
            let mut run = 0.0;
            of.iter()
                .find(|v| {
                    run += v.1;
                    run >= share * area
                })
                .map_or(f64::NAN, |v| v.0)
        };
        let mean = of.iter().map(|v| v.0 * v.1).sum::<f64>() / area;
        let height = of.iter().map(|v| v.2 * v.1).sum::<f64>() / area;
        let inside = of.iter().filter(|v| v.0 < -0.2).map(|v| v.1).sum::<f64>() / area;
        let outside = of.iter().filter(|v| v.0 > 0.2).map(|v| v.1).sum::<f64>() / area;
        println!(
            "  {name:<36} {:5.1} % of scan | mean {mean:+6.2} | 10 % {:+6.2} | half {:+6.2} | 90 % {:+6.2} | inside over 0.2: {:5.1} % | outside over 0.2: {:5.1} % | mean height {height:7.2}",
            100.0 * area / total,
            at(0.1),
            at(0.5),
            at(0.9),
            100.0 * inside,
            100.0 * outside
        );
    };
    for (side, sign) in [("up the axis", 1.0), ("down the axis", -1.0)] {
        println!("spokes' faces {side}, signed, by 10 mm of radius:");
        let mut from = 110.0;
        while from < 195.0 {
            let to = (from + 10.0_f64).min(195.0);
            signed(&format!("  r {from:3.0}..{to:3.0}"), &|_, r, _, way| (from..to).contains(&r) && sign * way >= 0.7);
            from += 10.0;
        }
        println!("spokes' faces {side}, signed, by angle (6° of each 72°):");
        for k in 0..12 {
            let (a, b) = (6.0 * f64::from(k), 6.0 * f64::from(k + 1));
            signed(&format!("  turn mod 72 in {a:2.0}..{b:2.0}"), &|_, r, turn, way| {
                (110.0..195.0).contains(&r) && sign * way >= 0.7 && (a..b).contains(&turn.rem_euclid(72.0))
            });
        }
    }
    println!("barrel's lips and flanges (normal along the axis), signed, by height:");
    let mut from = (lowest / 20.0).floor() * 20.0;
    while from < highest {
        signed(&format!("  h {from:5.0}..{:5.0}", from + 20.0), &|h, r, _, way| r >= 195.0 && way.abs() >= 0.5 && h >= from && h < from + 20.0);
        from += 20.0;
    }
    println!("barrel below height -20, signed, by angle (12° of each 72°):");
    for k in 0..6 {
        let (a, b) = (12.0 * f64::from(k), 12.0 * f64::from(k + 1));
        signed(&format!("  turn mod 72 in {a:2.0}..{b:2.0}"), &|h, r, turn, _| r >= 195.0 && h < -20.0 && (a..b).contains(&turn.rem_euclid(72.0)));
    }
    // An axis a little off shows as the barrel's skin outside the body on one side of the wheel
    // and inside it on the other, more the farther along the axis.
    for (name, low, high) in [("0 to 40", 0.0, 40.0), ("60 to 100", 60.0, 100.0), ("120 to 160", 120.0, 160.0)] {
        println!("barrel's skins at heights {name}, signed, by 45° of turn:");
        for k in 0..8 {
            let (a, b) = (45.0 * f64::from(k), 45.0 * f64::from(k + 1));
            signed(&format!("  turn {a:3.0}..{b:3.0}"), &|h, r, turn, way| {
                r >= 195.0 && way.abs() < 0.5 && (low..high).contains(&h) && (a..b).contains(&turn)
            });
        }
    }
    println!("hub, signed, by 20 mm of radius:");
    for k in 0..6 {
        let (a, b) = (20.0 * f64::from(k), 20.0 * f64::from(k + 1));
        signed(&format!("  r {a:3.0}..{b:3.0}"), &|_, r, _, _| (a..b).contains(&r) && r < 110.0);
    }
    // Where the hub meets the windows and the spokes' inner ends: faces (normal along the axis)
    // and walls apart, by 6° of each 72°.
    for (name, faces) in [("faces", true), ("walls", false)] {
        println!("hub's rim, r 90 to 130, {name}, signed, by angle (6° of each 72°):");
        for k in 0..12 {
            let (a, b) = (6.0 * f64::from(k), 6.0 * f64::from(k + 1));
            signed(&format!("  turn mod 72 in {a:2.0}..{b:2.0}"), &|_, r, turn, way| {
                (90.0..130.0).contains(&r) && (way.abs() >= 0.5) == faces && (a..b).contains(&turn.rem_euclid(72.0))
            });
        }
    }
    println!("barrel, signed, by height along the axis (skins: normal radial):");
    let mut from = (lowest / 20.0).floor() * 20.0;
    while from < highest {
        signed(&format!("  h {from:5.0}..{:5.0}", from + 20.0), &|h, r, _, way| r >= 195.0 && way.abs() < 0.5 && h >= from && h < from + 20.0);
        from += 20.0;
    }
}

/// One spoke of the rim cut square to its own run (planes square to the line from the axis out
/// along the spoke, every 5 mm between the window's nearest and farthest reach): how many loops
/// each cut has, and the one round the spoke's middle line: closed or not, how wide, between what
/// heights. What a loft of the spoke would be given.
#[test]
#[ignore = "a measurement on the corpus rim: needs SOLIDCRAFT_SCANS"]
fn the_rims_spoke_cut_square_to_its_run() {
    let Some((mut s, scan)) = rim_read(None) else { return eprintln!("no rim under SOLIDCRAFT_SCANS: not run") };
    run(&mut s, "scan.reconstruct", json!({}));
    let view = super::view(&mut s, &json!({"body": scan}), "probe", false).unwrap();
    let reading = view.reading();
    let axis = reading.revolve.as_ref().map(|r| r.axis).expect("the rim reads an axis");
    let spokes = reading.spokes.clone().expect("the rim reads spokes");
    println!("spokes {} at {:?}", spokes.count, spokes.angles.iter().map(|a| a.to_degrees()).collect::<Vec<_>>());
    let mesh = super::super::shown_mesh(&s, &scan).unwrap();
    let whole = solidcraft_scan::Scan::new(&mesh.positions, &mesh.triangles);
    let opening = solidcraft_scan::wheel::opening(&whole, &axis, spokes.count).expect("the rim shows its windows");
    let (near, far) = opening.outline.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), p| (lo.min(p.len()), hi.max(p.len())));
    println!("window from r {near:.1} to {far:.1}; depth {:?}; front {:.1} back {:.1}", opening.depth, opening.front, opening.back);
    use solidcraft_geom::prelude::*;
    let (u, v) = {
        let helper = if axis.direction.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        let u = axis.direction.cross(helper).normalized().unwrap();
        (u, axis.direction.cross(u))
    };
    for &angle in spokes.angles.iter().take(2) {
        let out = u * angle.det_cos() + v * angle.det_sin();
        let across = axis.direction.cross(out);
        println!("spoke at {:.1}°:", angle.to_degrees());
        let mut r = (near / 5.0).floor() * 5.0 - 10.0;
        while r <= far + 10.0 {
            let plane = cad_values::Plane { origin: axis.point + out * r, x: across, y: axis.direction };
            let runs = solidcraft_scan::section::section(&whole, &plane);
            let over: Vec<&solidcraft_scan::section::Run> =
                runs.iter().filter(|run| run.points.iter().any(|p| p.x < 0.0) && run.points.iter().any(|p| p.x > 0.0)).collect();
            let said: Vec<String> = over
                .iter()
                .map(|run| {
                    let (mut t0, mut t1, mut h0, mut h1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
                    for p in &run.points {
                        (t0, t1, h0, h1) = (t0.min(p.x), t1.max(p.x), h0.min(p.y), h1.max(p.y));
                    }
                    format!(
                        "{} {} pts, across {t0:.1}..{t1:.1}, heights {h0:.1}..{h1:.1}",
                        if run.closed { "closed" } else { "open" },
                        run.points.len()
                    )
                })
                .collect();
            println!("  r {r:5.1}: {} loops, {} over the spoke's line: {}", runs.len(), over.len(), said.join(" | "));
            r += 5.0;
        }
    }
}

/// One spoke of the rim lofted along its run, against the scan: sections square to the run
/// between the hub and the barrel (where a spoke is one closed loop), each loop walked from the
/// top of the spoke's middle the same way round, smoothed over a point's spacing and fitted as a
/// periodic spline, lofted into its own body. Every spoke's scan points between the end sections
/// are turned onto that one spoke and measured against it, and against Revolve from Scan's body for the
/// same points: what lofted spokes would buy before any of it is built into Revolve from Scan.
#[test]
#[ignore = "a measurement on the corpus rim: needs SOLIDCRAFT_SCANS, about 5 minutes"]
fn the_rims_spoke_lofted_along_its_run() {
    use solidcraft_geom::prelude::*;
    let Some((mut s, scan)) = rim_read(None) else { return eprintln!("no rim under SOLIDCRAFT_SCANS: not run") };
    run(&mut s, "scan.reconstruct", json!({}));
    let view = super::view(&mut s, &json!({"body": scan}), "probe", false).unwrap();
    let reading = view.reading();
    let axis = reading.revolve.as_ref().map(|r| r.axis).expect("the rim reads an axis");
    let spokes = reading.spokes.clone().expect("the rim reads spokes");
    let mesh = super::super::shown_mesh(&s, &scan).unwrap();
    let whole = solidcraft_scan::Scan::new(&mesh.positions, &mesh.triangles);
    let (u, v) = {
        let helper = if axis.direction.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
        let u = axis.direction.cross(helper).normalized().unwrap();
        (u, axis.direction.cross(u))
    };
    let frame = |angle: f64| {
        let out = u * angle.det_cos() + v * angle.det_sin();
        (out, axis.direction.cross(out))
    };
    let (out, across) = frame(spokes.angles[0]);
    // The spoke's loop at a station, walked anticlockwise from the top of its middle.
    let loop_at = |station: f64| -> Option<Vec<[f64; 2]>> {
        let plane = cad_values::Plane { origin: axis.point + out * station, x: across, y: axis.direction };
        let runs = solidcraft_scan::section::section(&whole, &plane);
        let run = runs
            .iter()
            .filter(|r| r.closed && r.points.iter().any(|p| p.x < 0.0) && r.points.iter().any(|p| p.x > 0.0))
            .filter(|r| r.points.iter().all(|p| p.x.abs() < 100.0))
            .max_by(|a, b| a.points.len().cmp(&b.points.len()))?;
        let mut ring: Vec<[f64; 2]> = run.points.iter().map(|p| [p.x, p.y]).collect();
        let area: f64 = (0..ring.len()).map(|i| ring[i][0] * ring[(i + 1) % ring.len()][1] - ring[(i + 1) % ring.len()][0] * ring[i][1]).sum();
        if area < 0.0 {
            ring.reverse();
        }
        let top = ring.iter().map(|q| q[1]).fold(f64::NEG_INFINITY, f64::max);
        let mid = ring.iter().map(|q| q[1]).fold(f64::INFINITY, f64::min) / 2.0 + top / 2.0;
        let start = (0..ring.len()).filter(|&i| ring[i][1] > mid).min_by(|&a, &b| ring[a][0].abs().total_cmp(&ring[b][0].abs()))?;
        ring.rotate_left(start);
        Some(ring)
    };
    // `count` points evenly along the loop, each the mean of the loop within half a spacing of it.
    let fitted = |ring: &[[f64; 2]], count: usize| -> Vec<[f64; 2]> {
        let n = ring.len();
        let mut along = vec![0.0; n + 1];
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            along[i + 1] = along[i] + ((b[0] - a[0]).det_powi(2) + (b[1] - a[1]).det_powi(2)).sqrt();
        }
        let (length, half) = (along[n], along[n] / count as f64 / 2.0);
        (0..count)
            .map(|k| {
                let at = length * k as f64 / count as f64;
                let (mut x, mut y, mut w) = (0.0, 0.0, 0.0);
                for i in 0..n {
                    let d = (along[i] - at).abs();
                    if d.min(length - d) <= half {
                        (x, y, w) = (x + ring[i][0], y + ring[i][1], w + 1.0);
                    }
                }
                if w > 0.0 { [x / w, y / w] } else { ring[along.partition_point(|&a| a < at).min(n - 1)] }
            })
            .collect()
    };
    // Toward the hub: each station's loops over the spoke's line, their boxes and how far from the axis they reach.
    for k in 0..=16 {
        let station = 130.0 - 3.0 * f64::from(k);
        let plane = cad_values::Plane { origin: axis.point + out * station, x: across, y: axis.direction };
        let said: Vec<String> = solidcraft_scan::section::section(&whole, &plane)
            .iter()
            .filter(|r| r.closed && r.points.iter().any(|p| p.x < 0.0) && r.points.iter().any(|p| p.x > 0.0))
            .map(|r| {
                let (mut a, mut b, mut c, mut d, mut far) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY, 0.0_f64);
                for p in &r.points {
                    (a, b, c, d, far) = (a.min(p.x), b.max(p.x), c.min(p.y), d.max(p.y), far.max((station * station + p.x * p.x).sqrt()));
                }
                format!("across {a:.1}..{b:.1} heights {c:.1}..{d:.1} reaching r {far:.1}")
            })
            .collect();
        println!("  station {station:5.1}: {}", said.join(" | "));
    }
    let opening = solidcraft_scan::wheel::opening(&whole, &axis, spokes.count).expect("the rim shows its windows");
    let (near, far) = opening.outline.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), p| (lo.min(p.len()), hi.max(p.len())));
    println!("windows from r {near:.1} to {far:.1}");
    let (first, last) = (115.0, 175.0);
    let loops: Vec<(f64, Vec<[f64; 2]>)> = (0..=24).map(|k| first + 2.5 * f64::from(k)).filter_map(|st| loop_at(st).map(|l| (st, l))).collect();
    println!("{} stations of 25 give a loop", loops.len());
    let (low, high) =
        loops.iter().flat_map(|(_, l)| l.iter().map(|q| q[1])).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), h| (a.min(h), b.max(h)));
    // Every spoke's scan points between the end sections, turned onto the first spoke.
    let frames: Vec<(Vec3, Vec3)> = spokes.angles.iter().map(|&a| frame(a)).collect();
    let (mut points, mut areas, mut faces, mut own) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for t in mesh.triangles.iter().step_by(2) {
        let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
        let cross = (b - a).cross(c - a);
        let twice = cross.len();
        if !(twice > 0.0 && twice.is_finite()) {
            continue;
        }
        let q = (a + b + c) / 3.0 - axis.point;
        let h = q.dot(axis.direction);
        let Some((which, (st, t))) = frames.iter().map(|(o, x)| (q.dot(*o), q.dot(*x))).enumerate().max_by(|a, b| a.1.0.total_cmp(&b.1.0)) else {
            continue;
        };
        if st < first + 3.0 || st > last - 3.0 || t.abs() > 85.0 || h < low - 3.0 || h > high + 3.0 {
            continue;
        }
        points.push(axis.point + out * st + across * t + axis.direction * h);
        areas.push(twice / 2.0);
        faces.push((cross / twice).dot(axis.direction).abs() > 0.7);
        own.push(which == 0);
    }
    let total: f64 = areas.iter().sum();
    let whole_area: f64 = mesh
        .triangles
        .iter()
        .step_by(2)
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
            (b - a).cross(c - a).len() / 2.0
        })
        .filter(|a| a.is_finite())
        .sum();
    println!("spoke points between stations {} and {}: {} ({:.1} % of the scan)", first + 3.0, last - 3.0, points.len(), 100.0 * total / whole_area);
    let said = |name: &str, surface: &solidcraft_geom::Mesh| {
        let d = solidcraft_scan::deviation::measure(&points, surface, 0.2, 1.0e6);
        let share = |keep: &dyn Fn(bool) -> bool, limit: f64, only_own: bool| {
            let (mut inside, mut all) = (0.0, 0.0);
            for (((value, area), face), own) in d.values.iter().zip(&areas).zip(&faces).zip(&own) {
                if keep(*face) && (!only_own || *own) {
                    all += area;
                    if f64::from(value.abs()) <= limit {
                        inside += area;
                    }
                }
            }
            100.0 * inside / all
        };
        println!(
            "  {name:<40} within 0.2: all {:5.1} % (faces {:5.1}, flanks {:5.1}) | within 0.5: {:5.1} % | within 1: {:5.1} % | the lofted spoke's own points within 0.2: {:5.1} % (faces {:5.1}, flanks {:5.1})",
            share(&|_| true, 0.2, false),
            share(&|f| f, 0.2, false),
            share(&|f| !f, 0.2, false),
            share(&|_| true, 0.5, false),
            share(&|_| true, 1.0, false),
            share(&|_| true, 0.2, true),
            share(&|f| f, 0.2, true),
            share(&|f| !f, 0.2, true)
        );
    };
    let at = |p: Vec3| json!([p.x, p.y, p.z]);
    // (every nth station, the loop's points before fitting (0: as cut), the spline's tolerance
    // (0: a fit point spline through each point)).
    for (every, count, tolerance) in [(4usize, 300usize, 0.05)] {
        let mut l = Session::default();
        let mut sections = Vec::new();
        let (mut through, mut refused) = (0, None);
        for (k, (station, ring)) in loops.iter().enumerate().filter(|(k, _)| k % every == 0) {
            let name = format!("Spoke {k}");
            run(
                &mut l,
                "sketch.create",
                json!({"name": name, "plane": {"origin": at(axis.point + out * *station), "x_dir": at(across), "y_dir": at(axis.direction)}}),
            );
            let points = if count == 0 { ring.clone() } else { fitted(ring, count) };
            let drawn = if tolerance > 0.0 {
                l.execute("sketch.spline.fit_tolerance", &json!({"points": points, "tolerance": tolerance, "periodic": true}))
            } else {
                l.execute("sketch.spline.fit_point", &json!({"points": points, "periodic": true}))
            };
            match drawn {
                Ok(v) => through += v.get("through").and_then(Value::as_u64).unwrap_or(points.len() as u64),
                Err(e) => refused = Some(e.to_string().chars().rev().take(200).collect::<String>().chars().rev().collect::<String>()),
            }
            run(&mut l, "sketch.finish", json!({}));
            sections.push(json!({"sketch": name}));
        }
        let name = format!("{} sections, {count} pts, tol {tolerance}, {} through", sections.len(), through / sections.len() as u64);
        if let Some(why) = refused {
            println!("  {name:<40} spline refused: {why}");
            continue;
        }
        if let Err(e) = l.execute("solid.loft", &json!({"sections": sections, "name": "Spoke"})) {
            println!("  {name:<40} loft refused: {}", e.to_string().chars().take(160).collect::<String>());
            continue;
        }
        let world = l.world_state().unwrap();
        let body = &world.bodies[0].body;
        match crate::kernel::measure(body) {
            Ok(m) if m.volume > 0.0 => {}
            other => {
                println!("  {name:<40} no body to measure: {:?}", other.map(|m| m.volume).map_err(|e| e.to_string()));
                continue;
            }
        }
        said(&name, &body.mesh(&solidcraft_kernel::MeshTolerance::chord(0.05)).unwrap());
    }
    run(&mut s, "scan.revolve_it", json!({}));
    let state = s.model.state();
    said(
        "Revolve from Scan's body, the same points",
        &state.body(&format!("{scan} Reconstructed")).unwrap().body.mesh(&solidcraft_kernel::MeshTolerance::chord(0.05)).unwrap(),
    );
}

/// One spoke of the rim as Revolve from Scan reads it ([`solidcraft_scan::spoke`]), lofted alone in a
/// few ways, each graded as the kernel's check grades a body: which sections, smoothed how and
/// fitted how closely, give a loft the kernel will join.
#[test]
#[ignore = "a measurement on the corpus rim: needs SOLIDCRAFT_SCANS, about 4 minutes"]
fn the_rims_spoke_as_read_lofts_into_a_body_the_kernel_takes() {
    use solidcraft_geom::prelude::*;
    let Some((mut s, scan)) = rim_read(None) else { return eprintln!("no rim under SOLIDCRAFT_SCANS: not run") };
    run(&mut s, "scan.reconstruct", json!({}));
    let view = super::view(&mut s, &json!({"body": scan}), "probe", false).unwrap();
    let reading = view.reading();
    let axis = reading.revolve.as_ref().map(|r| r.axis).expect("the rim reads an axis");
    let spokes = reading.spokes.clone().expect("the rim reads spokes");
    let mesh = super::super::shown_mesh(&s, &scan).unwrap();
    let whole = solidcraft_scan::Scan::new(&mesh.positions, &mesh.triangles);
    let opening = solidcraft_scan::wheel::opening(&whole, &axis, spokes.count).expect("the rim shows its windows");
    let (near, far) = opening.outline.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), p| (lo.min(p.len()), hi.max(p.len())));
    let round = spokes.angles[0];
    let turns: Vec<f64> = solidcraft_scan::profile::between_spokes(&spokes.angles)
        .iter()
        .flat_map(|&w| [-5.0f64, -2.5, 0.0, 2.5, 5.0].map(|off| w + off.to_radians() - round))
        .collect();
    let splice = solidcraft_scan::wheel::splice(&whole, &solidcraft_scan::spoke::through(&axis, round), &turns, 0.1).expect("the rim splices");
    let started = std::time::Instant::now();
    let spoke = solidcraft_scan::spoke::spoke(&whole, &axis, round, near, far, &|h| splice.wall(h), 0.2, false).expect("the spoke reads");
    println!("read in {:.1} s: {} sections", started.elapsed().as_secs_f64(), spoke.sections.len());
    for (k, section) in spoke.sections.iter().enumerate() {
        let (a, b, c, d) = section.ring.iter().fold((f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY), |(a, b, c, d), p| {
            (a.min(p.x), b.max(p.x), c.min(p.y), d.max(p.y))
        });
        println!("  section {k:2} at {:6.1}: {:4} points, across {a:.1}..{b:.1}, heights {c:.1}..{d:.1}", section.station, section.ring.len());
    }
    let at = |p: Vec3| json!([p.x, p.y, p.z]);
    let n = spoke.sections.len();
    // (which sections, each loop smoothed over this many mm either way (0: as read), the spline's tolerance)
    let ways: Vec<(&str, Vec<usize>, f64, f64)> = vec![
        ("the first 8", (0..8).collect(), 0.0, 0.05),
        ("the first 9", (0..9).collect(), 0.0, 0.05),
        ("the first 10", (0..10).collect(), 0.0, 0.05),
        ("the first 11", (0..11).collect(), 0.0, 0.05),
        ("the first 12", (0..12).collect(), 0.0, 0.05),
        ("the first 14", (0..14).collect(), 0.0, 0.05),
        ("the first 16", (0..16).collect(), 0.0, 0.05),
        ("all", (0..n).collect(), 0.0, 0.05),
        ("8 and the last 4", (7..9).chain(n - 4..n).collect(), 0.0, 0.05),
    ];
    for (name, which, smooth, tolerance) in ways {
        let mut l = Session::default();
        let (mut sections, mut through, mut refused) = (Vec::new(), Vec::new(), None);
        for &k in &which {
            let section = &spoke.sections[k];
            let name = format!("Spoke {k}");
            run(
                &mut l,
                "sketch.create",
                json!({"name": name, "plane": {"origin": at(axis.point + spoke.out * section.station), "x_dir": at(spoke.across), "y_dir": at(axis.direction)}}),
            );
            let ring = if smooth > 0.0 { solidcraft_scan::spoke::rounded(&section.ring, 0.1, smooth) } else { section.ring.clone() };
            let points: Vec<[f64; 2]> = ring.iter().map(|q| [q.x, q.y]).collect();
            match l.execute("sketch.spline.fit_tolerance", &json!({"points": points, "tolerance": tolerance, "periodic": true})) {
                Ok(v) => through.push(
                    v.to_string().chars().take(0).count()
                        + v.as_object().map_or(0, |o| o.values().filter_map(Value::as_u64).max().unwrap_or(0) as usize),
                ),
                Err(e) => refused = Some(format!("section {k}: {}", e.to_string().chars().take(120).collect::<String>())),
            }
            run(&mut l, "sketch.finish", json!({}));
            sections.push(json!({"sketch": name}));
        }
        if let Some(why) = refused {
            println!("  {name:<42} spline refused: {why}");
            continue;
        }
        if let Err(e) = l.execute("solid.loft", &json!({"sections": sections, "name": "Spoke"})) {
            println!("  {name:<42} loft refused: {}", e.to_string().chars().take(160).collect::<String>());
            continue;
        }
        let world = l.world_state().unwrap();
        let body = &world.bodies[0].body;
        let v = crate::kernel::validity(body);
        let smlib = match &v.smlib {
            Some(crate::kernel::SmlibCheck::Valid) => "ok".to_owned(),
            Some(crate::kernel::SmlibCheck::Invalid(e)) => {
                format!("INVALID: {}", e.to_string().replace('\n', " / ").chars().take(170).collect::<String>())
            }
            _ => "no verdict".to_owned(),
        };
        let volume = crate::kernel::measure(body).map(|m| format!("{:.0}", m.volume)).unwrap_or_else(|e| e.to_string().chars().take(60).collect());
        println!("  {name:<42} {} sections, volume {volume}, record {}, smlib {smlib}", which.len(), v.record.is_ok());
    }
}

/// The corpus block (`families/scanlike/block.ply`) rebuilt by Reconstruct's own proposals in
/// order: the tolerance it is read at, each step's fit and the body's box and volume after it, and
/// where the verdict then finds material the scan does not have: which step builds the 2 mm the
/// scan audit found past the scan, and what Reconstruct the Rest makes of it.
#[test]
#[ignore = "a measurement on the corpus block: needs SOLIDCRAFT_SCANS"]
fn the_corpus_blocks_steps_and_what_each_leaves_past_the_scan() {
    let Some(path) = corpus_scan(&["families/scanlike/block.ply"]) else { return eprintln!("no block under SOLIDCRAFT_SCANS: not run") };
    let mut s = Session::default();
    let inserted = run(&mut s, "file.insert_mesh", json!({"path": path.to_string_lossy()}));
    let scan = inserted["name"].as_str().unwrap().to_owned();
    let solid = format!("{scan} Reconstructed");
    let tolerance = super::super::tolerance::of(&s, &scan);
    println!(
        "size {}; tolerance kept for the scan: {:?}; read at {tolerance} mm; pieces found past {} mm",
        inserted["size"],
        s.doc.scan_tolerances.get(&scan),
        solidcraft_scan::budget::Budget::new(tolerance).explained()
    );
    let read = run(&mut s, "scan.reconstruct", json!({}));
    println!("find all: tolerance {:?}, noise {:?}, in_shapes {}", read["tolerance"], read["noise"], read["in_shapes"]);
    let extra = |s: &mut Session| -> Vec<String> {
        let verdict = match s.execute("scan.verdict", &json!({"body": scan, "model": solid})) {
            Ok(v) => v,
            Err(e) => return vec![format!("no verdict: {e}")],
        };
        verdict["places"]
            .as_array()
            .map(|places| {
                places
                    .iter()
                    .filter(|p| p["kind"] == "extra")
                    .map(|p| format!("{:.0} mm² {:.2} mm deep at {}", p["area"].as_f64().unwrap_or(0.0), p["depth"].as_f64().unwrap_or(0.0), p["at"]))
                    .collect()
            })
            .unwrap_or_default()
    };
    for proposal in read["proposals"].as_array().cloned().unwrap_or_default() {
        let (command, params) = (proposal["command"].as_str().unwrap_or("").to_owned(), proposal["params"].clone());
        match s.execute(&command, &params) {
            Ok(done) => {
                let state = s.model.state();
                let measured = state.body(&solid).and_then(|b| solidcraft_kernel::measure(&b.body).ok());
                println!(
                    "{command} {params}: depth {}, verdict {}, after {}; volume {:?}",
                    done["depth"],
                    done["fit"]["verdict"],
                    done["fit"]["after"],
                    measured.as_ref().map(|m| m.volume)
                );
            }
            Err(e) => println!("{command} {params}: refused: {e}"),
        }
        println!("   material the scan does not have: {:?}", extra(&mut s));
    }
    let rest = run(&mut s, "scan.reconstruct_rest", json!({"body": scan}));
    println!("reconstruct_rest: kept {}, stop {}, note {}, rounds {}", rest["kept"], rest["stop"], rest["note"], rest["rounds"]);
    println!("   material the scan does not have: {:?}", extra(&mut s));
    let pieces = run(&mut s, "scan.select", json!({"body": scan, "unexplained": {"body": solid, "piece": 0}}));
    println!("pieces the rounds see: limit {}, {}", pieces["limit"], pieces["pieces"]);
}

/// The spoked wheel of [`a_spoked_wheel_is_revolved_from_its_section_through_a_spoke`].
fn spoked_wheel() -> Session {
    let mut part = Session::default();
    run(&mut part, "solid.cylinder", json!({"radius": 100, "height": 60, "body_name": "Wheel"}));
    run(&mut part, "solid.cylinder", json!({"radius": 94, "height": 60, "operation": "cut", "targets": ["Wheel"]}));
    run(&mut part, "solid.cylinder", json!({"radius": 95, "height": 8, "base": [0, 0, 26], "operation": "join", "targets": ["Wheel"]}));
    run(&mut part, "solid.cylinder", json!({"radius": 25, "height": 24, "base": [0, 0, 18], "operation": "join", "targets": ["Wheel"]}));
    run(&mut part, "solid.cylinder", json!({"radius": 10, "height": 60, "operation": "cut", "targets": ["Wheel"]}));
    run(
        &mut part,
        "solid.box",
        json!({"corner": [45, -12, 20], "length": 30, "width": 24, "height": 20, "operation": "cut", "targets": ["Wheel"], "name": "Window"}),
    );
    run(&mut part, "solid.pattern.circular", json!({"features": ["Window"], "axis": "Z", "count": 5}));
    part
}

/// Revolve from Scan on a wheel says what it built: the spoke whose section is the profile, by its
/// angle; that the windows were cut and kept, with the share of the scan within tolerance before
/// and after them; and no fallback. With `wall` the section is not tried and the profile is the
/// faces' alone: the note says the hub and spokes are missing, `fallbacks` names it and `wheel`
/// says `barrel_only` (the scan audit of 2026-12-02: a rim built as its barrel with no word).
#[test]
fn revolve_it_names_the_spoke_it_sectioned_and_says_when_it_builds_the_barrel_alone() {
    let part = spoked_wheel();
    let (mut s, scan) = scanned(&part, "Wheel", 2, "spoked-wheel-said");
    run(&mut s, "scan.find_all", json!({}));
    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["spokes"]["count"].as_u64(), Some(5), "{read}");
    let mark = s.checkpoint();
    let made = run(&mut s, "scan.revolve_it", json!({}));
    let wheel = &made["wheel"];
    assert_eq!(wheel["profile"], "spliced", "{made}");
    let angle = wheel["spoke_angle"].as_f64().expect("the spoke's angle");
    // The windows are at 0°, 72°, ... from the world's X: a spoke lies halfway between two, 36°
    // from each, whichever way the axis points.
    assert!(((angle - 36.0).rem_euclid(72.0)).min(72.0 - (angle - 36.0).rem_euclid(72.0)) < 3.0, "a spoke's angle, not a window's: {angle}");
    assert!(made["note"].as_str().is_some_and(|n| n.contains(&format!("{angle:.1}°"))), "the note names it: {made}");
    assert!(wheel["spokes"].as_array().is_some_and(|a| !a.is_empty() && a.iter().any(|k| k["refused"].is_null())), "{made}");
    assert_eq!(wheel["openings"], "kept", "{made}");
    let (before, after) = (wheel["within_before"].as_f64().unwrap(), wheel["within_after"].as_f64().unwrap());
    assert!(after >= before - 0.002, "the windows kept do not lower the fit: {before} then {after}");
    assert!(made.get("fallbacks").is_none(), "no fallback: {made}");
    s.restore_checkpoint(mark).unwrap();
    // One side of a skin asked for: the faces' profile, no section.
    let made = run(&mut s, "scan.revolve_it", json!({"wall": 2}));
    assert_eq!(made["wheel"]["profile"], "barrel_only", "{made}");
    assert!(made["fallbacks"].as_array().is_some_and(|f| f.iter().any(|k| k == "barrel_only_profile")), "{made}");
    assert!(made["note"].as_str().is_some_and(|n| n.contains("hub and spokes") && n.contains("missing")), "{made}");
    assert!(made["wheel"].get("spoke_angle").is_none(), "{made}");
    let _ = scan;
}

/// A wheel's window cut is judged as a step: one that leaves the body farther from the scan is
/// taken out again, with nothing of it left in the design, and the reply says so with both
/// shares. Here the "windows" cut are a slab through the whole wheel, which no scan has.
#[test]
fn a_window_cut_that_worsens_the_fit_is_taken_back_and_said() {
    let part = spoked_wheel();
    let (mut s, scan) = scanned(&part, "Wheel", 2, "spoked-wheel-judged");
    let solid = format!("{scan} Reconstructed");
    run(&mut s, "solid.cylinder", json!({"radius": 100, "height": 60, "body_name": solid}));
    run(&mut s, "solid.cylinder", json!({"radius": 94, "height": 60, "operation": "cut", "targets": [solid]}));
    run(&mut s, "solid.cylinder", json!({"radius": 95, "height": 8, "base": [0, 0, 26], "operation": "join", "targets": [solid]}));
    let features = s.doc.features.len();
    let volume_before = volume(&s, &solid);
    let before = super::super::step_fit::sample(&s, &scan, &solid);
    let kept = s.doc.clone();
    let back = move |s: &mut Session| {
        s.doc = kept;
        s.refresh();
    };
    let judged = super::judged(&mut s, &scan, &solid, true, before, back, |s| {
        run(s, "solid.box", json!({"corner": [-120, -40, -5], "length": 240, "width": 80, "height": 70, "operation": "cut", "targets": [solid]}));
        (Some(5), Some("5 openings between the spokes cut through it and patterned round the axis".into()))
    });
    assert_eq!(judged.state, "taken_back");
    assert_eq!(judged.count, None);
    let (was, with) = judged.within.expect("both shares");
    assert!(with < was - 0.05, "the slab cut away a good part of what the scan has: {was} then {with}");
    assert!(
        judged.said.as_deref().is_some_and(|w| w.contains("taken out again") && w.contains(&format!("{:.1} %", 100.0 * was))),
        "{:?}",
        judged.said
    );
    assert_eq!(judged.fallbacks(), vec!["openings_taken_back".to_owned()]);
    assert_eq!(s.doc.features.len(), features, "nothing of the cut left");
    assert!((volume(&s, &solid) - volume_before).abs() < 1e-6 * volume_before, "the body as it was");
    // A cut that helps is kept.
    let before = super::super::step_fit::sample(&s, &scan, &solid);
    let kept = s.doc.clone();
    let back = move |s: &mut Session| {
        s.doc = kept;
        s.refresh();
    };
    let judged = super::judged(&mut s, &scan, &solid, true, before, back, |s| {
        run(
            s,
            "solid.box",
            json!({"corner": [45, -12, 20], "length": 30, "width": 24, "height": 20, "operation": "cut", "targets": [solid], "name": "Window"}),
        );
        run(s, "solid.pattern.circular", json!({"features": ["Window"], "axis": "Z", "count": 5}));
        (Some(5), Some("5 openings".into()))
    });
    assert_eq!((judged.state, judged.count), ("kept", Some(5)));
    assert!(judged.fallbacks().is_empty());
}

/// The scan audit's slab (rank 6, 2026-12-02): a block 60 × 40 × 20 scanned with noise 0.02, and
/// its body built 22 tall, 2 mm of slab the scan does not have. The scan's top face lies inside
/// the body, one plane with no wall to read a prism or a plug from, so the rest rounds read it,
/// built nothing and left the 2 mm. Now the body is cut back to that face: the block's own
/// 48,000 mm³ within 0.2 %, its top 20 mm up, and a second run finds nothing left to do.
#[test]
fn reconstruct_rest_cuts_a_slab_the_scan_does_not_have_back_to_its_face() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"}));
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, "slab-cut-back");
    run(&mut s, "scan.find_all", json!({}));
    let built = format!("{scan} Reconstructed");
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 22, "body_name": built}));
    assert!((volume(&s, &built) - 52_800.0).abs() < 1.0);
    let rest = run(&mut s, "scan.reconstruct_rest", json!({}));
    assert!(rest["kept"].as_u64().unwrap_or(0) >= 1 && rest["changed"] == true, "the slab is cut back: {rest}");
    let cut_back = |round: &Value| round["kept"].as_array().is_some_and(|kept| kept.iter().any(|c| c == "scan.cut_back_it"));
    assert!(rest["rounds"].as_array().is_some_and(|rounds| rounds.iter().any(cut_back)), "by Cut Back from Scan: {rest}");
    assert!(rest.get("note").is_none(), "something was kept, so no note that nothing was: {rest}");
    let v = volume(&s, &built);
    assert!((v - 48_000.0).abs() < 2e-3 * 48_000.0, "{v} mm³ against the part's 48,000: {rest}");
    let at = super::entry_on_body(&s, &built, Vec3::new(30.0, 20.0, 30.0), Vec3::new(0.0, 0.0, -1.0), 25.0).expect("the probe meets the block");
    assert!((at.z - 20.0).abs() < 0.05, "the top is 20 mm up, not {}", at.z);
    let again = run(&mut s, "scan.reconstruct_rest", json!({}));
    assert_eq!(again["kept"], 0, "a second run changes nothing: {again}");
    assert!((volume(&s, &built) - v).abs() < 1e-6 * v, "{again}");
}

/// The same slab on a block with a boss the body has right: a boss 10 × 10 standing 6 mm on the
/// top, in the scan and in the body, and the body's block 2 mm too tall round it. The cut back to
/// the top face is held at the boss's foot: the slab goes, the boss stays (the part's 48,600 mm³
/// within 0.2 %, the boss's top 26 mm up and the face beside it 20).
#[test]
fn cut_back_it_leaves_a_boss_that_stands_on_the_face() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"}));
    run(&mut part, "solid.box", json!({"corner": [25, 15, 20], "length": 10, "width": 10, "height": 6, "operation": "join", "targets": ["Part"]}));
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, "slab-and-boss");
    run(&mut s, "scan.find_all", json!({}));
    let built = format!("{scan} Reconstructed");
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 22, "body_name": built}));
    run(&mut s, "solid.box", json!({"corner": [25, 15, 20], "length": 10, "width": 10, "height": 6, "operation": "join", "targets": [built]}));
    let pieces = run(&mut s, "scan.select", json!({"body": scan, "unexplained": {"body": built, "piece": 0}}));
    assert_eq!(pieces["pieces"][0]["side"], "extra", "{pieces}");
    let cut = run(&mut s, "scan.cut_back_it", json!({"body": scan}));
    assert_eq!(cut["fit"]["verdict"], "better", "{cut}");
    assert!((cut["depth"].as_f64().unwrap() - 2.0).abs() < 0.25, "about the 2 mm of slab: {cut}");
    let v = volume(&s, &built);
    assert!((v - 48_600.0).abs() < 2e-3 * 48_600.0, "{v} mm³ against the part's 48,600: {cut}");
    let down = Vec3::new(0.0, 0.0, -1.0);
    let boss = super::entry_on_body(&s, &built, Vec3::new(30.0, 20.0, 40.0), down, 25.0).expect("the probe meets the boss");
    let face = super::entry_on_body(&s, &built, Vec3::new(10.0, 10.0, 40.0), down, 25.0).expect("the probe meets the top");
    assert!((boss.z - 26.0).abs() < 0.05 && (face.z - 20.0).abs() < 0.05, "boss {} and face {}", boss.z, face.z);
    // With nothing selected it says what to select; with the body as it should be, nothing is extra.
    run(&mut s, "scan.select", json!({"body": scan, "none": true}));
    let refused = run_err(&mut s, "scan.cut_back_it", json!({"body": scan}));
    assert!(refused.contains("unexplained"), "{refused}");
}

/// A slab thinner than five tolerances is seen by the rest rounds and cut back: at a tolerance of
/// 0.2 mm a body 0.3, 0.6 or 1.0 mm too tall has its top face as a piece (beyond the tolerance
/// the verdict judges at, over a patch a feature wide), the rounds cut it back to the scan, and
/// a second run finds nothing left. The same block built right has no piece: the scan's noise
/// (0.02 mm) and the rounds of its edges are not features. (Scan audit, rank 6, its second
/// cause: a piece used to be what lay more than five tolerances off, so 0.6 mm stayed.)
#[test]
fn a_slab_under_five_tolerances_is_seen_by_the_rest_rounds_and_cut_back() {
    for over in [0.3, 0.6, 1.0] {
        let mut part = Session::default();
        run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"}));
        let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, &format!("slab-thin-{over}"));
        run(&mut s, "scan.tolerance", json!({"tolerance": 0.2}));
        run(&mut s, "scan.find_all", json!({}));
        let built = format!("{scan} Reconstructed");
        run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20.0 + over, "body_name": built}));
        let pieces = run(&mut s, "scan.select", json!({"body": scan, "unexplained": {"body": built}}));
        assert_eq!(pieces["pieces"][0]["side"], "extra", "{over}: {pieces}");
        assert!((pieces["pieces"][0]["area"].as_f64().unwrap() - 2400.0).abs() < 240.0, "the top face, {over}: {pieces}");
        run(&mut s, "scan.select", json!({"body": scan, "none": true}));
        let rest = run(&mut s, "scan.reconstruct_rest", json!({}));
        assert!(rest["kept"].as_u64().unwrap() >= 1, "{over}: {rest}");
        let v = volume(&s, &built);
        assert!((v - 48_000.0).abs() < 2400.0 * 0.2, "{over}: {v} mm³ against the part's 48,000: {rest}");
        let again = run(&mut s, "scan.reconstruct_rest", json!({}));
        assert_eq!((again["kept"].as_u64(), again["stop"].as_str()), (Some(0), Some("the body explains the scan")), "{over}: {again}");
    }
    // The block built right: nothing is unexplained.
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"}));
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, "slab-none");
    run(&mut s, "scan.tolerance", json!({"tolerance": 0.2}));
    let built = format!("{scan} Reconstructed");
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": built}));
    let pieces = run(&mut s, "scan.select", json!({"body": scan, "unexplained": {"body": built}}));
    assert_eq!(pieces["pieces"].as_array().map(Vec::len), Some(0), "{pieces}");
}

/// What Stacked Extrudes from Scan holds a slab's outline against the scan's slices by is the outline's exact box:
/// a circle's, and for a chain each piece's ends and each far side of an arc's circle the arc
/// passes (a slot's round ends reach 2 mm past the ends of its sides; the same arc turned the
/// other way round reaches the other side).
#[test]
fn an_outlines_box_takes_in_the_far_side_of_each_arc_it_passes() {
    use cad_values::Vec2;
    use solidcraft_scan::chain::{Outline, Piece};
    let boxed = |outline: &Outline| super::shapes::outline_box(outline).expect("a box");
    let near = |a: Vec2, b: Vec2| (a.x - b.x).det_hypot(a.y - b.y) < 1e-12;
    let (low, high) = boxed(&Outline::Circle { center: Vec2::new(3.0, -2.0), radius: 5.0 });
    assert!(near(low, Vec2::new(-2.0, -7.0)) && near(high, Vec2::new(8.0, 3.0)), "{low:?} {high:?}");
    let slot = Outline::Chain(vec![
        Piece::Line { from: Vec2::new(0.0, -2.0), to: Vec2::new(10.0, -2.0) },
        Piece::Arc { center: Vec2::new(10.0, 0.0), radius: 2.0, from: Vec2::new(10.0, -2.0), to: Vec2::new(10.0, 2.0), ccw: true },
        Piece::Line { from: Vec2::new(10.0, 2.0), to: Vec2::new(0.0, 2.0) },
        Piece::Arc { center: Vec2::new(0.0, 0.0), radius: 2.0, from: Vec2::new(0.0, 2.0), to: Vec2::new(0.0, -2.0), ccw: true },
    ]);
    let (low, high) = boxed(&slot);
    assert!(near(low, Vec2::new(-2.0, -2.0)) && near(high, Vec2::new(12.0, 2.0)), "{low:?} {high:?}");
    let back = Outline::Chain(vec![Piece::Arc {
        center: Vec2::new(10.0, 0.0),
        radius: 2.0,
        from: Vec2::new(10.0, -2.0),
        to: Vec2::new(10.0, 2.0),
        ccw: false,
    }]);
    let (low, high) = boxed(&back);
    assert!(near(low, Vec2::new(8.0, -2.0)) && near(high, Vec2::new(10.0, 2.0)), "{low:?} {high:?}");
    assert!(super::shapes::outline_box(&Outline::Chain(Vec::new())).is_none());
}

/// A wheel whose spokes are not alike: four of the five carry a casting pad across the web (each
/// its own height and distance out), one none. A section through a padded spoke turns the pad
/// into a ring all the way round, which the scan does not have. The first spoke whose section
/// closed was taken whatever it held; here that is a padded one. Revolve from Scan now turns every
/// spoke's section, measures each against the scan and keeps the one the scan lies closest to:
/// each spoke tried is in the reply with the share of the scan it held, the one kept is the one
/// that held most (not the first), and the body kept is that spoke's. (The pads also move the
/// axis read off this small wheel, so the body is not held to the padless wheel's volume here.)
#[test]
fn revolve_it_keeps_the_spoke_whose_section_the_scan_lies_closest_to() {
    let mut part = spoked_wheel();
    for (turn, out, height) in [(36.0f64, 52.0, 4.0), (108.0, 54.0, 5.0), (252.0, 56.0, 6.0), (324.0, 53.0, 7.0)] {
        // A pad 12 along the spoke and 40 across it, set on the web and turned to its spoke.
        run(&mut part, "solid.box", json!({"corner": [out, -20, 34], "length": 12, "width": 40, "height": height, "body_name": "Pad"}));
        run(&mut part, "solid.move", json!({"bodies": ["Pad"], "axis": [0, 0, 1], "angle": format!("{turn} deg")}));
        run(&mut part, "solid.combine", json!({"operation": "join", "target": "Wheel", "tools": ["Pad"]}));
    }
    let (mut s, scan) = scanned(&part, "Wheel", 2, "spoked-wheel-best");
    run(&mut s, "scan.find_all", json!({}));
    let read = run(&mut s, "scan.reconstruct", json!({}));
    assert_eq!(read["spokes"]["count"].as_u64(), Some(5), "{read}");
    let made = run(&mut s, "scan.revolve_it", json!({}));
    let wheel = &made["wheel"];
    assert_eq!(wheel["profile"], "spliced", "{made}");
    let spokes = wheel["spokes"].as_array().expect("each spoke tried");
    assert_eq!(spokes.len(), 5, "{made}");
    let held: Vec<(f64, f64)> = spokes.iter().filter_map(|k| Some((k["angle"].as_f64()?, k["within"].as_f64()?))).collect();
    assert!(held.len() >= 2, "more than one section closed and was measured: {made}");
    let best = held.iter().copied().fold((0.0, f64::NEG_INFINITY), |best, k| if k.1 > best.1 { k } else { best });
    let angle = wheel["spoke_angle"].as_f64().expect("the spoke kept");
    assert!((angle - best.0).abs() < 1e-9, "the spoke kept is the one that held most: {made}");
    // Every other spoke carries a pad and holds clearly less. (Which spoke is tried first follows
    // where the look along the axis starts, which moved with the axis once it was held to the
    // wheel's own skin: the padless spoke is now the first tried, so "not the first" no longer
    // tells the kept one from the first; four holding less does, wherever the look starts.)
    assert_eq!(held.iter().filter(|k| k.1 < best.1 - 0.005).count(), held.len() - 1, "the padded spokes' sections hold clearly less: {held:?}");
    assert!(made["note"].as_str().is_some_and(|n| n.contains("the one of 5 the scan lies closest to")), "{made}");
    // The body kept is that spoke's: measured before its windows it held what the reply says of it.
    let before = wheel["within_before"].as_f64().expect("measured before the windows");
    assert!((before - best.1).abs() < 1e-9, "{made}");
    assert_eq!(made["count"].as_u64(), Some(5), "five windows cut: {made}");
    let _ = scan;
}

/// Reconstruct the Rest counts fitted faces alongside solids:
/// 1) When a custom-named solid + fitted plane face already explain everything except an uncut hole,
///    it skips the fitted face, cuts only the hole into the custom solid, keeps the fitted face
///    separate, and finishes with a multi-body `met` verdict.
/// 2) When only fitted faces exist (no solid yet), it skips the fitted face, builds the missing
///    geometry into `<scan> Reconstructed`, and finishes with a multi-body verdict.
/// 3) Passing a fitted surface body as `into` is refused cleanly.
#[test]
fn reconstruct_rest_counts_fitted_faces_alongside_solids_and_alone() {
    // Part: 60 x 40 x 20 block with a through hole Ø 10 at (45, 20).
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"}));
    run(&mut part, "solid.cylinder", json!({"base": [45, 20, -1], "radius": 5, "height": 22, "operation": "cut", "targets": ["Part"]}));
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, "rest-fitted-faces");
    run(&mut s, "scan.find_all", json!({}));

    // Fit the top face as a surface body, and build a custom-named solid "Base" covering the block
    // without the hole. Select both and run Reconstruct the Rest with no explicit `models`.
    let fit = run(&mut s, "scan.fit_plane", json!({"body": scan, "point": [15.0, 20.0, 20.0], "make": "face"}));
    let face = fit["face"]["surface"].as_str().expect("fitted plane").to_owned();
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Base"}));

    // Passing the fitted surface body as `into` must be refused cleanly.
    let err = run_err(&mut s, "scan.reconstruct_rest", json!({"body": scan, "into": face}));
    assert!(err.contains("surface body"), "expected surface-body refusal: {err}");

    // Select both "Base" and the fitted face: Reconstruct the Rest resolves them from selection,
    // cuts the hole into "Base", leaves the fitted face separate, and returns a multi-body verdict.
    run(&mut s, "select.set", json!({"items": [{"type": "body", "name": "Base"}, {"type": "body", "name": face}]}));
    let rest = run(&mut s, "scan.reconstruct_rest", json!({"body": scan}));
    assert_eq!(rest["solid"].as_str(), Some("Base"), "{rest}");
    assert!(rest["kept"].as_u64().unwrap_or(0) >= 1, "hole should be cut into Base: {rest}");
    assert_eq!(rest["verdict"]["verdict"].as_str(), Some("met"), "{rest}");
    let rest_models: Vec<&str> = rest["models"].as_array().expect("multi-body models").iter().filter_map(Value::as_str).collect();
    assert!(rest_models.contains(&"Base") && rest_models.contains(&face.as_str()), "{rest_models:?}");
    assert!(s.model.state().body(&face).is_some_and(|b| b.is_surface()), "fitted face stays separate");

    // Case 2: fitted faces ONLY (no solid yet) covering a flat face of a stepped block + missing boss.
    let mut part2 = Session::default();
    run(&mut part2, "solid.box", json!({"length": 40, "width": 20, "height": 10, "body_name": "Part"}));
    let (mut s2, scan2) = scanned_with_noise(&part2, "Part", 0.02, "rest-fitted-only");
    run(&mut s2, "scan.find_all", json!({}));
    let fit2 = run(&mut s2, "scan.fit_plane", json!({"body": scan2, "point": [20.0, 10.0, 10.0], "make": "face"}));
    let face2 = fit2["face"]["surface"].as_str().expect("fitted plane").to_owned();
    let rest2 = run(&mut s2, "scan.reconstruct_rest", json!({"body": scan2, "models": [face2]}));
    assert!(rest2["kept"].as_u64().unwrap_or(0) >= 1, "builds the rest into <scan> Reconstructed: {rest2}");
    let built2 = format!("{scan2} Reconstructed");
    assert!(s2.model.state().body(&built2).is_some(), "created target solid: {rest2}");
    assert!(s2.model.state().body(&face2).is_some_and(|b| b.is_surface()), "fitted face preserved");
    assert_eq!(rest2["verdict"]["verdict"].as_str(), Some("met"), "{rest2}");
}

/// Reconstruct the Rest uses an isolated internal work region and never replaces or clears the
/// user's live `scan_selection` (both direct execution and off-thread `compute_commands` +
/// `accept_commands`).
#[test]
fn reconstruct_rest_leaves_user_scan_selection_untouched() {
    let mut part = Session::default();
    run(&mut part, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Part"}));
    run(&mut part, "solid.box", json!({"corner": [20, 12, 12], "length": 20, "width": 16, "height": 10, "operation": "cut", "targets": ["Part"]}));
    let (mut s, scan) = scanned_with_noise(&part, "Part", 0.02, "rest-keeps-selection");
    run(&mut s, "scan.find_all", json!({}));
    let built = format!("{scan} Reconstructed");
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": built}));

    // User selects the bottom face before running Reconstruct the Rest.
    run(&mut s, "scan.select", json!({"body": scan, "region": {"point": [10.0, 10.0, 0.0]}}));
    let before = super::super::select::selected(&s).expect("user selection active");
    assert!(before.count > 0);

    // Direct execution leaves the exact `Arc<ScanSelected>` untouched and `scan_work_region` None.
    let rest = run(&mut s, "scan.reconstruct_rest", json!({"body": scan}));
    assert!(rest["kept"].as_u64().unwrap_or(0) >= 1, "{rest}");
    let after = super::super::select::selected(&s).expect("user selection still active after reconstruct_rest");
    assert!(std::sync::Arc::ptr_eq(&before, &after), "user selection Arc must never be replaced");
    assert!(s.scan_work_region.is_none(), "internal work region cleaned up");

    // Off-thread worker (`compute_commands` + `accept_commands`) also preserves user selection untouched.
    let prepared = s.scratch().compute_commands(&[("scan.reconstruct_rest".into(), json!({"body": scan}))], None).unwrap();
    s.accept_commands(prepared).unwrap();
    let after_worker = super::super::select::selected(&s).expect("user selection survives off-thread reconstruct_rest");
    assert!(std::sync::Arc::ptr_eq(&before, &after_worker), "off-thread reconstruct_rest must not touch live selection");
}
