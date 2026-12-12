//! [`sheet_from_trimmed_surface`]: a trimmed face from loops in its surface's own (u, v).
//!
//! Read first (`solidcore-step`'s `Assembly::add_face_with_pcurves`, its doc comment): a given
//! pcurve is kept on a use without a closed form; it is not used on a face whose surface has a
//! NURBS form of its own in the record (cylinder, cone, sphere, torus, revolution), on an edge on
//! a conic, on a bound the assembly joins, splits or turns, or on a surface it re-parametrises (a
//! closed patch whose seam it moves). A B-spline or NURBS surface has no NURBS form of its own;
//! the edges here are B-splines; one face, its bounds closed chains the assembly has no reason to
//! join or split; neither surface below is closed. So the loops given are the pcurves kept: the
//! sphere cap's test checks it, the record's pcurves equal to the loops given.
//!
//! Expected numbers: the plane patch's area is πr² (closed form). The sphere cap's is the loops'
//! region on the exact sphere, R² ∬ cos θ dφ dθ = R² |∮ sin θ dφ| (Green, P = −sin θ), integrated
//! numerically along the loops by the trapezoid rule; the rule's own error is estimated from N
//! and 2N points.
//!
//! The bound: the kernel measures a sheet's area on its 3D edges, not on the pcurves (found
//! here: on the plane patch the area's error falls with the fit, 1.1e-5 relative at 1e-4 mm,
//! 4.3e-8 at 1e-6, 1.7e-10 at 1e-8). The region the edges bound differs from the pcurves' by at
//! most the edges' gap times their length, so the bound stated is the record's tolerance (the
//! gap measured) times the loops' length, plus the integral's own error.
//!
//! The record's tolerance is 2.001 times the gap the entry measures, as this kernel's check needs
//! (it holds an edge within half its record tolerance of its face): the bounds below, the
//! record's tolerance times the loops' length, are twice as loose as the gap alone would give.
//! The gap itself was checked against 20,000 points an edge: the same to five digits.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cad_geom::det::DetMath as _;
use std::f64::consts::PI;

use solidcore_record::brep::{Curve2, Surface};

use super::sheet_from_trimmed_surface;
use crate::{SmlibCheck, measure, validity};

/// The plane z = 0 over [−10, 10]², as a bilinear B-spline: (u, v) ∈ [0, 1]² ↦ (−10 + 20u, −10 + 20v, 0).
fn plane_patch() -> Surface {
    Surface::Spline {
        u_knots: vec![0.0, 0.0, 1.0, 1.0],
        v_knots: vec![0.0, 0.0, 1.0, 1.0],
        points: vec![vec![[-10.0, -10.0, 0.0], [-10.0, 10.0, 0.0]], vec![[10.0, -10.0, 0.0], [10.0, 10.0, 0.0]]],
    }
}

/// A circle in (u, v), exact: nine rational quadratic points, counter-clockwise when `ccw`.
fn uv_circle(c: [f64; 2], r: f64, ccw: bool) -> Curve2 {
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let s = if ccw { 1.0 } else { -1.0 };
    let dirs = [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [-1.0, 1.0], [-1.0, 0.0], [-1.0, -1.0], [0.0, -1.0], [1.0, -1.0], [1.0, 0.0]];
    let homogeneous = dirs
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let wt = if i % 2 == 1 { w } else { 1.0 };
            let p = [c[0] + r * d[0], c[1] + s * r * d[1]];
            [p[0] * wt, p[1] * wt, wt]
        })
        .collect();
    Curve2::RationalSpline { knots: vec![0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0], homogeneous }
}

/// A closed polyline in (u, v) as a degree-1 B-spline (its first point repeated at the end).
fn uv_polyline(points: &[[f64; 2]]) -> Curve2 {
    let n = points.len();
    let mut knots = vec![0.0];
    knots.extend((0..n).map(|i| i as f64));
    knots.push((n - 1) as f64);
    Curve2::Spline { knots, points: points.to_vec() }
}

fn refusal(loops: &[Vec<Curve2>]) -> String {
    match sheet_from_trimmed_surface(&plane_patch(), loops, 1e-4) {
        Ok(_) => panic!("built; a refusal was expected"),
        Err(e) => e.to_string(),
    }
}

/// The plane patch trimmed by a circle of radius 0.3 in (u, v), 6 mm on the plane: area π·6²,
/// within the record's tolerance times the circle's length 2π·6, at two fits.
#[test]
fn a_plane_patch_trimmed_by_a_circle_in_uv_has_the_circles_area() {
    for tolerance in [1e-4, 1e-6] {
        let body = sheet_from_trimmed_surface(&plane_patch(), &[vec![uv_circle([0.5, 0.5], 0.3, true)]], tolerance).unwrap();
        let gap = crate::brep_record(&body).unwrap().tolerance;
        let m = measure(&body).unwrap();
        let want = PI * 36.0;
        let bound = gap * 2.0 * PI * 6.0;
        eprintln!(
            "plane circle, fit {tolerance:e}: area {:.9} mm², πr² {want:.9}, off {:.3e}, bound {bound:.3e} (gap {gap:.3e})",
            m.area,
            (m.area - want).abs()
        );
        assert!(gap <= tolerance, "gap {gap} over the tolerance asked {tolerance}");
        assert!((m.area - want).abs() <= bound, "area {} against πr² {want}, bound {bound}", m.area);
        let v = validity(&body);
        assert!(v.record.is_ok(), "record: {:?}", v.record);
        assert!(!matches!(v.smlib, Some(SmlibCheck::Invalid(_))), "SMLib: {:?}", v.smlib);
    }
}

/// The outer loop given clockwise is turned over, and builds the same sheet.
#[test]
fn an_outer_loop_given_clockwise_is_turned_over() {
    let given = |ccw| sheet_from_trimmed_surface(&plane_patch(), &[vec![uv_circle([0.5, 0.5], 0.3, ccw)]], 1e-4).unwrap();
    let (turned, right) = (given(false), given(true));
    assert_eq!(measure(&turned).unwrap().area.to_bits(), measure(&right).unwrap().area.to_bits());
}

// The sphere cap.

const R: f64 = 50.0;
/// Longitude and latitude spans of the patch (radians).
const LON: [f64; 2] = [-PI / 3.0, PI / 3.0];
const LAT: [f64; 2] = [-PI / 6.0, PI / 3.0];

/// A rational quadratic arc's three points and weights, angle a0 to a1 (under 180°), on the
/// unit circle.
fn arc(a0: f64, a1: f64) -> [([f64; 2], f64); 3] {
    let half = 0.5 * (a1 - a0);
    let m = 0.5 * (a0 + a1);
    [
        ((a0.det_cos(), a0.det_sin()), 1.0),
        ((m.det_cos() / half.det_cos(), m.det_sin() / half.det_cos()), half.det_cos()),
        ((a1.det_cos(), a1.det_sin()), 1.0),
    ]
    .map(|((x, y), w)| ([x, y], w))
}

/// The patch of the sphere of radius [`R`] about the origin between longitudes [`LON`] and
/// latitudes [`LAT`], exactly, as a biquadratic NURBS surface (a revolved arc: the longitude arc's
/// points scaled by the latitude arc's radii, weights multiplied). u runs along longitude, v
/// along latitude, both on [0, 1]; neither way is closed.
fn sphere_patch() -> Surface {
    let lon = arc(LON[0], LON[1]);
    let lat = arc(LAT[0], LAT[1]);
    let homogeneous = lon
        .iter()
        .map(|(q, wq)| {
            lat.iter()
                .map(|(p, wp)| {
                    let w = wq * wp;
                    let (r, z) = (R * p[0], R * p[1]);
                    [q[0] * r * w, q[1] * r * w, z * w, w]
                })
                .collect()
        })
        .collect();
    Surface::RationalSpline { u_knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], v_knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], homogeneous }
}

/// A wavy closed loop about (0.5, 0.5): a closed uniform cubic B-spline whose 24 control points
/// lie at radius 0.3 + 0.04 sin 5α (α their angle), counter-clockwise, unclamped (its knots
/// 0, 1, …, 30, its interval [3, 27]).
fn wavy_loop_unclamped() -> Curve2 {
    let n = 24;
    let ctrl: Vec<[f64; 2]> = (0..n)
        .map(|k| {
            let a = 2.0 * PI * k as f64 / n as f64;
            let r = 0.3 + 0.04 * (5.0 * a).det_sin();
            [0.5 + r * a.det_cos(), 0.5 + r * a.det_sin()]
        })
        .collect();
    let points: Vec<[f64; 2]> = (0..n + 3).map(|k| ctrl[k % n]).collect();
    let knots: Vec<f64> = (0..points.len() + 4).map(|k| k as f64).collect();
    Curve2::Spline { knots, points }
}

/// [`wavy_loop_unclamped`] clamped by knot insertion: the same curve on the same interval.
/// Unclamped and clamped are both tested: the sphere cap's main test takes the clamped form.
fn wavy_loop() -> Curve2 {
    clamp(&wavy_loop_unclamped())
}

/// The hole: a circle of radius 0.08 about (0.55, 0.5), clockwise (inside the wavy loop, whose
/// control points never come nearer (0.5, 0.5) than 0.26).
fn round_hole() -> Curve2 {
    uv_circle([0.55, 0.5], 0.08, false)
}

/// The length of `c` on the sphere, by chords through `n` points.
fn length_on_sphere(c: &Curve2, n: usize) -> f64 {
    let [a, b] = c.interval().unwrap();
    let uv: Vec<[f64; 2]> = (0..=n).map(|i| solidcore_ops::pcurve::eval(c, a + (b - a) * i as f64 / n as f64).unwrap()).collect();
    let pts = solidcore_ops::pcurve::surface_points(&sphere_patch(), &uv).unwrap();
    pts.windows(2).map(|w| ((w[1][0] - w[0][0]).det_powi(2) + (w[1][1] - w[0][1]).det_powi(2) + (w[1][2] - w[0][2]).det_powi(2)).sqrt()).sum()
}

/// R² |∮ sin θ dφ| along `c`, by the trapezoid rule on `n` points, θ and φ read off the point
/// of the exact sphere the patch gives at each (u, v).
fn sphere_area_inside(c: &Curve2, n: usize) -> f64 {
    let [a, b] = c.interval().unwrap();
    let uv: Vec<[f64; 2]> = (0..=n).map(|i| solidcore_ops::pcurve::eval(c, a + (b - a) * i as f64 / n as f64).unwrap()).collect();
    let pts = solidcore_ops::pcurve::surface_points(&sphere_patch(), &uv).unwrap();
    let ang: Vec<(f64, f64)> = pts.iter().map(|p| (p[1].det_atan2(p[0]), (p[2] / R).clamp(-1.0, 1.0).det_asin())).collect();
    let s: f64 = ang.windows(2).map(|w| 0.5 * (w[0].1.det_sin() + w[1].1.det_sin()) * (w[1].0 - w[0].0)).sum();
    R * R * s.abs()
}

#[test]
fn a_sphere_cap_trimmed_by_a_wavy_loop_and_a_round_hole_in_uv_has_its_regions_area() {
    let surface = sphere_patch();
    // The patch is the sphere: its points are R from the centre.
    let probe: Vec<[f64; 2]> = (0..=10).flat_map(|i| (0..=10).map(move |j| [i as f64 / 10.0, j as f64 / 10.0])).collect();
    for p in solidcore_ops::pcurve::surface_points(&surface, &probe).unwrap() {
        assert!(((p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt() - R).abs() < 1e-9 * R);
    }
    let loops = vec![vec![wavy_loop()], vec![round_hole()]];
    let tolerance = 1e-3;
    let body = sheet_from_trimmed_surface(&surface, &loops, tolerance).unwrap();
    let record = crate::brep_record(&body).unwrap();
    eprintln!(
        "sphere cap: {} face, {} edges, {} vertices; record tolerance {:.3e} mm (asked {tolerance}); edge tolerances {:?}",
        record.faces.len(),
        record.edges.len(),
        record.vertices.len(),
        record.tolerance,
        record.edges.iter().map(|e| e.tolerance).collect::<Vec<_>>()
    );
    let v = validity(&body);
    assert!(v.record.is_ok(), "record: {:?}", v.record);
    match &v.smlib {
        Some(SmlibCheck::Invalid(e)) => panic!("SMLib: {e}"),
        other => eprintln!("sphere cap: SMLib {other:?}"),
    }
    let mesh = body.mesh(&crate::MeshTolerance::chord(0.01)).unwrap();
    assert!(!mesh.triangles.is_empty());
    eprintln!("sphere cap: meshed, {} triangles", mesh.triangles.len());
    // The region on the exact sphere.
    let (n1, n2) = (4000, 8000);
    let (o1, o2) = (sphere_area_inside(&wavy_loop(), n1), sphere_area_inside(&wavy_loop(), n2));
    let (h1, h2) = (sphere_area_inside(&round_hole(), n1), sphere_area_inside(&round_hole(), n2));
    let (a1, a2) = (o1 - h1, o2 - h2);
    let rule_error = (a2 - a1).abs();
    let length = length_on_sphere(&wavy_loop(), n2) + length_on_sphere(&round_hole(), n2);
    let bound = record.tolerance * length + rule_error;
    let got = measure(&body).unwrap().area;
    eprintln!(
        "sphere cap: area {got:.6} mm², by the loops on the sphere {a2:.6}, off {:.3e}; bound {bound:.3e} = gap {:.3e} × length {length:.3} + rule {rule_error:.2e}",
        (got - a2).abs(),
        record.tolerance
    );
    assert!(record.tolerance <= tolerance, "gap {} over the tolerance asked", record.tolerance);
    assert!((got - a2).abs() <= bound, "area {got} against {a2}, bound {bound}");
}

/// An unclamped loop (the wavy loop on its own knots, interval [3, 27]) is the same sheet as
/// its clamped form: it meshes, and its area is the clamped one's. Before the fix in
/// `solidcore/src/nurbs/knots.rs` (the basis at a domain's end taken as a lone 1, true on clamped
/// knots only) the mesher refused it: "its pcurve is 7.165999006162912 mm off the edge at t = 3".
#[test]
fn an_unclamped_loop_meshes_and_is_the_same_sheet_as_its_clamped_form() {
    let make = |outer: Curve2| sheet_from_trimmed_surface(&sphere_patch(), &[vec![outer], vec![round_hole()]], 1e-3).unwrap();
    let (free, clamped) = (make(wavy_loop_unclamped()), make(wavy_loop()));
    let v = validity(&free);
    assert!(v.record.is_ok(), "record: {:?}", v.record);
    assert!(!matches!(v.smlib, Some(SmlibCheck::Invalid(_))), "SMLib: {:?}", v.smlib);
    let mesh = free.mesh(&crate::MeshTolerance::chord(0.01)).unwrap();
    let (a, b) = (measure(&free).unwrap().area, measure(&clamped).unwrap().area);
    eprintln!("unclamped loop: {} triangles, area {a:.9} against the clamped form's {b:.9}", mesh.triangles.len());
    assert!((a - b).abs() <= 1e-9 * b, "{a} against {b}");
}

/// The record keeps the loops given as the face's pcurves.
#[test]
fn the_loops_given_are_the_pcurves_kept() {
    let loops = vec![vec![wavy_loop()], vec![round_hole()]];
    let body = sheet_from_trimmed_surface(&sphere_patch(), &loops, 1e-3).unwrap();
    let record = crate::brep_record(&body).unwrap();
    let kept: Vec<String> = record
        .faces
        .iter()
        .flat_map(|f| f.loops.iter())
        .flat_map(|l| match l {
            solidcore_record::brep::Loop::Edges { edges } => edges.iter().map(|e| format!("{:?}", e.pcurve)).collect(),
            solidcore_record::brep::Loop::Vertex { .. } => Vec::new(),
        })
        .collect();
    for c in [wavy_loop(), round_hole()] {
        assert!(kept.contains(&format!("{c:?}")), "{c:?} is not among the record's pcurves");
    }
}

#[test]
fn a_loop_that_crosses_itself_is_refused() {
    let eight = uv_polyline(&[[0.2, 0.2], [0.8, 0.8], [0.8, 0.2], [0.2, 0.8], [0.2, 0.2]]);
    let e = refusal(&[vec![eight]]);
    assert!(e.contains("the outer loop crosses itself"), "{e}");
}

#[test]
fn two_loops_that_cross_are_refused() {
    let outer = uv_polyline(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]);
    let e = refusal(&[vec![outer], vec![uv_circle([0.4, 0.5], 0.1, false)], vec![uv_circle([0.5, 0.5], 0.1, false)]]);
    assert!(e.contains("hole 1 and hole 2 cross"), "{e}");
}

#[test]
fn a_hole_outside_the_outer_loop_is_refused() {
    let outer = uv_polyline(&[[0.1, 0.1], [0.5, 0.1], [0.5, 0.5], [0.1, 0.5], [0.1, 0.1]]);
    let e = refusal(&[vec![outer], vec![uv_circle([0.75, 0.75], 0.1, false)]]);
    assert!(e.contains("hole 1 is not inside the outer loop"), "{e}");
}

#[test]
fn a_loop_off_the_surfaces_domain_is_refused() {
    let outer = uv_polyline(&[[0.1, 0.1], [1.2, 0.1], [0.9, 0.9], [0.1, 0.9], [0.1, 0.1]]);
    let e = refusal(&[vec![outer]]);
    assert!(e.contains("the outer loop leaves the surface's domain"), "{e}");
}

#[test]
fn a_loop_enclosing_no_area_is_refused_as_its_winding_cannot_be_put_right() {
    let flat = uv_polyline(&[[0.2, 0.2], [0.8, 0.8], [0.2, 0.2]]);
    let e = refusal(&[vec![flat]]);
    assert!(e.contains("the outer loop encloses no area, so its winding cannot be put right"), "{e}");
}

/// Saved and opened (the native body bytes a design keeps), the sheet's record is the same,
/// number for number.
#[test]
fn a_trimmed_sheet_saved_and_opened_is_the_same_number_for_number() {
    let loops = vec![vec![wavy_loop()], vec![round_hole()]];
    let body = sheet_from_trimmed_surface(&sphere_patch(), &loops, 1e-3).unwrap();
    let bytes = crate::encode_native_body(&body).unwrap();
    let back = crate::decode_native_body(&bytes).unwrap();
    let (a, b) = (crate::brep_record(&body).unwrap(), crate::brep_record(&back).unwrap());
    assert_eq!(serde_json::to_string(&a).unwrap(), serde_json::to_string(&b).unwrap());
    assert_eq!(measure(&body).unwrap().area.to_bits(), measure(&back).unwrap().area.to_bits());
}

/// `c` (a non-rational B-spline) with knots inserted (Boehm) until its first and last active
/// knots have multiplicity degree + 1, the parts outside dropped: the same curve on the same
/// interval, clamped.
fn clamp(c: &Curve2) -> Curve2 {
    let Curve2::Spline { knots, points } = c else { panic!("non-rational only") };
    let (mut k, mut p) = (knots.clone(), points.clone());
    let deg = k.len() - p.len() - 1;
    let [a, b] = c.interval().unwrap();
    for t in [a, b] {
        loop {
            let mult = k.iter().filter(|&&x| x == t).count();
            if mult > deg {
                break;
            }
            // Insert t once (Boehm, t already `mult` times a knot): s is t's span, its last occurrence.
            let s = k.iter().rposition(|&x| x <= t).unwrap();
            let m = mult;
            let mut q = Vec::with_capacity(p.len() + 1);
            for i in 0..=p.len() {
                if i + deg <= s {
                    q.push(p[i]);
                } else if i + m > s {
                    q.push(p[i - 1]);
                } else {
                    let al = (t - k[i]) / (k[i + deg] - k[i]);
                    q.push([(1.0 - al) * p[i - 1][0] + al * p[i][0], (1.0 - al) * p[i - 1][1] + al * p[i][1]]);
                }
            }
            k.insert(s + 1, t);
            p = q;
        }
    }
    // Drop what lies outside [a, b]: keep knots from the first a to the last b.
    let first = k.iter().position(|&x| x == a).unwrap();
    let last = k.iter().rposition(|&x| x == b).unwrap();
    let knots: Vec<f64> = k[first..=last].to_vec();
    let points: Vec<[f64; 2]> = p[first..first + knots.len() - deg - 1].to_vec();
    Curve2::Spline { knots, points }
}

/// A loop of more control points than a body's curve holds (4,096) is refused, naming the loop:
/// built, the sheet could not be read back from a saved design.
#[test]
fn a_loop_of_more_control_points_than_a_body_holds_is_refused() {
    let n = 5000;
    let ring: Vec<[f64; 2]> =
        (0..=n).map(|k| 2.0 * PI * f64::from(k % n) / f64::from(n)).map(|a| [0.5 + 0.3 * a.det_cos(), 0.5 + 0.3 * a.det_sin()]).collect();
    let e = refusal(&[vec![uv_polyline(&ring)]]);
    assert!(e.contains("the outer loop: piece 1 has 5001 control points, more than the 4096 a body's curve holds"), "{e}");
}

/// The record's tolerance is 2.001 times the gap measured, never more than the tolerance asked,
/// and SMLib's check passes at every fit: it holds an edge within half its record tolerance of
/// its face, and a record that carried the gap itself failed it ("Bad Gap: Edge/Surface gap
/// across Edgeuse larger than tol"). The gap is measured again here, on 2,000 points an edge.
#[test]
fn the_records_tolerance_is_twice_the_gap_measured_and_the_kernels_check_passes() {
    for asked in [0.5, 0.1, 0.03, 0.01, 0.001] {
        let body = sheet_from_trimmed_surface(&sphere_patch(), &[vec![wavy_loop()], vec![round_hole()]], asked).unwrap();
        let r = crate::brep_record(&body).unwrap();
        let mut gap: f64 = 0.0;
        for l in &r.faces[0].loops {
            let solidcore_record::brep::Loop::Edges { edges } = l else { continue };
            for u in edges {
                let e = &r.edges[u.edge as usize];
                let ev = solidcore_ops::pcurve::EdgePointEval::new(&e.curve).unwrap();
                let ts: Vec<f64> = (0..=2000).map(|k| e.interval[0] + (e.interval[1] - e.interval[0]) * f64::from(k) / 2000.0).collect();
                let uv: Vec<[f64; 2]> = ts.iter().map(|&t| solidcore_ops::pcurve::eval(&u.pcurve, t).unwrap()).collect();
                let on = solidcore_ops::pcurve::surface_points(&sphere_patch(), &uv).unwrap();
                for (t, q) in ts.iter().zip(&on) {
                    let p = ev.point(*t).unwrap();
                    gap = gap.max(((p[0] - q[0]).det_powi(2) + (p[1] - q[1]).det_powi(2) + (p[2] - q[2]).det_powi(2)).sqrt());
                }
            }
        }
        eprintln!("asked {asked}: record tolerance {:.3e}, gap measured again {gap:.3e}, ratio {:.4}", r.tolerance, r.tolerance / gap);
        assert!(r.tolerance <= asked, "{} over {asked}", r.tolerance);
        // No more than half the record's tolerance (the kernel's check), and the entry's own
        // measure (the record's over 2.001) is this one within a thousandth.
        assert!(gap <= r.tolerance / 2.0 && (gap - r.tolerance / 2.001).abs() <= 1e-3 * gap, "gap {gap}, record {}", r.tolerance);
        assert!(matches!(validity(&body).smlib, Some(SmlibCheck::Valid)), "{:?}", validity(&body).smlib);
    }
}
