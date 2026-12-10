use cad_geom::det::DetMath as _;
use serde_json::{Value, json};
use cad_values::Vec3;

use crate::Session;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A scan of the block as made: its top 0.05 high, its hole Ø10.16 with its axis 0.02 off in X.
fn made_stl() -> String {
    let mut stl = String::from("solid made\n");
    let mut facet = |a: Vec3, b: Vec3, c: Vec3| {
        stl += &format!(
            "facet normal 0 0 0\nouter loop\nvertex {} {} {}\nvertex {} {} {}\nvertex {} {} {}\nendloop\nendfacet\n",
            a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z
        );
    };
    let (hole, r) = (Vec3::new(20.02, 20.0, 0.0), 5.08);
    for (z, up) in [(10.05, true), (0.0, false)] {
        for i in 0..60 {
            for j in 0..40 {
                let p = |x: usize, y: usize| Vec3::new(x as f64, y as f64, z);
                let middle = Vec3::new(i as f64 + 0.5, j as f64 + 0.5, 0.0);
                if (middle - Vec3::new(20.0, 20.0, 0.0)).len2().sqrt() < 6.5 {
                    continue;
                }
                let (a, b, c, d) = (p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
                if up {
                    facet(a, b, c);
                    facet(a, c, d);
                } else {
                    facet(a, c, b);
                    facet(a, d, c);
                }
            }
        }
    }
    let ring = |k: usize, z: f64| {
        let th = std::f64::consts::TAU * k as f64 / 90.0;
        hole + Vec3::new(r * th.det_cos(), r * th.det_sin(), z)
    };
    for i in 0..20 {
        let (z0, z1) = (0.5 * i as f64, 0.5 * (i + 1) as f64);
        for k in 0..90 {
            facet(ring(k, z0), ring(k, z1), ring(k + 1, z1));
            facet(ring(k, z0), ring(k + 1, z1), ring(k + 1, z0));
        }
    }
    stl + "endsolid made\n"
}

use solidcraft_geom::prelude::*;

/// The plan read on a block with a hole: a diameter, the hole's position, the top's flatness, the
/// block's height and a point; measured on a scan of the block as made, each check reads the
/// error planted in it, the report says so, and taking a check out is undone like any edit.
#[test]
fn a_plan_measures_each_check_on_the_scan() {
    let dir = std::env::temp_dir().join(format!("solidcraft-plan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"body_name": "Block", "operation": "new", "length": 60, "width": 40, "height": 10}));
    run(&mut s, "solid.hole", json!({"position": [20, 20, 10], "diameter": 10}));
    let err = s.execute("inspect.check_measure", &json!({})).unwrap_err().to_string();
    assert!(err.contains("no checks"), "{err}");

    let face = |p: [f64; 3]| json!({"body": "Block", "point": p});
    let dia = run(&mut s, "inspect.check_add", json!({"kind": "diameter", "face": face([25.0, 20.0, 5.0]), "tolerance": 0.1, "name": "Bore"}));
    assert!((dia["nominal"].as_f64().unwrap() - 10.0).abs() < 1e-9, "{dia}");
    let pos = run(&mut s, "inspect.check_add", json!({"kind": "position", "face": face([25.0, 20.0, 5.0])}));
    assert!((pos["plus"].as_f64().unwrap() - 0.4).abs() < 1e-9 && pos["minus"] == 0.0, "a zone, twice the medium class for Ø10: {pos}");
    run(&mut s, "inspect.check_add", json!({"kind": "flatness", "face": face([50.0, 30.0, 10.0])}));
    let height = run(&mut s, "inspect.check_add", json!({"kind": "distance", "face": face([50.0, 30.0, 10.0]), "face2": face([50.0, 30.0, 0.0])}));
    assert!((height["nominal"].as_f64().unwrap() - 10.0).abs() < 1e-9 && (height["plus"].as_f64().unwrap() - 0.2).abs() < 1e-9, "{height}");
    run(&mut s, "inspect.check_add", json!({"kind": "point", "face": face([50.0, 30.0, 10.0]), "tolerance": 0.03}));
    assert_eq!(s.doc.checks.len(), 5);
    let auto = run(&mut s, "inspect.check_add", json!({"kind": "auto", "face": face([25.0, 20.0, 5.0])}));
    assert_eq!(auto["kind"], "diameter", "a round face: {auto}");
    run(&mut s, "inspect.check_remove", json!({"check": auto["check"]}));

    let err = s.execute("inspect.check_add", &json!({"kind": "diameter", "face": face([50.0, 30.0, 10.0])})).unwrap_err().to_string();
    assert!(err.contains("not round"), "{err}");
    let err = s
        .execute("inspect.check_add", &json!({"kind": "distance", "face": face([50.0, 30.0, 10.0]), "face2": face([60.0, 20.0, 5.0])}))
        .unwrap_err()
        .to_string();
    assert!(err.contains("not parallel"), "{err}");
    let err = s.execute("inspect.check_add", &json!({"kind": "flatness", "face": face([50.0, 30.0, 10.0]), "plus": 0.1})).unwrap_err().to_string();
    assert!(err.contains("zone"), "{err}");

    let path = dir.join("made.stl");
    std::fs::write(&path, made_stl()).unwrap();
    run(&mut s, "file.insert_mesh", json!({"path": path}));
    let (html, csv) = (dir.join("report.html"), dir.join("report.csv"));
    let r = run(&mut s, "inspect.check_measure", json!({"html": html, "csv": csv}));
    let checks = r["checks"].as_array().unwrap();
    let actual = |i: usize| checks[i]["actual"].as_f64().unwrap_or_else(|| panic!("check {i} unmeasured: {r}"));
    assert!((actual(0) - 10.16).abs() < 0.01, "the bore: {r}");
    assert_eq!(checks[0]["pass"], false, "0.16 over a ±0.1 bore");
    assert!((actual(1) - 0.04).abs() < 0.01 && checks[1]["pass"] == true, "the axis 0.02 off: {r}");
    assert!(actual(2) < 0.01 && checks[2]["pass"] == true, "the top is flat: {r}");
    assert!((actual(3) - 10.05).abs() < 0.005 && checks[3]["pass"] == true, "the height: {r}");
    assert!((actual(4) - 0.05).abs() < 0.005 && checks[4]["pass"] == false, "the top 0.05 high against ±0.03: {r}");
    assert_eq!((r["passed"].as_u64(), r["failed"].as_u64(), r["unmeasured"].as_u64()), (Some(3), Some(2), Some(0)), "{r}");
    let page = std::fs::read_to_string(&html).unwrap();
    assert!(page.contains("3 of 5 checks pass") && page.contains("Bore"), "{page}");
    assert_eq!(std::fs::read_to_string(&csv).unwrap().lines().count(), 6, "a header and a line a check");
    assert!(s.inspection.as_ref().is_some_and(|i| i.current(&s) && i.results.len() == 5));
    // The block hidden and shown again changes the view, not the design: the labels stay. On the
    // revision alone they went with the first change of view (2026-11-30).
    run(&mut s, "browser.visibility", json!({"items": ["Block"], "visible": false}));
    run(&mut s, "browser.visibility", json!({"items": ["Block"], "visible": true}));
    assert!(s.inspection.as_ref().is_some_and(|i| i.current(&s)), "a view change keeps the results");

    let first = s.doc.checks[0].id;
    let gone = run(&mut s, "inspect.check_remove", json!({"check": first}));
    assert_eq!(gone["left"], 4);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc.checks.len(), 5, "undone");
    assert_eq!(run(&mut s, "inspect.check_list", json!({}))["checks"].as_array().unwrap().len(), 5);
    assert_eq!(run(&mut s, "inspect.check_remove", json!({"all": true}))["left"], 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A check holds the part to what the model read when the check was added, not to what the
/// model reads after a later edit (it used to: a bore checked at Ø10 ± 0.2 and then modelled at
/// Ø12 was measured against Ø12, and the part as drawn failed). The scan of the block as made
/// (hole Ø10.16, 0.02 off; top 0.05 high) against checks added at Ø10 and 10 high:
/// - the hole edited to Ø12: the bore is still held to Ø10 (10.16 passes ± 0.2), found where the
///   check kept it, and the row says the model now has Ø12; its position is unchanged (same axis);
/// - the hole taken away: the bore is still measured, and the row says the model has no face there;
/// - the block edited to 10.5 high: the height is still held to 10 (10.05 passes ± 0.2), the top's
///   point to where it was (0.05 off, not 0.45), and each says the face is 0.5 mm away;
/// - Take Nominal from Model: the height is held to 10.5 from then on (10.05 fails), one undo step;
/// - a check that kept nothing (a design saved before checks did) follows the model and says so.
#[test]
fn a_check_holds_what_it_read_when_added_whatever_the_model_reads_later() {
    let dir = std::env::temp_dir().join(format!("solidcraft-plan-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"body_name": "Block", "name": "Base", "operation": "new", "length": 60, "width": 40, "height": 10}));
    run(&mut s, "solid.hole", json!({"position": [20, 20, 0], "direction": [0, 0, 1], "diameter": 10, "name": "H"}));
    let face = |p: [f64; 3]| json!({"body": "Block", "point": p});
    let bore = run(&mut s, "inspect.check_add", json!({"kind": "diameter", "face": face([25.0, 20.0, 5.0]), "tolerance": 0.2}));
    assert!(bore["nominal"] == 10.0 && bore["nominal_from"] == "kept" && bore.get("changed").is_none() && bore.get("model").is_none(), "{bore}");
    run(&mut s, "inspect.check_add", json!({"kind": "position", "face": face([25.0, 20.0, 5.0])}));
    run(&mut s, "inspect.check_add", json!({"kind": "distance", "face": face([50.0, 30.0, 10.0]), "face2": face([50.0, 30.0, 0.0])}));
    run(&mut s, "inspect.check_add", json!({"kind": "point", "face": face([50.0, 30.0, 10.0]), "tolerance": 0.1}));
    let path = dir.join("made.stl");
    std::fs::write(&path, made_stl()).unwrap();
    run(&mut s, "file.insert_mesh", json!({"path": path}));
    let measured = |s: &mut Session| run(s, "inspect.check_measure", json!({}))["checks"].as_array().unwrap().clone();
    let actual = |rows: &[Value], i: usize| rows[i]["actual"].as_f64().unwrap_or_else(|| panic!("check {i} unmeasured: {}", rows[i]));

    // The hole modelled at Ø12: the check still holds Ø10.
    run(&mut s, "timeline.edit", json!({"feature": "H", "set": {"diameter": "12"}}));
    let rows = measured(&mut s);
    assert!(rows[0]["nominal"] == 10.0 && rows[0]["model"] == 12.0, "{}", rows[0]);
    let said = rows[0]["changed"].as_str().unwrap();
    assert!(said.contains("Ø10.000") && said.contains("Ø12.000"), "{said}");
    assert!((actual(&rows, 0) - 10.16).abs() < 0.01 && rows[0]["pass"] == true, "Ø10.16 against Ø10 ± 0.2: {}", rows[0]);
    assert!(rows[1].get("changed").is_none() && (actual(&rows, 1) - 0.04).abs() < 0.01, "the axis is where it was: {}", rows[1]);

    // The hole taken away: still measured where the check kept it.
    run(&mut s, "timeline.suppress", json!({"feature": "H", "suppressed": true}));
    let rows = measured(&mut s);
    assert!(rows[0]["changed"].as_str().unwrap().contains("no such face"), "{}", rows[0]);
    assert!((actual(&rows, 0) - 10.16).abs() < 0.01 && rows[0]["pass"] == true && rows[0].get("problem").is_none(), "{}", rows[0]);
    run(&mut s, "timeline.suppress", json!({"feature": "H", "suppressed": false}));
    run(&mut s, "timeline.edit", json!({"feature": "H", "set": {"diameter": "10"}}));
    assert!(measured(&mut s)[0].get("changed").is_none(), "the model reads Ø10 again");

    // The block modelled 10.5 high: the height and the top's point are held where they were.
    run(&mut s, "timeline.edit", json!({"feature": "Base", "set": {"height": "10.5"}}));
    let rows = measured(&mut s);
    assert!(rows[2]["nominal"] == 10.0 && rows[2]["model"] == 10.5, "{}", rows[2]);
    assert!((actual(&rows, 2) - 10.05).abs() < 0.005 && rows[2]["pass"] == true, "10.05 against 10 ± 0.2: {}", rows[2]);
    assert!(rows[3]["changed"].as_str().unwrap().contains("0.500 mm"), "{}", rows[3]);
    assert!((actual(&rows, 3) - 0.05).abs() < 0.005 && rows[3]["pass"] == true, "0.05 off where the top was: {}", rows[3]);

    // Taken from the model on purpose: 10.5 from now on, the tolerance as it was.
    let height = s.doc.checks[2].id;
    let up = run(&mut s, "inspect.check_update", json!({"check": height}));
    assert!(up["updated"][0]["nominal"] == 10.5 && up["updated"][0]["was"] == 10.0 && up["updated"][0].get("changed").is_none(), "{up}");
    let rows = measured(&mut s);
    assert!(rows[2]["pass"] == false && (rows[2]["deviation"].as_f64().unwrap() + 0.45).abs() < 0.005, "10.05 against 10.5 ± 0.2: {}", rows[2]);
    assert!(rows[3]["changed"].is_string(), "the point's check was not asked for");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc.checks[2].nominal.map(|k| k.size), Some(10.0), "one undo step");
    let all = run(&mut s, "inspect.check_update", json!({"all": true, "class": "fine"}));
    assert_eq!((all["updated"].as_array().unwrap().len(), all["skipped"].as_array().unwrap().len()), (4, 0), "{all}");
    assert!((s.doc.checks[2].plus - 0.1).abs() < 1e-12, "fine for 10.5 mm is ± 0.1: {:?}", s.doc.checks[2]);
    assert!(s.execute("inspect.check_update", &json!({})).is_err() && s.execute("inspect.check_update", &json!({"check": 1, "all": true})).is_err());

    // A check that kept nothing follows the model, as it did before checks kept theirs, and says so.
    s.doc_mut().checks[0].nominal = None;
    run(&mut s, "timeline.edit", json!({"feature": "H", "set": {"diameter": "12"}}));
    let old = &run(&mut s, "inspect.check_list", json!({}))["checks"][0];
    assert!(old["nominal"] == 12.0 && old["nominal_from"] == "model" && old.get("changed").is_none(), "{old}");
    // Saved and read again, a kept nominal is what it was.
    let kept = s.doc.checks[2].clone();
    let again: solidcraft_doc::inspection::Check = serde_json::from_value(serde_json::to_value(&kept).unwrap()).unwrap();
    assert_eq!(again, kept);
    let _ = std::fs::remove_dir_all(&dir);
}
