//! Wheel kernel cases (SCAN-PLAN, "Wheel route and (u, v) trims"): does the kernel build drafted
//! and lofted pocket cuts on a turned wheel body, patterned five times round its axis?
//!
//! Each case runs its recipe as engine commands and grades the result as the kernel rig does
//! (`apps/solidcraft-cli/src/kernel_cases.rs`): every feature evaluated without an error, one
//! body, one closed shell, the record's structure and geometry checks, SMLib's `check(All)`
//! (no verdict where SMLib cannot take the record is shown, not graded, as in the rig), and
//! volumes within the rig's relative 1e-3.
//!
//! Every expected number is worked out here by hand: the bodies' volumes by Pappus, the blind
//! pocket's by integrating its drafted cross-section. Where no number is known (lofts and
//! spline pockets) the case grades invariants: the five-fold pattern removes five times what one
//! pocket removes, so a pattern that drops or doubles a copy fails.
//!
//! Bodies: a profile on XZ (sketch x = world X, sketch y = world −Z) revolved about world Z.
//! Flat wheel: rectangles [30,0]–[190,20] (the disc, z −20…0) and [190,−100]–[200,60] (the
//! barrel, z −60…100). Cone wheel: the polyline [30,0] [190,30] [190,−100] [200,−100] [200,60]
//! [190,60] [190,50] [30,20] (a disc 20 thick whose top falls from z 0 at r 30 to −30 at r 190).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cad_geom::det::DetMath as _;
use std::f64::consts::PI;

use serde_json::Value;
use solidcraft_derive::json;

use crate::Session;
use crate::kernel::{SmlibCheck, measure, validity};

/// The rig's relative tolerance on volumes (`oracle::REL_TOL`).
const REL_TOL: f64 = 1e-3;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    match s.execute(id, &p) {
        Ok(v) => v,
        Err(e) => panic!("{id} {p}: {e}"),
    }
}

/// What the rig grades of the design as it stands, and its one body's volume.
struct Graded {
    volume: f64,
    bbox: ([f64; 3], [f64; 3]),
    smlib: String,
}

/// Grades the design as the kernel rig does; panics, naming the check, on any failure.
fn grade(s: &Session, stage: &str) -> Graded {
    let errors: Vec<String> = s.model.results.iter().filter_map(|r| r.error.as_ref().map(|e| e.to_string())).collect();
    assert!(errors.is_empty(), "{stage}: features failed: {errors:?}");
    let world = s.world_state().unwrap();
    assert_eq!(world.bodies.len(), 1, "{stage}: body count {}", world.bodies.len());
    let b = &world.bodies[0];
    let m = measure(&b.body).unwrap_or_else(|e| panic!("{stage}: measure: {e}"));
    assert_eq!(m.shells, 1, "{stage}: shells {}", m.shells);
    let v = validity(&b.body);
    assert!(v.record.is_ok(), "{stage}: record check: {:?}", v.record);
    let smlib = match &v.smlib {
        Some(SmlibCheck::Valid) => "ok".to_string(),
        Some(SmlibCheck::Invalid(e)) => panic!("{stage}: SMLib check: {e}"),
        Some(SmlibCheck::NotSupported(e)) => format!("no verdict: {e}"),
        None => "not run".to_string(),
    };
    eprintln!("{stage}: volume {:.3} mm³, smlib {smlib}", m.volume);
    Graded { volume: m.volume, bbox: (m.bbox.min.into(), m.bbox.max.into()), smlib }
}

fn assert_rel(stage: &str, got: f64, want: f64, why: &str) {
    let rel = (got - want).abs() / want.abs();
    assert!(rel <= REL_TOL, "{stage}: {got:.3} against {want:.3} ({why}), off by {rel:.2e}");
}

/// A closed polyline's volume turned about the sketch's y axis, by Pappus: 2π ∫∫ x dA, with
/// ∫∫ x dA = |Σ (x_i y_j − x_j y_i)(x_i + x_j)| / 6 over its edges (i, j).
fn turned_volume(poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    let s: f64 = (0..n)
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            (a[0] * b[1] - b[0] * a[1]) * (a[0] + b[0])
        })
        .sum();
    2.0 * PI * s.abs() / 6.0
}

const FLAT_DISC: [[f64; 2]; 2] = [[30.0, 0.0], [190.0, 20.0]];
const FLAT_BARREL: [[f64; 2]; 2] = [[190.0, -100.0], [200.0, 60.0]];
const CONE: [[f64; 2]; 8] = [[30.0, 0.0], [190.0, 30.0], [190.0, -100.0], [200.0, -100.0], [200.0, 60.0], [190.0, 60.0], [190.0, 50.0], [30.0, 20.0]];

fn rect(r: [[f64; 2]; 2]) -> [[f64; 2]; 4] {
    [[r[0][0], r[0][1]], [r[1][0], r[0][1]], [r[1][0], r[1][1]], [r[0][0], r[1][1]]]
}

/// Revolves the sketch `Profile` about world Z into `Wheel`.
fn revolve(s: &mut Session) {
    run(s, "solid.revolve", json!({"sketch": "Profile", "axis": {"origin": [0, 0, 0], "dir": [0, 0, 1]}, "body_name": "Wheel", "name": "Turn"}));
}

/// The flat wheel. Its volume: the disc π(190² − 30²)·20 plus the barrel π(200² − 190²)·160.
fn flat_wheel() -> (Session, f64) {
    let mut s = Session::default();
    run(&mut s, "sketch.create", json!({"name": "Profile", "plane": "XZ"}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": FLAT_DISC[0], "p1": FLAT_DISC[1]}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": FLAT_BARREL[0], "p1": FLAT_BARREL[1]}));
    run(&mut s, "sketch.finish", json!({}));
    revolve(&mut s);
    let want = PI * (190f64.det_powi(2) - 30f64.det_powi(2)) * 20.0 + PI * (200f64.det_powi(2) - 190f64.det_powi(2)) * 160.0;
    // Pappus on the two rectangles agrees with the closed form: the check checks itself.
    assert_rel("flat wheel by Pappus", turned_volume(&rect(FLAT_DISC)) + turned_volume(&rect(FLAT_BARREL)), want, "closed form");
    (s, want)
}

/// The cone wheel, its profile drawn as eight lines. Its volume by Pappus on the polyline.
fn cone_wheel() -> (Session, f64) {
    let mut s = Session::default();
    run(&mut s, "sketch.create", json!({"name": "Profile", "plane": "XZ"}));
    for i in 0..CONE.len() {
        run(&mut s, "sketch.line", json!({"points": [CONE[i], CONE[(i + 1) % CONE.len()]]}));
    }
    run(&mut s, "sketch.finish", json!({}));
    revolve(&mut s);
    (s, turned_volume(&CONE))
}

/// Builds the body, checks it against its closed form, runs `cut` (which adds the features
/// named in `features`), grades one pocket, patterns `features` `count` times round Z and grades
/// again. Returns (body volume, removed by one, removed by `count`).
fn pocketed(body: fn() -> (Session, f64), cut: impl FnOnce(&mut Session), features: &[&str], count: u32, case: &str) -> (f64, f64, f64) {
    let (mut s, want_body) = body();
    let whole = grade(&s, &format!("{case}: body"));
    assert_rel(&format!("{case}: body"), whole.volume, want_body, "Pappus");
    cut(&mut s);
    let one = grade(&s, &format!("{case}: one pocket"));
    run(&mut s, "solid.pattern.circular", json!({"features": features, "axis": "Z", "count": count, "name": "Round"}));
    let all = grade(&s, &format!("{case}: {count} pockets"));
    // The cuts stay inside the turned body: the box is the body's.
    assert_eq!(format!("{:.3?}", all.bbox), format!("{:.3?}", whole.bbox), "{case}: the box moved");
    let (r1, rn) = (want_body - one.volume, want_body - all.volume);
    eprintln!("{case}: removed one {r1:.3} mm³, {count} {rn:.3} mm³ ({:.6}×); smlib {}", rn / r1, all.smlib);
    assert!(r1 > 0.0, "{case}: one pocket removed nothing");
    assert_rel(&format!("{case}: {count} pockets removed"), rn, f64::from(count) * r1, "count × one pocket");
    (want_body, r1, rn)
}

/// The blind pocket's sketch and cut: a rounded rectangle [80,−25]–[165,25], radius 8, on XY,
/// cut 12 down with a 12° inward taper.
fn blind_pocket(s: &mut Session) {
    run(s, "sketch.create", json!({"name": "Pocket sketch", "plane": "XY"}));
    run(s, "sketch.rectangle.rounded", json!({"p0": [80, -25], "p1": [165, 25], "radius": 8}));
    run(s, "sketch.finish", json!({}));
    run(
        s,
        "solid.extrude",
        json!({"sketch": "Pocket sketch", "direction": "negative", "distance": 12, "taper": "-12 deg", "operation": "cut", "name": "Pocket"}),
    );
}

/// The blind pocket's volume. At depth z every wall has moved in by t = z·tan 12°: the
/// straight sides are planes, so the rectangle is (W − 2t) × (H − 2t); each corner arc is a cone
/// about its own centre, so its radius is r − t. A rounded rectangle's area is
/// WH − (4 − π)r², so A(t) = (W − 2t)(H − 2t) − (4 − π)(r − t)², and with k = tan 12°,
/// T = kD:
///   V = ∫₀ᴰ A(kz) dz = D·[WH − (W + H)T + 4T²/3] − (4 − π)·[r³ − (r − T)³] / (3k).
/// W 85, H 50, r 8, D 12: T = 2.5507, V ≈ 46,500.6 mm³ (r − T > 0: no corner closes).
fn blind_pocket_volume() -> f64 {
    let (w, h, r, d) = (85.0f64, 50.0f64, 8.0f64, 12.0f64);
    let k = 12f64.to_radians().det_tan();
    let t = k * d;
    assert!(r - t > 0.0);
    d * (w * h - (w + h) * t + 4.0 * t * t / 3.0) - (4.0 - PI) * (r.det_powi(3) - (r - t).det_powi(3)) / (3.0 * k)
}

#[test]
fn blind_drafted_pockets_on_a_flat_wheel_remove_their_frustum_five_times() {
    let want = blind_pocket_volume();
    let (_, r1, r5) = pocketed(flat_wheel, blind_pocket, &["Pocket"], 5, "blind-drafted-pocket");
    assert_rel("blind-drafted-pocket: one pocket removed", r1, want, "the drafted frustum by hand");
    assert_rel("blind-drafted-pocket: five pockets removed", r5, 5.0 * want, "five frustums by hand");
}

#[test]
fn a_drafted_window_through_the_floor_of_a_drafted_pocket_patterns_five_times() {
    let window = |s: &mut Session| {
        blind_pocket(s);
        run(s, "sketch.create", json!({"name": "Window sketch", "plane": "XY", "offset": -12}));
        run(s, "sketch.rectangle.rounded", json!({"p0": [100, -12], "p1": [145, 12], "radius": 5}));
        run(s, "sketch.finish", json!({}));
        run(
            s,
            "solid.extrude",
            json!({"sketch": "Window sketch", "direction": "negative", "through_all": true, "taper": "-5 deg", "operation": "cut", "name": "Window"}),
        );
    };
    pocketed(flat_wheel, window, &["Pocket", "Window"], 5, "pocket-down-to-window");
}

/// A periodic fit-point spline on its own XY sketch at `offset`.
fn spline_sketch(s: &mut Session, name: &str, offset: f64, points: &[[f64; 2]]) {
    run(s, "sketch.create", json!({"name": name, "plane": "XY", "offset": offset}));
    run(s, "sketch.spline.fit_point", json!({"points": points, "periodic": true}));
    run(s, "sketch.finish", json!({}));
}

const LOFT_TOP: [[f64; 2]; 8] =
    [[85.0, 0.0], [95.0, 28.0], [130.0, 36.0], [168.0, 30.0], [172.0, 0.0], [168.0, -30.0], [130.0, -36.0], [95.0, -28.0]];
const LOFT_BOTTOM: [[f64; 2]; 8] =
    [[110.0, 0.0], [115.0, 10.0], [130.0, 13.0], [145.0, 10.0], [148.0, 0.0], [145.0, -10.0], [130.0, -13.0], [115.0, -10.0]];

/// The lofted pocket: a loft cut from the top spline at z 0 to the bottom one at z −60, through
/// the whole disc (whose top is at z −10.3 … −26.6 under it and bottom at −30.3 … −46.6).
fn lofted_pocket(s: &mut Session) {
    spline_sketch(s, "Loft top", 0.0, &LOFT_TOP);
    spline_sketch(s, "Loft bottom", -60.0, &LOFT_BOTTOM);
    run(s, "solid.loft", json!({"sections": [{"sketch": "Loft top"}, {"sketch": "Loft bottom"}], "operation": "cut", "name": "Loft"}));
}

#[test]
fn a_lofted_spline_pocket_through_a_cone_wheel_patterns_five_times() {
    pocketed(cone_wheel, lofted_pocket, &["Loft"], 5, "lofted-spline-pocket");
}

#[test]
fn a_drafted_spline_pocket_grazing_the_barrel_patterns_five_times() {
    let cut = |s: &mut Session| {
        spline_sketch(
            s,
            "Graze sketch",
            0.0,
            &[[85.0, 0.0], [95.0, 28.0], [130.0, 40.0], [180.0, 38.0], [194.0, 0.0], [180.0, -38.0], [130.0, -40.0], [95.0, -28.0]],
        );
        run(
            s,
            "solid.extrude",
            json!({"sketch": "Graze sketch", "direction": "negative", "distance": 38, "taper": "-15 deg", "operation": "cut", "name": "Graze"}),
        );
    };
    pocketed(cone_wheel, cut, &["Graze"], 5, "drafted-pocket-grazing-barrel");
}

// Extensions.

/// The section of a 3 mm round on the blind pocket's top rim, square to the rim. The rim is the
/// edge between the flat top and a wall drafted 12° in going down, so the material's angle there
/// is θ = 90° + 12° = 102°. In that section, with the rim at the origin, u along the top into the
/// material and w up: the round's circle is tangent to the top at T1 = (a, 0) and to the wall at
/// T2 = a·(−sin 12°, −cos 12°), a = r / tan(θ/2), its centre C on the bisector r / sin(θ/2) from
/// the rim. The material it takes is the kite O T1 C T2 (area r·a) less the circle's sector
/// T1 C T2 (angle π − θ, centroid 4r·sin((π−θ)/2) / (3(π−θ)) from C towards O).
/// Returns (area, u of its centroid).
fn rim_round_section(r: f64) -> (f64, f64) {
    let theta = 102f64.to_radians();
    let a = r / (theta / 2.0).det_tan();
    let d = r / (theta / 2.0).det_sin();
    let wall = [-(12f64.to_radians().det_sin()), -(12f64.to_radians().det_cos())];
    let bis = {
        let b = [1.0 + wall[0], wall[1]];
        let n = (b[0] * b[0] + b[1] * b[1]).sqrt();
        [b[0] / n, b[1] / n]
    };
    let (o, t1, c, t2) = ([0.0, 0.0], [a, 0.0], [d * bis[0], d * bis[1]], [a * wall[0], a * wall[1]]);
    let tri = |p: [f64; 2], q: [f64; 2], s: [f64; 2]| {
        let area = 0.5 * ((q[0] - p[0]) * (s[1] - p[1]) - (s[0] - p[0]) * (q[1] - p[1])).abs();
        (area, (p[0] + q[0] + s[0]) / 3.0)
    };
    let (k1, u1) = tri(o, t1, c);
    let (k2, u2) = tri(o, c, t2);
    let phi = PI - theta;
    let sector = 0.5 * r * r * phi;
    let along = 4.0 * r * (phi / 2.0).det_sin() / (3.0 * phi);
    let us = c[0] - along * bis[0];
    let area = k1 + k2 - sector;
    assert!((k1 + k2 - r * a).abs() < 1e-9);
    (area, (k1 * u1 + k2 * u2 - sector * us) / area)
}

/// The volume the 3 mm round takes off the blind pocket's rim, by Pappus on its section: along
/// the four straight sides (2·(85 − 16) + 2·(50 − 16) = 206 mm) and round the four corner arcs,
/// one turn in all about the corners' centres at the section's centroid radius 8 + u.
fn rim_round_volume() -> f64 {
    let (area, u) = rim_round_section(3.0);
    area * (206.0 + 2.0 * PI * (8.0 + u))
}

/// The blind pocket, then a 3 mm round on its top rim, picked by a point on each of its eight
/// edges (the four sides' middles, the four arcs' middles).
fn rounded_blind_pocket(s: &mut Session) {
    blind_pocket(s);
    let k = 8.0 * std::f64::consts::FRAC_1_SQRT_2;
    let edges = json!([
        [122.5, 25, 0],
        [122.5, -25, 0],
        [80, 0, 0],
        [165, 0, 0],
        [88.0 - k, 17.0 + k, 0],
        [157.0 + k, 17.0 + k, 0],
        [157.0 + k, -17.0 - k, 0],
        [88.0 - k, -17.0 - k, 0]
    ]);
    run(s, "solid.fillet", json!({"edges": edges, "radius": 3, "name": "Rim round"}));
}

#[test]
fn a_rounded_rim_on_the_blind_pocket_patterns_five_times() {
    let want = blind_pocket_volume() + rim_round_volume();
    eprintln!("rounded-blind-pocket: round takes {:.4} mm³ by hand", rim_round_volume());
    let (_, r1, r5) = pocketed(flat_wheel, rounded_blind_pocket, &["Pocket", "Rim round"], 5, "rounded-blind-pocket");
    assert_rel("rounded-blind-pocket: one removed", r1, want, "frustum + round by hand");
    assert_rel("rounded-blind-pocket: five removed", r5, 5.0 * want, "five by hand");
}

/// A circular segment on the chord `a`–`b` bulging `h` to the chord's left (from a to b): its
/// area and the x of its centroid. R = (c²/4 + h²) / 2h, half angle α = asin(c / 2R), area
/// R²(α − sin α cos α), centroid (2/3)·R·sin³α / (α − sin α cos α) from the centre towards the
/// bulge. Also the arc's middle point.
fn segment(a: [f64; 2], b: [f64; 2], h: f64) -> (f64, f64, [f64; 2]) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let c = (dx * dx + dy * dy).sqrt();
    let left = [-dy / c, dx / c];
    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let r = (c * c / 4.0 + h * h) / (2.0 * h);
    let alpha = (c / (2.0 * r)).det_asin();
    let k = alpha - alpha.det_sin() * alpha.det_cos();
    let area = r * r * k;
    let centre = [mid[0] - (r - h) * left[0], mid[1] - (r - h) * left[1]];
    let dist = 2.0 / 3.0 * r * alpha.det_sin().det_powi(3) / k;
    (area, centre[0] + dist * left[0], [mid[0] + h * left[0], mid[1] + h * left[1]])
}

/// The crown's rise: each disc line bows 4 mm up (sketch −y, world +Z) at its middle.
const CROWN: f64 = 4.0;

/// The cone wheel with its two disc lines made arcs bowing up by [`CROWN`]: the top arc adds a
/// segment to the profile, the bottom one takes one away. Volume by Pappus: the polyline's, plus
/// 2π·area·x̄ of the top segment, less that of the bottom one.
fn crowned_wheel() -> (Session, f64) {
    let mut s = Session::default();
    run(&mut s, "sketch.create", json!({"name": "Profile", "plane": "XZ"}));
    // Up (sketch −y) is the left going from x 190 to x 30 along either line.
    let (top_area, top_x, top_mid) = segment(CONE[1], CONE[0], CROWN);
    let (bot_area, bot_x, bot_mid) = segment(CONE[6], CONE[7], CROWN);
    assert!(top_mid[1] < 15.0 && bot_mid[1] < 35.0, "both bulge up: {top_mid:?} {bot_mid:?}");
    run(&mut s, "sketch.arc.three_point", json!({"start": CONE[0], "end": CONE[1], "through": top_mid}));
    for i in 1..6 {
        run(&mut s, "sketch.line", json!({"points": [CONE[i], CONE[i + 1]]}));
    }
    run(&mut s, "sketch.arc.three_point", json!({"start": CONE[6], "end": CONE[7], "through": bot_mid}));
    run(&mut s, "sketch.line", json!({"points": [CONE[7], CONE[0]]}));
    run(&mut s, "sketch.finish", json!({}));
    revolve(&mut s);
    let want = turned_volume(&CONE) + 2.0 * PI * (top_area * top_x - bot_area * bot_x);
    (s, want)
}

#[test]
fn a_lofted_pocket_through_a_crowned_disc_patterns_five_times() {
    pocketed(crowned_wheel, lofted_pocket, &["Loft"], 5, "crowned-disc-lofted-pocket");
}

#[test]
fn the_lofted_pocket_patterns_three_six_and_ten_times() {
    for count in [3, 6, 10] {
        pocketed(cone_wheel, lofted_pocket, &["Loft"], count, &format!("lofted-pocket-x{count}"));
    }
}

/// The scanned wheel's mesh, its triangles about `edge` long with noise `sigma` along the
/// normals (fixed seed), from `degraded` (`crates/testkit/src/scan_degrade.rs`); `sigma` 0 and
/// `edge` 0 give the exact body's own display mesh.
fn scanned(s: &Session, sigma: f64, edge: f64) -> (Vec<cad_values::Vec3>, Vec<[u32; 3]>) {
    use solidcraft_testkit::scan_degrade::{Degrade, Scan, degraded};
    let world = s.world_state().unwrap();
    let mesh = world.bodies[0].body.mesh(&crate::kernel::MeshTolerance { chord: 0.005, angle: None }).unwrap();
    let clean = Scan { points: mesh.positions.iter().map(|p| [p.x, p.y, p.z]).collect(), triangles: mesh.triangles.clone() };
    let scan = degraded(&clean, &Degrade { seed: 20_261_203, edge, sigma, ..Degrade::default() });
    (scan.points.iter().map(|p| cad_values::Vec3::new(p[0], p[1], p[2])).collect(), scan.triangles)
}

/// The pocket's outline where the plane z = `z` cuts the scan (Section's own tool,
/// `solidcraft_scan::section::section`), as pieces: every run lying wholly within 38 mm of the
/// pocket's middle (130, 0). Nothing else the plane cuts comes that close: the disc's edges at
/// that height are circles of radius about 65 and 171 (65 and 41 mm away), the barrel's 190 and
/// 200. On the exact mesh this is one closed run; on a scan it is that loop (open only where the
/// scan has a hole) and, beside it, the crossings of triangles the scan has folded over, a
/// triangle or two long each: all are taken as they come.
/// Also returns how many pieces and how many were closed.
fn pocket_outline(points: &[cad_values::Vec3], triangles: &[[u32; 3]], z: f64) -> (Vec<Vec<[f64; 2]>>, usize, usize) {
    use cad_values::{Plane, Vec3};
    let plane = Plane { origin: Vec3::new(0.0, 0.0, z), x: Vec3::new(1.0, 0.0, 0.0), y: Vec3::new(0.0, 1.0, 0.0) };
    let runs = solidcraft_scan::section::section(&solidcraft_scan::Scan::new(points, triangles), &plane);
    let near: Vec<_> = runs.iter().filter(|r| r.points.iter().all(|p| (p.x - 130.0).det_hypot(p.y) < 38.0)).collect();
    assert!(!near.is_empty(), "nothing cut round the pocket at z {z}");
    let closed = near.iter().filter(|r| r.closed).count();
    let pieces = near
        .iter()
        .map(|r| {
            let mut v: Vec<[f64; 2]> = r.points.iter().map(|p| [p.x, p.y]).collect();
            if r.closed {
                v.push(v[0]);
            }
            v
        })
        .collect();
    (pieces, near.len(), closed)
}

/// Where a ray from `o` at angle `a` leaves the outline made of `pieces` (polylines; the
/// farthest crossing), if it crosses it.
fn ray_exit(pieces: &[Vec<[f64; 2]>], o: [f64; 2], a: f64) -> Option<[f64; 2]> {
    let d = [a.det_cos(), a.det_sin()];
    let mut far: Option<f64> = None;
    for (p, q) in pieces.iter().flat_map(|l| l.windows(2).map(|w| (w[0], w[1]))) {
        let e = [q[0] - p[0], q[1] - p[1]];
        let den = d[0] * e[1] - d[1] * e[0];
        if den.abs() < 1e-15 {
            continue;
        }
        let w = [p[0] - o[0], p[1] - o[1]];
        let t = (w[0] * e[1] - w[1] * e[0]) / den;
        let u = (w[0] * d[1] - w[1] * d[0]) / den;
        if t > 0.0 && (0.0..=1.0).contains(&u) && far.is_none_or(|f| t > f) {
            far = Some(t);
        }
    }
    far.map(|t| [o[0] + t * d[0], o[1] + t * d[1]])
}

/// The band the loops are read in. The loft's own sections (z 0 and −60) lie above and below
/// the disc, where the scan has nothing to cut; a plane cuts the pocket's wall all the way round,
/// inside the disc's material, only between about z −26 and −32.5: there the near side
/// (x ≥ 85 + 25t, t = −z/60) is outside the disc bottom's radius 30 + 160(−z − 20)/30 and the far
/// side (x ≤ 172 − 24t) inside the disc top's 30 + 160(−z)/30. Kept 0.2 mm in from the top and
/// 0.5 mm from the bottom, where the pocket comes within 3 mm of the disc's edge circle.
const BAND: [f64; 2] = [-26.2, -32.0];

/// Heights the pocket is read at through [`BAND`], angles sampled at each, harmonics of the
/// wall's model, points of each fitted section.
const HEIGHTS: usize = 40;
const RAYS: usize = 256;
const HARMONICS: usize = 12;
const LOOP_POINTS: usize = 48;

/// `n` heights evenly through [`BAND`], ends included.
fn heights(n: usize) -> Vec<f64> {
    (0..n).map(|i| BAND[0] + (BAND[1] - BAND[0]) * i as f64 / (n - 1) as f64).collect()
}

/// Solves the symmetric positive definite system `a x = b` (Cholesky).
fn solve_spd(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for j in 0..n {
        let d = (a[j][j] - (0..j).map(|k| a[j][k] * a[j][k]).sum::<f64>()).sqrt();
        a[j][j] = d;
        for i in j + 1..n {
            a[i][j] = (a[i][j] - (0..j).map(|k| a[i][k] * a[j][k]).sum::<f64>()) / d;
        }
    }
    for i in 0..n {
        b[i] = (b[i] - (0..i).map(|k| a[i][k] * b[k]).sum::<f64>()) / a[i][i];
    }
    for i in (0..n).rev() {
        b[i] = (b[i] - (i + 1..n).map(|k| a[k][i] * b[k]).sum::<f64>()) / a[i][i];
    }
    b
}

/// The loft cut rebuilt from the scan. The pocket's outline is read at each of `at` (Section's
/// own tool) and sampled at [`RAYS`] angles θ about its middle (130, 0), as a distance r. The
/// wall is modelled as r(θ, z) = Σ (a_k + b_k z)·φ_k(θ), φ the Fourier terms up to `harmonics`:
/// at each angle a straight line in z (a two-section loft is ruled), smooth round the loop. The
/// a_k, b_k are fitted by least squares over every sample, so each is an average of thousands of
/// noisy ones. The model at z 0 and z −60 gives [`LOOP_POINTS`] points each, a periodic
/// fit-point spline through them, lofted and cut, patterned five times.
fn rebuilt_from(points: &[cad_values::Vec3], triangles: &[[u32; 3]], at: &[f64], harmonics: usize) -> Session {
    let middle = [130.0, 0.0];
    let terms = |th: f64| -> Vec<f64> {
        let mut f = vec![1.0];
        for k in 1..=harmonics {
            f.push((k as f64 * th).det_cos());
            f.push((k as f64 * th).det_sin());
        }
        f
    };
    let zbar = at.iter().sum::<f64>() / at.len() as f64;
    let m = 2 * (2 * harmonics + 1);
    // Each sample's row of the model and its distance; a ray through a gap in the outline gives
    // none.
    let mut rows: Vec<(Vec<f64>, f64)> = Vec::new();
    let mut missed = 0;
    for &z in at {
        let (pieces, count, closed) = pocket_outline(points, triangles, z);
        // Beside the pocket's loop the section gives the scan's folded triangles' own crossings,
        // pieces a triangle or two long: said only where the loop itself is not closed.
        if closed == 0 {
            eprintln!("noisy-loops: at z {z:.3} the section gives {count} pieces round the pocket, none closed");
        }
        for k in 0..RAYS {
            let th = 2.0 * PI * k as f64 / RAYS as f64;
            let Some(q) = ray_exit(&pieces, middle, th) else {
                missed += 1;
                continue;
            };
            let f = terms(th);
            rows.push((f.iter().copied().chain(f.iter().map(|x| x * (z - zbar))).collect(), (q[0] - middle[0]).det_hypot(q[1] - middle[1])));
        }
    }
    let fit = |rows: &[&(Vec<f64>, f64)]| -> Vec<f64> {
        let (mut ata, mut atb) = (vec![vec![0.0; m]; m], vec![0.0; m]);
        for (row, r) in rows {
            for i in 0..m {
                atb[i] += row[i] * r;
                for j in 0..m {
                    ata[i][j] += row[i] * row[j];
                }
            }
        }
        solve_spd(ata, atb)
    };
    let residual = |c: &[f64], (row, r): &(Vec<f64>, f64)| (row.iter().zip(c).map(|(x, y)| x * y).sum::<f64>() - r).abs();
    let all: Vec<&(Vec<f64>, f64)> = rows.iter().collect();
    let first = fit(&all);
    let rms = (rows.iter().map(|s| residual(&first, s).det_powi(2)).sum::<f64>() / rows.len() as f64).sqrt();
    // Samples more than 5 rms off the wall (a folded flap's crossing beyond it) are left out once.
    let kept: Vec<&(Vec<f64>, f64)> = rows.iter().filter(|s| residual(&first, s) <= 5.0 * rms).collect();
    let c = fit(&kept);
    eprintln!(
        "noisy-loops: {} samples ({missed} rays through a gap), rms {rms:.4} mm, {} more than 5 rms off left out",
        rows.len(),
        rows.len() - kept.len()
    );
    let section = |z: f64| -> Vec<[f64; 2]> {
        (0..LOOP_POINTS)
            .map(|k| {
                let th = 2.0 * PI * k as f64 / LOOP_POINTS as f64;
                let f = terms(th);
                let r: f64 = f.iter().enumerate().map(|(i, x)| x * (c[i] + c[i + f.len()] * (z - zbar))).sum();
                [middle[0] + r * th.det_cos(), middle[1] + r * th.det_sin()]
            })
            .collect()
    };
    let (mut s, _) = cone_wheel();
    spline_sketch(&mut s, "Loft top", 0.0, &section(0.0));
    spline_sketch(&mut s, "Loft bottom", -60.0, &section(-60.0));
    run(&mut s, "solid.loft", json!({"sections": [{"sketch": "Loft top"}, {"sketch": "Loft bottom"}], "operation": "cut", "name": "Loft"}));
    run(&mut s, "solid.pattern.circular", json!({"features": ["Loft"], "axis": "Z", "count": 5, "name": "Round"}));
    s
}

/// How far the rebuilt part's surface lies from the true part's, both ways: (true → rebuilt max,
/// rebuilt → true max, share of the true part's surface within 0.2 mm, the same of the rebuilt).
fn both_ways(truth: &Session, rebuilt: &Session) -> (f64, f64, f64, f64) {
    use solidcraft_geom::compare::{CompareOptions, compare, serial};
    let mesh = |s: &Session| s.world_state().unwrap().bodies[0].body.mesh(&crate::kernel::MeshTolerance { chord: 0.005, angle: None }).unwrap();
    let (a, b) = (mesh(truth), mesh(rebuilt));
    let c = compare(&a, &b, &CompareOptions { tolerance: 0.2, spacing: 1.0, max_regions: 0, ..CompareOptions::default() }, &serial);
    let within = |d: &solidcraft_geom::compare::Deviation| 1.0 - d.beyond_area / d.area;
    (c.a_to_b.max, c.b_to_a.max, within(&c.a_to_b), within(&c.b_to_a))
}

/// The wheel route from a scan: the cone wheel with the lofted pocket patterned five times is
/// meshed, degraded as a scanner would (triangles 1 mm, noise 0.03 mm, seed fixed), its pocket
/// read back by Section at 40 heights through the band the plane cuts it all round, the wall
/// fitted as a ruled, smooth model (see [`rebuilt_from`]), and a fresh cone wheel loft-cut with the
/// model's sections at the loft's own heights. The same is done on the exact mesh, so the
/// method's own error is told apart from the noise's. Target: within 0.2 mm both ways, asserted.
/// Measured 2026-12-04: exact mesh 0.095 / 0.081 mm, scan 0.129 / 0.129 mm. Two sections read
/// straight off two heights and carried out were 0.32 mm on the scan (2026-12-03); 14 heights,
/// a line at each angle, 0.248.
#[test]
fn a_lofted_pocket_read_back_off_a_noisy_scan_rebuilds_the_wheel() {
    let (mut truth, _) = cone_wheel();
    lofted_pocket(&mut truth);
    run(&mut truth, "solid.pattern.circular", json!({"features": ["Loft"], "axis": "Z", "count": 5, "name": "Round"}));
    grade(&truth, "noisy-loops: true part");
    let mut met = Vec::new();
    let variants = [(HEIGHTS, HARMONICS)];
    for (what, sigma, edge) in [("exact mesh", 0.0, 0.0), ("scan 1 mm, σ 0.03 mm", 0.03, 1.0)] {
        let (p, t) = scanned(&truth, sigma, edge);
        for &(nh, np) in &variants {
            let rebuilt = rebuilt_from(&p, &t, &heights(nh), np);
            let np = format!("{np} harmonics");
            grade(&rebuilt, &format!("noisy-loops: rebuilt from the {what}"));
            let (ab, ba, wa, wb) = both_ways(&truth, &rebuilt);
            eprintln!(
                "noisy-loops, {what}, {nh} heights, {np}: {} triangles; true → rebuilt max {ab:.3} mm ({:.2} % within 0.2), rebuilt → true max {ba:.3} mm ({:.2} % within 0.2)",
                t.len(),
                100.0 * wa,
                100.0 * wb
            );
            met.push((what, nh, np, ab.max(ba)));
        }
    }
    eprintln!("noisy-loops: worst both ways: {met:?}");
    for (what, _, _, worst) in &met {
        assert!(*worst <= 0.2, "{what}: {worst} mm, the target 0.2 both ways");
    }
}

/// A sculpted spoke's section in the half-plane through Z at `turn` degrees: a closed loop in
/// (r, z) from r 115 (inside the hub, which ends at 125) to r 195 (inside the barrel, 190 to
/// 200), its front face grooved by 8 mm down the spoke's middle and its back ribbed by 6 mm, both
/// fading to nothing at the sector's ends. `mid` is the spoke's own angle.
fn spoke_section(s: &mut Session, name: &str, turn: f64, mid: f64, half: f64) {
    let t = (turn - mid) / half;
    let (groove, rib) = (8.0 * (1.0 - t * t).det_powi(2), 6.0 * (1.0 - t * t).det_powi(2));
    let front = |r: f64| -6.0 - groove - 0.05 * (r - 115.0);
    let back = |r: f64| -30.0 - rib - 0.03 * (r - 115.0);
    let radii = [115.0, 135.0, 155.0, 175.0, 195.0];
    let mut points: Vec<[f64; 2]> = radii.iter().map(|&r| [r, front(r)]).collect();
    points.extend(radii.iter().rev().map(|&r| [r, back(r)]));
    let (c, n) = (turn.to_radians().det_cos(), turn.to_radians().det_sin());
    run(s, "sketch.create", json!({"name": name, "plane": {"origin": [0, 0, 0], "x_dir": [c, n, 0], "y_dir": [0, 0, 1]}}));
    run(s, "sketch.spline.fit_point", json!({"points": points, "periodic": true}));
    run(s, "sketch.finish", json!({}));
}

/// Can a sculpted spoke be lofted round the axis and joined to a turned hub and barrel? The hub
/// (r 30 to 125, z −45 to 0) is turned first; one spoke is a loft through `stations` sections in
/// half-planes through the axis, 60° wide about 36°, joined to the hub and patterned five times;
/// the barrel (r 190 to 200, z −60 to 100) is then turned onto the spokes' outer ends; the lofted
/// windows are cut last. Graded as the rig does at every stage; five spokes add five times one.
fn lofted_spokes(stations: usize, half: f64) -> Result<(), String> {
    let case = format!("lofted-spokes-{stations}-half-{half}");
    let mut s = Session::default();
    run(&mut s, "sketch.create", json!({"name": "Profile", "plane": "XZ"}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": [30.0, 0.0], "p1": [125.0, 45.0]}));
    run(&mut s, "sketch.finish", json!({}));
    revolve(&mut s);
    let hub = grade(&s, &format!("{case}: hub"));
    let names: Vec<String> = (0..stations).map(|k| format!("Spoke {k}")).collect();
    for (k, name) in names.iter().enumerate() {
        spoke_section(&mut s, name, 36.0 - half + 2.0 * half * k as f64 / (stations - 1) as f64, 36.0, half);
    }
    let sections: Vec<Value> = names.iter().map(|n| json!({"sketch": n})).collect();
    run(&mut s, "solid.loft", json!({"sections": sections, "operation": "join", "targets": ["Wheel"], "name": "Spoke"}));
    let one = grade(&s, &format!("{case}: one spoke"));
    run(&mut s, "solid.pattern.circular", json!({"features": ["Spoke"], "axis": "Z", "count": 5, "name": "Spokes"}));
    let five = grade(&s, &format!("{case}: five spokes"));
    let (a1, a5) = (one.volume - hub.volume, five.volume - hub.volume);
    eprintln!("{case}: one spoke adds {a1:.3} mm³, five {a5:.3} ({:.6}×)", a5 / a1);
    assert!(a1 > 0.0, "{case}: the spoke added nothing");
    assert_rel(&format!("{case}: five spokes add"), a5, 5.0 * a1, "5 × one spoke");
    run(&mut s, "sketch.create", json!({"name": "Barrel", "plane": "XZ"}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": [190.0, -100.0], "p1": [200.0, 60.0]}));
    run(&mut s, "sketch.finish", json!({}));
    run(
        &mut s,
        "solid.revolve",
        json!({"sketch": "Barrel", "axis": {"origin": [0, 0, 0], "dir": [0, 0, 1]}, "operation": "join", "targets": ["Wheel"], "name": "Barrel Turn"}),
    );
    let whole = grade(&s, &format!("{case}: barrel on"));
    let barrel = PI * (200f64.det_powi(2) - 190f64.det_powi(2)) * 160.0;
    eprintln!("{case}: the barrel adds {:.3} of its {barrel:.3} mm³; smlib {}", whole.volume - five.volume, whole.smlib);
    assert!(whole.volume > five.volume && whole.volume < five.volume + barrel, "{case}: the barrel did not join the spokes' ends");
    spline_sketch(&mut s, "Loft top", 0.0, &LOFT_TOP);
    spline_sketch(&mut s, "Loft bottom", -60.0, &LOFT_BOTTOM);
    s.execute("solid.loft", &json!({"sections": [{"sketch": "Loft top"}, {"sketch": "Loft bottom"}], "operation": "cut", "name": "Loft"}))
        .map_err(|e| format!("{case}: window cut: {}", e.to_string().chars().take(900).collect::<String>()))?;
    let cut1 = grade(&s, &format!("{case}: one window"));
    run(&mut s, "solid.pattern.circular", json!({"features": ["Loft"], "axis": "Z", "count": 5, "name": "Round"}));
    let cut5 = grade(&s, &format!("{case}: five windows"));
    let (r1, r5) = (whole.volume - cut1.volume, whole.volume - cut5.volume);
    eprintln!("{case}: one window removes {r1:.3} mm³, five {r5:.3} ({:.6}×); smlib {}", r5 / r1, cut5.smlib);
    assert_rel(&format!("{case}: five windows remove"), r5, 5.0 * r1, "5 × one window");
    Ok(())
}

/// A sculpted spoke's section square to its run (along world X) at `station`: a closed loop in
/// (across, z), 132 wide growing to 149, 34 thick, its front grooved 8 mm down the middle, and
/// held inside radius 197 so that its outer stations end inside the barrel's wall (190 to 200).
fn run_section(s: &mut Session, name: &str, station: f64, points: usize) {
    let wide = (66.0 + 0.1 * (station - 108.0)).min((197f64.det_powi(2) - station * station).sqrt());
    let loop_: Vec<[f64; 2]> = (0..points)
        .map(|k| {
            let a = 2.0 * PI * k as f64 / points as f64;
            let (x, up) = (wide * a.det_cos(), a.det_sin());
            let groove = if up > 0.0 { 8.0 * up * (1.0 - (x / wide).det_powi(2)).det_powi(2) } else { 0.0 };
            [x, -23.0 - 0.04 * (station - 108.0) + 17.0 * up.signum() * up.abs().sqrt() - groove]
        })
        .collect();
    run(s, "sketch.create", json!({"name": name, "plane": {"origin": [station, 0, 0], "x_dir": [0, 1, 0], "y_dir": [0, 0, 1]}}));
    run(s, "sketch.spline.fit_point", json!({"points": loop_, "periodic": true}));
    run(s, "sketch.finish", json!({}));
}

/// The same wheel with each spoke a loft along its own run: `stations` sections in parallel
/// planes from 108 (inside the hub but for its corners) to 193 (inside the barrel's wall). The
/// spokes' own sides are the windows' walls, so no window is cut.
fn spokes_along_their_run(stations: usize, points: usize) -> Result<(), String> {
    let case = format!("spokes-along-run-{stations}-sections-{points}-points");
    let mut s = Session::default();
    run(&mut s, "sketch.create", json!({"name": "Profile", "plane": "XZ"}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": [30.0, 0.0], "p1": [125.0, 45.0]}));
    run(&mut s, "sketch.finish", json!({}));
    revolve(&mut s);
    let hub = grade(&s, &format!("{case}: hub"));
    let names: Vec<String> = (0..stations).map(|k| format!("Spoke {k}")).collect();
    for (k, name) in names.iter().enumerate() {
        run_section(&mut s, name, 108.0 + 85.0 * k as f64 / (stations - 1) as f64, points);
    }
    let sections: Vec<Value> = names.iter().map(|n| json!({"sketch": n})).collect();
    run(&mut s, "solid.loft", json!({"sections": sections, "operation": "join", "targets": ["Wheel"], "name": "Spoke"}));
    let one = grade(&s, &format!("{case}: one spoke"));
    run(&mut s, "solid.pattern.circular", json!({"features": ["Spoke"], "axis": "Z", "count": 5, "name": "Spokes"}));
    let five = grade(&s, &format!("{case}: five spokes"));
    let (a1, a5) = (one.volume - hub.volume, five.volume - hub.volume);
    eprintln!("{case}: one spoke adds {a1:.3} mm³, five {a5:.3} ({:.6}×)", a5 / a1);
    assert_rel(&format!("{case}: five spokes add"), a5, 5.0 * a1, "5 × one spoke");
    run(&mut s, "sketch.create", json!({"name": "Barrel", "plane": "XZ"}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": [190.0, -100.0], "p1": [200.0, 60.0]}));
    run(&mut s, "sketch.finish", json!({}));
    run(
        &mut s,
        "solid.revolve",
        json!({"sketch": "Barrel", "axis": {"origin": [0, 0, 0], "dir": [0, 0, 1]}, "operation": "join", "targets": ["Wheel"], "name": "Barrel Turn"}),
    );
    let whole = grade(&s, &format!("{case}: barrel on"));
    let barrel = PI * (200f64.det_powi(2) - 190f64.det_powi(2)) * 160.0;
    eprintln!("{case}: the barrel adds {:.3} of its {barrel:.3} mm³; smlib {}", whole.volume - five.volume, whole.smlib);
    assert!(whole.volume > five.volume && whole.volume < five.volume + barrel, "{case}: the barrel did not join the spokes' ends");
    Ok(())
}

/// A measurement, not yet a case: which ways of lofting a sculpted spoke the kernel takes.
/// Measured 2026-12-07. Round the axis (sections in half-planes through it): 5 and 9 sections
/// join the hub, pattern exactly five times and take the barrel; 11, 12 and 13 sections are
/// refused by the loft (SMLib status 1001); a lofted window cut that touches the lofted spokes is
/// refused by SMLib's check (near kinks, tangent sectors), and passes only clear of them. Along
/// the run (parallel planes, the spoke's sides the windows' walls, no window cut): 5, 12, 13 and
/// 18 sections of 12, 24 and 48 points all pass; 9 sections leave a body SMLib measures at no
/// volume.
#[test]
#[ignore = "a measurement: prints what the kernel refuses, and fails while anything is refused"]
fn sculpted_spokes_lofted_round_the_axis_join_a_turned_hub_and_barrel() {
    let mut refused = Vec::new();
    for half in [30.0, 18.0] {
        for stations in [9, 11, 12] {
            let ran = std::panic::catch_unwind(|| lofted_spokes(stations, half)).unwrap_or_else(|p| {
                Err(format!(
                    "{stations} sections, half {half}: {}",
                    p.downcast_ref::<String>().cloned().unwrap_or_default().chars().take(900).collect::<String>()
                ))
            });
            if let Err(e) = ran {
                eprintln!("REFUSED {}", e.replace('\n', " / "));
                refused.push(e);
            }
        }
    }
    for stations in [5, 9, 12, 13, 18] {
        for points in [12, 24, 48] {
            let ran = std::panic::catch_unwind(|| spokes_along_their_run(stations, points)).unwrap_or_else(|p| {
                Err(format!(
                    "along run, {stations} sections, {points} points: {}",
                    p.downcast_ref::<String>().cloned().unwrap_or_default().chars().take(600).collect::<String>()
                ))
            });
            if let Err(e) = ran {
                eprintln!("REFUSED {}", e.replace('\n', " / "));
                refused.push(e);
            }
        }
    }
    assert!(refused.is_empty(), "{} refused", refused.len());
}

/// Where the nine-section spoke goes wrong: the loft alone as its own body (its volume as SMLib
/// measures it, and its validity), for 6 to 11 sections and for nine with the last station moved.
/// Measured 2026-12-07: the loft alone fails (a body of no volume that SMLib's check still calls
/// valid) whenever a section lands at 180.9 to 183.6, where the test spoke is widest, with the next
/// at 193, where it is half as wide: the skin overshoots across the one span. One more section
/// inside the narrowing cures every failing case. So: sections go where the loop changes, never
/// evenly, and a loft's volume is measured before it is used.
#[test]
#[ignore = "a measurement: prints each loft's volume and validity"]
fn the_spoke_loft_alone_by_section_count() {
    let even = |n: usize, last: f64| -> Vec<f64> { (0..n).map(|k| 108.0 + (last - 108.0) * k as f64 / (n - 1) as f64).collect() };
    let with = |mut at: Vec<f64>, more: &[f64]| {
        at.extend_from_slice(more);
        at.sort_by(f64::total_cmp);
        at
    };
    let mut cases: Vec<Vec<f64>> = [6, 7, 8, 9, 10, 11].iter().map(|&n| even(n, 193.0)).collect();
    cases.extend([even(9, 192.0), even(9, 190.0), even(9, 185.0)]);
    // The narrowing into the barrel's wall sampled more closely, and left out altogether.
    cases.extend([
        with(even(9, 193.0), &[187.7]),
        with(even(9, 193.0), &[186.0, 189.5]),
        with(even(8, 182.4), &[186.0, 189.5, 193.0]),
        even(8, 182.4),
    ]);
    cases.extend([with(even(8, 193.0), &[187.0]), with(even(10, 193.0), &[188.3])]);
    for at in cases {
        let (stations, last) = (at.len(), at[at.len() - 1]);
        let mut s = Session::default();
        let names: Vec<String> = (0..stations).map(|k| format!("Spoke {k}")).collect();
        for (name, &station) in names.iter().zip(&at) {
            run_section(&mut s, name, station, 24);
        }
        let sections: Vec<Value> = names.iter().map(|n| json!({"sketch": n})).collect();
        let said = match s.execute("solid.loft", &json!({"sections": sections, "name": "Spoke"})) {
            Err(e) => format!("loft refused: {}", e.to_string().chars().take(200).collect::<String>()),
            Ok(_) => {
                let world = s.world_state().unwrap();
                let b = &world.bodies[0];
                let v = validity(&b.body);
                let smlib = match &v.smlib {
                    Some(SmlibCheck::Valid) => "ok".to_string(),
                    Some(SmlibCheck::Invalid(e)) => format!("INVALID {}", e.to_string().chars().take(200).collect::<String>()),
                    _ => "no verdict".to_string(),
                };
                match measure(&b.body) {
                    Ok(m) => format!("volume {:.1}, shells {}, record {}, smlib {smlib}", m.volume, m.shells, v.record.is_ok()),
                    Err(e) => format!("measure: {e}; record {}, smlib {smlib}", v.record.is_ok()),
                }
            }
        };
        eprintln!(
            "ALONE {stations} sections to {last}: stations {:?}: {}",
            at.iter().map(|a| (a * 10.0).round() / 10.0).collect::<Vec<_>>(),
            said.replace('\n', " / ")
        );
    }
}
