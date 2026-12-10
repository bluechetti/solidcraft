//! A trimmed face from loops given in its surface's own (u, v): the route a fitted scan surface
//! takes to its trim without going through 3D (SCAN-PLAN, "Wheel route and (u, v) trims", Q2).
//!
//! Each loop is a closed chain of 2D B-splines in the surface's (u, v), the first the outer
//! bound and the rest holes. They are checked in (u, v), on a polyline through each piece's
//! points (at least 64 to a knot span): a loop must not cross itself, two loops must not cross,
//! every hole must lie inside the outer loop (and not inside another hole), and every loop must
//! stay in the surface's domain. A loop whose winding is the wrong way round (the outer one must
//! run counter-clockwise in (u, v), seen from the natural normal ∂S/∂u × ∂S/∂v, the holes
//! clockwise) is turned over; one that encloses no area cannot be, and is refused. Each refusal
//! names the loop.
//!
//! Each piece becomes an edge whose 3D curve is the surface along the piece, S(c(t)), on the
//! piece's own parameter t: a cubic Hermite spline through S(c(t)) and its derivative at
//! breakpoints (the piece's knots, then halves of any span that is not yet within `tolerance`),
//! a Bézier span each, each within half of `tolerance`. The gap between the edge and S(c(t)) is
//! measured on 32 points inside every span and at the peak found between them; the body's tolerance is [`RECORD_OVER_GAP`] times the
//! largest (a record tolerance in this kernel is twice the gap it covers), so never more than
//! `tolerance`. The piece itself is the use's
//! pcurve, so the face's trim is the (u, v) loop as given, and the body is built through
//! [`crate::exact::assemble`] (solidcore's assembly stage), with no STEP on the way.
//!
//! `Assembly::add_face_with_pcurves` (solidcore-step) takes a given pcurve on a face whose surface
//! has no NURBS form of its own (a B-spline or NURBS surface has none), on an edge that is not a
//! conic, on a bound it does not join, split or turn, on a surface it does not re-parametrise (a
//! closed patch whose seam it moves). A plain B-spline surface with B-spline edges and one face
//! meets all of these, so the loops given are the pcurves the record keeps.

use cad_geom::det::DetMath as _;
use solidcore_record::brep::{Curve, Curve2, Surface};
use solidcraft_kernel_api::{ExactBody, ExactBound, ExactEdge, ExactExported, ExactFace, ExactKind, ExactUse};

use crate::body::Body;
use crate::{KernelError, Result};

/// Points sampled per knot span of a piece for the checks in (u, v), at least.
const CHECK_PER_SPAN: usize = 64;
/// Points inside each span of a 3D edge at which its gap to the surface is measured.
const GAP_SAMPLES: usize = 32;
/// A record tolerance over the gap it covers. The kernel takes half a record tolerance as its
/// working (zone) tolerance and its check holds an edge to that off its face
/// (`SmBrep::UpdateAndValidateTolerances` "checks against tol/2, so have to double the gap (plus
/// a little)": solidcore `geom/tol.rs`). A record that carried the gap itself failed that check
/// wherever the edge was more than half of it off the surface ("Bad Gap: Edge/Surface gap across
/// Edgeuse larger than tol (offset=0.0628, tolerance=0.0357)", the record's 0.0714 halved).
const RECORD_OVER_GAP: f64 = 2.001;
/// The most control points a spline of the record holds (`solidcore_record::brep`: a larger one is
/// refused when the body is read back, "spline degree or size").
const MOST_POINTS: usize = 4096;
/// The most times a span of an edge is halved to bring it within the tolerance.
const MOST_HALVINGS: usize = 24;

fn refused(what: impl std::fmt::Display) -> KernelError {
    KernelError::Invalid(format!("trimmed sheet: {what}"))
}

/// The loop's name in a refusal: "the outer loop" or "hole n" (from 1).
fn name(i: usize) -> String {
    if i == 0 { "the outer loop".to_string() } else { format!("hole {i}") }
}

/// A sheet of one face: `surface` (a B-spline or NURBS surface) trimmed by `loops`, each a closed
/// chain of pieces in the surface's (u, v), the first the outer bound, the rest holes. The 3D
/// edges are fitted to within half of `tolerance` (mm) of the surface along the loops; the body's
/// tolerance is [`RECORD_OVER_GAP`] times the gap measured, at most `tolerance`. Refuses, naming the loop, a loop that crosses itself or another,
/// a hole outside the outer loop or inside another hole, a loop off the surface's domain, a loop
/// that encloses no area, a chain of pieces that is not closed, a piece or an edge of more control
/// points than a body's curve holds, or an edge that cannot be brought within `tolerance`.
pub fn sheet_from_trimmed_surface(surface: &Surface, loops: &[Vec<Curve2>], tolerance: f64) -> Result<Body> {
    if !(tolerance.is_finite() && tolerance > 0.0) {
        return Err(refused(format!("the tolerance must be a positive length, not {tolerance}")));
    }
    let domain = surface_domain(surface).ok_or_else(|| refused("the surface is not a B-spline or NURBS surface"))?;
    if loops.is_empty() {
        return Err(refused("no loops: the outer loop is needed"));
    }
    let size = (domain[1][0] - domain[0][0]).abs().max((domain[1][1] - domain[0][1]).abs());
    let close = 1e-9 * size.max(1.0);
    // Each loop as given, its polyline in (u, v), and the pieces' ends.
    let mut chains: Vec<Vec<Curve2>> = Vec::with_capacity(loops.len());
    let mut polys: Vec<Vec<[f64; 2]>> = Vec::with_capacity(loops.len());
    for (i, l) in loops.iter().enumerate() {
        if l.is_empty() {
            return Err(refused(format!("{} has no pieces", name(i))));
        }
        let mut poly = Vec::new();
        let mut prev_end: Option<[f64; 2]> = None;
        let mut first_start = None;
        for (k, c) in l.iter().enumerate() {
            let [a, b] = c.interval().filter(|[a, b]| a < b).ok_or_else(|| refused(format!("{}: piece {} is not a 2D B-spline", name(i), k + 1)))?;
            let held = match c {
                Curve2::Spline { points, .. } => points.len(),
                Curve2::RationalSpline { homogeneous, .. } => homogeneous.len(),
            };
            if held > MOST_POINTS {
                return Err(refused(format!(
                    "{}: piece {} has {held} control points, more than the {MOST_POINTS} a body's curve holds",
                    name(i),
                    k + 1
                )));
            }
            let ts = check_params(c, a, b);
            let pts: Vec<[f64; 2]> = ts
                .iter()
                .map(|&t| solidcore_ops::pcurve::eval(c, t))
                .collect::<Option<_>>()
                .ok_or_else(|| refused(format!("{}: piece {} cannot be evaluated", name(i), k + 1)))?;
            if let Some(e) = prev_end
                && dist2(e, pts[0]) > close
            {
                return Err(refused(format!("{}: piece {} does not start where piece {} ends", name(i), k + 1, k)));
            }
            first_start.get_or_insert(pts[0]);
            prev_end = pts.last().copied();
            poly.extend_from_slice(&pts[..pts.len() - 1]);
        }
        if let (Some(s), Some(e)) = (first_start, prev_end)
            && dist2(s, e) > close
        {
            return Err(refused(format!("{} is not closed: it ends {:.3e} from where it starts", name(i), dist2(s, e))));
        }
        // Off the surface's domain.
        let slack = 1e-12 * size.max(1.0);
        if let Some(p) = poly
            .iter()
            .find(|p| p[0] < domain[0][0] - slack || p[0] > domain[1][0] + slack || p[1] < domain[0][1] - slack || p[1] > domain[1][1] + slack)
        {
            return Err(refused(format!(
                "{} leaves the surface's domain [{}, {}] × [{}, {}] at ({:.6}, {:.6})",
                name(i),
                domain[0][0],
                domain[1][0],
                domain[0][1],
                domain[1][1],
                p[0],
                p[1]
            )));
        }
        if let Some(at) = self_crossing(&poly) {
            return Err(refused(format!("{} crosses itself near ({:.6}, {:.6})", name(i), at[0], at[1])));
        }
        chains.push(l.clone());
        polys.push(poly);
    }
    for i in 0..polys.len() {
        for j in i + 1..polys.len() {
            if let Some(at) = crossing(&polys[i], &polys[j]) {
                return Err(refused(format!("{} and {} cross near ({:.6}, {:.6})", name(i), name(j), at[0], at[1])));
            }
        }
    }
    for j in 1..polys.len() {
        if !inside(&polys[0], polys[j][0]) {
            return Err(refused(format!("{} is not inside the outer loop", name(j))));
        }
        for k in 1..polys.len() {
            if k != j && inside(&polys[k], polys[j][0]) {
                return Err(refused(format!("{} lies inside {}", name(j), name(k))));
            }
        }
    }
    // Winding: the outer loop counter-clockwise in (u, v), holes clockwise.
    for (i, (chain, poly)) in chains.iter_mut().zip(&polys).enumerate() {
        let area = signed_area(poly);
        let scale = poly.iter().fold(0.0f64, |m, p| m.max(p[0].abs()).max(p[1].abs())).max(size);
        if area.abs() <= 1e-12 * scale * scale {
            return Err(refused(format!("{} encloses no area, so its winding cannot be put right", name(i))));
        }
        if (area > 0.0) != (i == 0) {
            let turned = chain.iter().rev().map(reversed).collect::<Option<Vec<_>>>();
            *chain = turned.ok_or_else(|| refused(format!("{} runs the wrong way and cannot be turned over", name(i))))?;
        }
    }
    // The 3D edges, and the gap each is measured at.
    let mut vertices: Vec<[f64; 3]> = Vec::new();
    let mut edges = Vec::new();
    let mut bounds = Vec::new();
    let mut gap = 0.0f64;
    for (i, chain) in chains.iter().enumerate() {
        let first_vertex = vertices.len() as u32;
        let mut uses = Vec::with_capacity(chain.len());
        for (k, c) in chain.iter().enumerate() {
            let [a, b] = c.interval().ok_or_else(|| refused(format!("{}: piece {} has no interval", name(i), k + 1)))?;
            let (curve, g) =
                edge_along(surface, c, a, b, tolerance / RECORD_OVER_GAP).map_err(|e| refused(format!("{}: piece {}: {e}", name(i), k + 1)))?;
            if let Curve::Spline { points, .. } = &curve
                && points.len() > MOST_POINTS
            {
                return Err(refused(format!(
                    "{}: piece {}: its edge needs {} control points to come within {tolerance} mm, more than the {MOST_POINTS} a body's curve holds",
                    name(i),
                    k + 1,
                    points.len()
                )));
            }
            gap = gap.max(g);
            let start =
                solidcore_ops::pcurve::surface_points(surface, &[solidcore_ops::pcurve::eval(c, a).ok_or_else(|| refused("a piece's start"))?])
                    .and_then(|p| p.first().copied())
                    .ok_or_else(|| refused(format!("{}: piece {} starts off the surface", name(i), k + 1)))?;
            vertices.push(start);
            let v0 = first_vertex + k as u32;
            let v1 = if k + 1 == chain.len() { first_vertex } else { v0 + 1 };
            uses.push(ExactUse { edge: edges.len() as u32, forward: true, pcurve: Some(c.clone()) });
            edges.push(ExactEdge { id: edges.len() as u64, curve, interval: Some([a, b]), vertices: [v0, v1] });
        }
        bounds.push(ExactBound::Edges { uses });
    }
    let exact = ExactBody {
        tolerance: RECORD_OVER_GAP * gap,
        vertices,
        edges,
        faces: vec![ExactFace { id: 0, surface: surface.clone(), forward: true, bounds, outer: Some(0) }],
        shells: vec![vec![0]],
        kind: ExactKind::Shells,
    };
    crate::exact::body_from_exact(ExactExported { body: exact, history: None }, &[])
}

/// The surface's domain, `[[u0, v0], [u1, v1]]`: a B-spline or NURBS surface's knots' active
/// interval each way.
fn surface_domain(s: &Surface) -> Option<[[f64; 2]; 2]> {
    let (uk, vk, nu, nv) = match s {
        Surface::Spline { u_knots, v_knots, points } => (u_knots, v_knots, points.len(), points.first()?.len()),
        Surface::RationalSpline { u_knots, v_knots, homogeneous } => (u_knots, v_knots, homogeneous.len(), homogeneous.first()?.len()),
        _ => return None,
    };
    let span = |k: &[f64], n: usize| -> Option<[f64; 2]> {
        let p = k.len().checked_sub(n.checked_add(1)?)?;
        Some([*k.get(p)?, *k.get(n)?])
    };
    let (u, v) = (span(uk, nu)?, span(vk, nv)?);
    Some([[u[0], v[0]], [u[1], v[1]]])
}

/// The piece's distinct knots inside [a, b], with a and b.
fn breaks(c: &Curve2, a: f64, b: f64) -> Vec<f64> {
    let knots = match c {
        Curve2::Spline { knots, .. } | Curve2::RationalSpline { knots, .. } => knots,
    };
    let mut out = vec![a];
    for &k in knots {
        if k > a && k < b && out.last().is_none_or(|&l| k > l) {
            out.push(k);
        }
    }
    out.push(b);
    out
}

/// Parameters to check a piece at: [`CHECK_PER_SPAN`] to each knot span (a straight span: its
/// start), both ends included.
fn check_params(c: &Curve2, a: f64, b: f64) -> Vec<f64> {
    let br = breaks(c, a, b);
    // A span of a degree-1 polynomial piece is a straight segment: its ends say all of it.
    let straight = matches!(c, Curve2::Spline { knots, points } if knots.len() == points.len() + 2);
    let per = if straight { 1 } else { CHECK_PER_SPAN };
    let mut ts = Vec::new();
    for w in br.windows(2) {
        for j in 0..per {
            ts.push(w[0] + (w[1] - w[0]) * j as f64 / per as f64);
        }
    }
    ts.push(b);
    ts
}

/// The 3D edge along piece `c` on [a, b]: a cubic Hermite spline (a Bézier span between each
/// two breakpoints, knots of multiplicity 3) through P(t) = S(c(t)) and P'(t), on c's own
/// parameter. Spans whose measured gap is over `tolerance` are halved. Returns the curve and the
/// largest gap measured.
fn edge_along(surface: &Surface, c: &Curve2, a: f64, b: f64, tolerance: f64) -> std::result::Result<(Curve, f64), String> {
    let point = |ts: &[f64]| -> std::result::Result<Vec<[f64; 3]>, String> {
        let uv: Vec<[f64; 2]> =
            ts.iter().map(|&t| solidcore_ops::pcurve::eval(c, t.clamp(a, b))).collect::<Option<_>>().ok_or("the piece cannot be evaluated")?;
        solidcore_ops::pcurve::surface_points(surface, &uv).ok_or_else(|| "the surface cannot be evaluated along it".to_string())
    };
    // P'(t) by central differences (one-sided, second order, at the ends).
    let h = 1e-6 * (b - a);
    let derivative = |t: f64| -> std::result::Result<[f64; 3], String> {
        let (t0, t1, t2, w) = if t - h < a {
            (t, t + h, t + 2.0 * h, [-3.0, 4.0, -1.0])
        } else if t + h > b {
            (t - 2.0 * h, t - h, t, [1.0, -4.0, 3.0])
        } else {
            (t - h, t, t + h, [-1.0, 0.0, 1.0])
        };
        let p = point(&[t0, t1, t2])?;
        Ok(std::array::from_fn(|k| (w[0] * p[0][k] + w[1] * p[1][k] + w[2] * p[2][k]) / (2.0 * h)))
    };
    let mut spans: Vec<[f64; 2]> = breaks(c, a, b).windows(2).map(|w| [w[0], w[1]]).collect();
    let mut done: Vec<([f64; 2], [[f64; 3]; 4], f64)> = Vec::new();
    let mut halvings = 0;
    while let Some([t0, t1]) = spans.pop() {
        let ends = point(&[t0, t1])?;
        let (d0, d1) = (derivative(t0)?, derivative(t1)?);
        let dt = t1 - t0;
        let bez = [ends[0], std::array::from_fn(|k| ends[0][k] + dt / 3.0 * d0[k]), std::array::from_fn(|k| ends[1][k] - dt / 3.0 * d1[k]), ends[1]];
        let ts: Vec<f64> = (1..=GAP_SAMPLES).map(|j| t0 + dt * j as f64 / (GAP_SAMPLES + 1) as f64).collect();
        let truth = point(&ts)?;
        let off = |t: f64, p: &[f64; 3]| {
            let q = bezier(&bez, (t - t0) / dt);
            ((q[0] - p[0]).det_powi(2) + (q[1] - p[1]).det_powi(2) + (q[2] - p[2]).det_powi(2)).sqrt()
        };
        let gaps: Vec<f64> = ts.iter().zip(&truth).map(|(&t, p)| off(t, p)).collect();
        let (mut g, mut at) = (0.0f64, 0usize);
        for (k, &x) in gaps.iter().enumerate() {
            if x > g {
                (g, at) = (x, k);
            }
        }
        // The samples straddle the peak (a Hermite span's error peaks near its middle): it is
        // found between them, by the parabola through the largest sample and its neighbours,
        // twice, and measured there.
        let step = dt / (GAP_SAMPLES + 1) as f64;
        let (mut tm, mut h) = (ts[at], step);
        for _ in 0..2 {
            let three = [tm - h, tm, tm + h].map(|t| t.clamp(t0, t1));
            let p = point(&three)?;
            let y = [off(three[0], &p[0]), off(three[1], &p[1]), off(three[2], &p[2])];
            g = g.max(y[0]).max(y[1]).max(y[2]);
            let bend = y[0] - 2.0 * y[1] + y[2];
            if !(bend < 0.0) {
                break;
            }
            tm = (tm + 0.5 * h * (y[0] - y[2]) / bend).clamp(t0, t1);
            h *= 0.25;
            let p = point(&[tm])?;
            g = g.max(off(tm, &p[0]));
        }
        if g > tolerance {
            halvings += 1;
            if halvings > MOST_HALVINGS * 64 || dt < 1e-9 * (b - a) {
                return Err(format!("no fit within {tolerance} mm: a span of its edge stays {g:.3e} mm off the surface"));
            }
            let m = 0.5 * (t0 + t1);
            spans.push([m, t1]);
            spans.push([t0, m]);
            continue;
        }
        done.push(([t0, t1], bez, g));
    }
    done.sort_by(|x, y| x.0[0].total_cmp(&y.0[0]));
    let mut knots = vec![a; 4];
    let mut points = vec![done[0].1[0]];
    let mut gap = 0.0f64;
    for (i, (span, bez, g)) in done.iter().enumerate() {
        points.extend_from_slice(&bez[1..]);
        knots.extend(std::iter::repeat_n(span[1], if i + 1 == done.len() { 4 } else { 3 }));
        gap = gap.max(*g);
    }
    Ok((Curve::Spline { knots, points }, gap))
}

fn bezier(b: &[[f64; 3]; 4], s: f64) -> [f64; 3] {
    let r = 1.0 - s;
    let w = [r * r * r, 3.0 * r * r * s, 3.0 * r * s * s, s * s * s];
    std::array::from_fn(|k| w[0] * b[0][k] + w[1] * b[1][k] + w[2] * b[2][k] + w[3] * b[3][k])
}

/// `c` run the other way on the same interval: t → a + b − t.
fn reversed(c: &Curve2) -> Option<Curve2> {
    let flip = |k: &[f64]| -> Vec<f64> {
        let (lo, hi) = (*k.first().unwrap_or(&0.0), *k.last().unwrap_or(&0.0));
        k.iter().rev().map(|x| lo + hi - x).collect()
    };
    Some(match c {
        Curve2::Spline { knots, points } => Curve2::Spline { knots: flip(knots), points: points.iter().rev().copied().collect() },
        Curve2::RationalSpline { knots, homogeneous } => {
            Curve2::RationalSpline { knots: flip(knots), homogeneous: homogeneous.iter().rev().copied().collect() }
        }
    })
}

fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).det_hypot(a[1] - b[1])
}

fn signed_area(p: &[[f64; 2]]) -> f64 {
    let n = p.len();
    0.5 * (0..n).map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1]).sum::<f64>()
}

/// Where segments pq and rs cross (properly, or touch), if they do.
fn segments_meet(p: [f64; 2], q: [f64; 2], r: [f64; 2], s: [f64; 2]) -> Option<[f64; 2]> {
    let d1 = [q[0] - p[0], q[1] - p[1]];
    let d2 = [s[0] - r[0], s[1] - r[1]];
    let den = d1[0] * d2[1] - d1[1] * d2[0];
    if den == 0.0 {
        return None;
    }
    let w = [r[0] - p[0], r[1] - p[1]];
    let t = (w[0] * d2[1] - w[1] * d2[0]) / den;
    let u = (w[0] * d1[1] - w[1] * d1[0]) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| [p[0] + t * d1[0], p[1] + t * d1[1]])
}

/// Pairs of segments (one of `a`, one of `b`) whose boxes share a cell of a grid about as fine as
/// the segments are many, each pair once: the pairs worth testing, in near linear time.
fn near_pairs(a: &[([f64; 2], [f64; 2])], b: &[([f64; 2], [f64; 2])]) -> Vec<(usize, usize)> {
    let all = a.iter().chain(b).map(|s| bbox(*s));
    let (lo, hi) = all.fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), x| ([lo[0].min(x[0]), lo[1].min(x[1])], [hi[0].max(x[2]), hi[1].max(x[3])]));
    let n = (((a.len() + b.len()) as f64).sqrt().ceil() as usize).clamp(1, 1024);
    let cell = [((hi[0] - lo[0]) / n as f64).max(f64::MIN_POSITIVE), ((hi[1] - lo[1]) / n as f64).max(f64::MIN_POSITIVE)];
    let cells = |s: ([f64; 2], [f64; 2])| {
        let x = bbox(s);
        let at = |v: f64, d: usize| (((v - lo[d]) / cell[d]) as usize).min(n - 1);
        (at(x[0], 0)..=at(x[2], 0)).flat_map(move |i| (at(x[1], 1)..=at(x[3], 1)).map(move |j| i * n + j))
    };
    let mut grid: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for (k, s) in b.iter().enumerate() {
        for c in cells(*s) {
            grid.entry(c).or_default().push(k);
        }
    }
    let mut pairs = Vec::new();
    for (i, s) in a.iter().enumerate() {
        let from = pairs.len();
        for c in cells(*s) {
            if let Some(ks) = grid.get(&c) {
                pairs.extend(ks.iter().map(|&k| (i, k)));
            }
        }
        pairs[from..].sort_unstable();
        let mut tail: Vec<(usize, usize)> = pairs.split_off(from);
        tail.dedup();
        pairs.append(&mut tail);
    }
    pairs
}

fn segments(p: &[[f64; 2]]) -> Vec<([f64; 2], [f64; 2])> {
    (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).collect()
}

/// A crossing of a closed polyline with itself (segments that are not neighbours).
fn self_crossing(p: &[[f64; 2]]) -> Option<[f64; 2]> {
    let n = p.len();
    let segs = segments(p);
    near_pairs(&segs, &segs).into_iter().filter(|&(i, j)| j > i + 1 && !(i == 0 && j == n - 1)).find_map(|(i, j)| {
        let ((a, b), (c, d)) = (segs[i], segs[j]);
        overlap(&bbox(segs[i]), &bbox(segs[j])).then(|| segments_meet(a, b, c, d)).flatten()
    })
}

/// A crossing of two closed polylines.
fn crossing(p: &[[f64; 2]], q: &[[f64; 2]]) -> Option<[f64; 2]> {
    let (a, b) = (segments(p), segments(q));
    near_pairs(&a, &b)
        .into_iter()
        .find_map(|(i, j)| overlap(&bbox(a[i]), &bbox(b[j])).then(|| segments_meet(a[i].0, a[i].1, b[j].0, b[j].1)).flatten())
}

fn bbox(s: ([f64; 2], [f64; 2])) -> [f64; 4] {
    [s.0[0].min(s.1[0]), s.0[1].min(s.1[1]), s.0[0].max(s.1[0]), s.0[1].max(s.1[1])]
}

fn overlap(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// Even-odd: `x` inside closed polyline `p`.
fn inside(p: &[[f64; 2]], x: [f64; 2]) -> bool {
    let n = p.len();
    let mut c = false;
    for i in 0..n {
        let (a, b) = (p[i], p[(i + 1) % n]);
        if (a[1] > x[1]) != (b[1] > x[1]) && x[0] < a[0] + (x[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            c = !c;
        }
    }
    c
}

#[cfg(test)]
#[path = "trimmed_sheet_tests.rs"]
mod tests;
