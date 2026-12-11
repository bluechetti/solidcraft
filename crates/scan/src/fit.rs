//! A plane, cylinder, sphere, cone or torus fitted to the part of a scan around a picked point. The region starts as
//! the triangles near the pick, the shape is fitted to it, and the region then grows across edges
//! to every connected triangle that lies on the shape (within the tolerance, and facing as the
//! shape does there), the shape fitted again each time the region doubles. Growing against the
//! shape rather than across gentle edges keeps a noisy scan's region whole.

use cad_geom::det::DetMath as _;
use std::f64::consts::{FRAC_PI_2, PI};

use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;

use crate::base::{EdgeNeighbours, edge_neighbours};
use crate::{Scan, denoise, in_plane};

mod points;
pub use points::{PointsFitted, fit_points, fit_region_robust, normals_of};

/// A fitted shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// A plane through `point`, square to the unit `normal`.
    Plane { point: Vec3, normal: Vec3 },
    /// A cylinder about the line through `point` along the unit `axis`.
    Cylinder { point: Vec3, axis: Vec3, radius: f64 },
    /// A sphere about `center`.
    Sphere { center: Vec3, radius: f64 },
    /// A cone from `apex` along the unit `axis`, the way its radius grows, `half_angle` radians
    /// wide (between 0 and a right angle).
    Cone { apex: Vec3, axis: Vec3, half_angle: f64 },
    /// A torus about the unit `axis` through `center`: a tube of radius `minor` round the circle of
    /// radius `major` (a chamfer's round, a fillet along a circular edge).
    Torus { center: Vec3, axis: Vec3, major: f64, minor: f64 },
}

impl Shape {
    /// Whether `other` is a shape like this one, as a part repeats its features: a cylinder or
    /// sphere of the same radius (within 2 %, or 0.05 mm for a small one: holes of one size), a
    /// cone of the same half angle (within 1°: countersinks), a torus of the same radii, a plane
    /// facing the same way (within 2°: parallel faces, the tops of steps). Where they are, and
    /// which way a cylinder's axis runs, does not matter.
    pub fn like(&self, other: &Shape) -> bool {
        let same = |a: f64, b: f64| (a - b).abs() <= (0.02 * a.abs()).max(0.05);
        match (*self, *other) {
            (Shape::Plane { normal: a, .. }, Shape::Plane { normal: b, .. }) => a.dot(b) >= (2.0f64).to_radians().det_cos(),
            (Shape::Cylinder { radius: a, .. }, Shape::Cylinder { radius: b, .. }) => same(a, b),
            (Shape::Sphere { radius: a, .. }, Shape::Sphere { radius: b, .. }) => same(a, b),
            (Shape::Cone { half_angle: a, .. }, Shape::Cone { half_angle: b, .. }) => (a - b).abs() <= (1.0f64).to_radians(),
            (Shape::Torus { major: a, minor: c, .. }, Shape::Torus { major: b, minor: d, .. }) => same(a, b) && same(c, d),
            _ => false,
        }
    }

    /// The signed distance of `p` from the shape (outside a cylinder is positive).
    pub fn distance(&self, p: Vec3) -> f64 {
        match *self {
            Shape::Plane { point, normal } => (p - point).dot(normal),
            Shape::Cylinder { point, axis, radius } => {
                let v = p - point;
                (v - axis * v.dot(axis)).len() - radius
            }
            Shape::Sphere { center, radius } => p.dist(center) - radius,
            Shape::Cone { apex, axis, half_angle } => {
                let v = p - apex;
                let t = v.dot(axis);
                (v - axis * t).len() * half_angle.det_cos() - t * half_angle.det_sin()
            }
            Shape::Torus { center, axis, major, minor } => {
                let v = p - center;
                let t = v.dot(axis);
                ((v - axis * t).len() - major).det_hypot(t) - minor
            }
        }
    }

    /// The shape's direction at `p` (either way).
    pub fn normal_at(&self, p: Vec3) -> Option<Vec3> {
        match *self {
            Shape::Plane { normal, .. } => Some(normal),
            Shape::Cylinder { point, axis, .. } => {
                let v = p - point;
                (v - axis * v.dot(axis)).normalized()
            }
            Shape::Sphere { center, .. } => (p - center).normalized(),
            Shape::Cone { apex, axis, half_angle } => {
                let v = p - apex;
                let out = (v - axis * v.dot(axis)).normalized()?;
                (out * half_angle.det_cos() - axis * half_angle.det_sin()).normalized()
            }
            Shape::Torus { center, axis, major, .. } => {
                let v = p - center;
                let t = v.dot(axis);
                let out = (v - axis * t).normalized()?;
                (out * ((v - axis * t).len() - major) + axis * t).normalized()
            }
        }
    }

    /// Which kind of shape it is.
    pub fn kind(&self) -> Kind {
        match self {
            Shape::Plane { .. } => Kind::Plane,
            Shape::Cylinder { .. } => Kind::Cylinder,
            Shape::Sphere { .. } => Kind::Sphere,
            Shape::Cone { .. } => Kind::Cone,
            Shape::Torus { .. } => Kind::Torus,
        }
    }

    /// The shape moved by `shift`.
    pub fn moved(self, shift: Vec3) -> Shape {
        match self {
            Shape::Plane { point, normal } => Shape::Plane { point: point + shift, normal },
            Shape::Cylinder { point, axis, radius } => Shape::Cylinder { point: point + shift, axis, radius },
            Shape::Sphere { center, radius } => Shape::Sphere { center: center + shift, radius },
            Shape::Cone { apex, axis, half_angle } => Shape::Cone { apex: apex + shift, axis, half_angle },
            Shape::Torus { center, axis, major, minor } => Shape::Torus { center: center + shift, axis, major, minor },
        }
    }

    /// The round shape's axis, a point on it and its unit direction (a cylinder's, cone's or
    /// torus's), `None` for a plane or a sphere.
    pub fn axis(&self) -> Option<(Vec3, Vec3)> {
        match *self {
            Shape::Cylinder { point, axis, .. } => Some((point, axis)),
            Shape::Cone { apex, axis, .. } => Some((apex, axis)),
            Shape::Torus { center, axis, .. } => Some((center, axis)),
            Shape::Plane { .. } | Shape::Sphere { .. } => None,
        }
    }
}

/// Which kind of shape to fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Plane,
    Cylinder,
    Sphere,
    Cone,
    Torus,
}

/// A shape fitted to a region of the scan, and how well it fits.
#[derive(Clone, Debug, PartialEq)]
pub struct Fitted {
    pub shape: Shape,
    /// The region's triangles.
    pub triangles: Vec<usize>,
    /// The region's area, in mm².
    pub area: f64,
    /// The region's vertices' distance from the shape: root mean square and largest, in mm.
    pub rms: f64,
    pub max: f64,
    /// The spread of the vertices' signed distances from the shape, largest less smallest, in mm:
    /// how far the region is from that shape, as a form tolerance reads it.
    pub form_error: f64,
    /// How far round a cylinder's or a cone's axis the region goes, in radians: a full turn less
    /// the widest gap between its vertices (`None` for the other shapes), those near the axis (a
    /// cone's tip, see [`NEAR_AXIS`]) left out. A small arc fits a radius poorly: a round edge, not
    /// a hole.
    pub arc: Option<f64>,
    /// The region's middle, on the shape: where to put what is made from it.
    pub middle: Vec3,
    /// How many of the triangles asked for were left out as off the shape ([`fit_region_robust`]).
    pub left_out: usize,
    /// How far the region reaches along a cylinder's or a cone's axis, from `middle` either way (0
    /// for the other shapes).
    pub half_length: f64,
}

/// Why nothing could be fitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitError {
    /// The pick is not on the scan.
    NotOnTheScan,
    /// The region round the pick is not that shape (a cylinder on a flat face, too few points).
    NoFit,
    /// The region given (selected, kept, or listed) is not that shape.
    RegionNotThatShape,
}

impl std::fmt::Display for FitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            FitError::NotOnTheScan => "pick a point on the scan",
            FitError::RegionNotThatShape => {
                "the region given is not that shape: select or keep only the face to fit (one hole's wall for a cylinder, one flat face for a plane)"
            }
            FitError::NoFit => {
                "the scan there is not that shape: pick the middle of a flat face for a plane, of a round wall for a cylinder, of a slanted round wall for a cone, of a round along a circular edge for a torus"
            }
        })
    }
}

/// The most points a shape is fitted to; a larger region is sampled evenly.
const SOLVE_LIMIT: usize = 30_000;

/// A neighbour's direction may lean this far from the shape's there and still be on it.
const MAX_LEAN: f64 = 20.0 * PI / 180.0;
/// ... on a noisy scan, its direction smoothed ([`RINGS`]).
const NOISY_LEAN: f64 = 45.0 * PI / 180.0;
/// On a noisy scan, how many triangles nearest the click a fit's start may begin from ...
const NOISY_SEEDS: usize = 8;
/// ... and how many of them make its start when none of those finds a smooth part.
const NOISY_START: usize = 60;

/// How far (mm) a point may be from the shape and still be on it, for a scan `extent` across.
pub fn tolerance(extent: f64) -> f64 {
    (0.0015 * extent).max(1e-6)
}

/// A shape must lie within this many times the scan's noise round the pick (by default).
const NOISE_MULTIPLE: f64 = 3.0;

/// Above this noise, against the typical edge round the pick, a triangle's direction is read over
/// the triangles round it ([`RINGS`] of them deep): its own turns too far with the noise for any
/// test of direction (a fifth of an edge turns it 15–20°).
const SMOOTH_ABOVE: f64 = 0.05;
const RINGS: usize = 3;

/// Fits a `kind` of shape to the region round triangle `seed`. `tolerance` is how far (mm) a
/// triangle may be from the shape and still be on it (default: [`tolerance`] of the scan, or three
/// times its noise round the pick where that is more).
pub fn fit(scan: &Scan, seed: usize, kind: Kind, tolerance: Option<f64>) -> Result<Fitted, FitError> {
    fit_in(scan, seed, kind, tolerance, None)
}

/// As [`fit`], grown from `seed` no further than the triangles `within` (Round the click: the scan
/// within a radius of the click). The shape is still only what lies on it: a click in a small
/// countersink with the plate's top within the radius fits the countersink's cone, not one
/// through both.
pub fn fit_within(scan: &Scan, seed: usize, kind: Kind, tolerance: Option<f64>, within: &[usize]) -> Result<Fitted, FitError> {
    let mut open = vec![false; scan.triangle_count()];
    for &t in within {
        if let Some(slot) = open.get_mut(t) {
            *slot = true;
        }
    }
    if !open.get(seed).copied().unwrap_or(false) {
        return Err(FitError::NotOnTheScan);
    }
    fit_in(scan, seed, kind, tolerance, Some(&open))
}

fn fit_in(scan: &Scan, seed: usize, kind: Kind, tolerance: Option<f64>, open: Option<&[bool]>) -> Result<Fitted, FitError> {
    let allowed = |t: usize| open.is_none_or(|o| o.get(t).copied().unwrap_or(false));
    let [a, b, c] = scan.corners(seed).ok_or(FitError::NotOnTheScan)?;
    let pick = (a + b + c) / 3.0;
    let extent = scan.extent();
    let neighbours = edge_neighbours(scan);
    // The start: the connected triangles within a small reach of the pick, wider for a cylinder
    // so that the patch curves enough to show its axis.
    // On a coarse mesh the reach widens until the patch holds enough triangles to fit.
    let mut reach = match kind {
        Kind::Plane => 0.01 * extent,
        Kind::Cylinder | Kind::Sphere | Kind::Cone | Kind::Torus => 0.03 * extent,
    };
    let near = |reach: f64| {
        connected(scan, &neighbours, seed, |t| allowed(t) && scan.corners(t).is_some_and(|[a, b, c]| ((a + b + c) / 3.0).dist(pick) <= reach))
    };
    let mut start = near(reach);
    while start.len() < 12 && reach < 0.1 * extent {
        reach *= 2.0;
        start = near(reach);
    }
    let (noise, edge) = noise_round(scan, &neighbours, &start).unwrap_or((0.0, 0.0));
    let tolerance = tolerance.filter(|t| t.is_finite() && *t > 0.0).unwrap_or_else(|| self::tolerance(extent).max(NOISE_MULTIPLE * noise));
    let clean = !(edge > 0.0 && noise > SMOOTH_ABOVE * edge);
    let facings = Facings::new(*scan, &neighbours, if clean { 0 } else { RINGS });
    // On a noisy scan the start is wide enough for the noise not to tilt it: a plane fitted to a
    // patch 0.75 mm across under 0.3 mm of noise (a hand-held scan of a 75 mm plate) leaned 10° to
    // 30°, and grew from there no further than a few triangles, or was refused (half the clicks on
    // the plate's faces; RE-UX research 2026-12-10). The face's own crease still bounds it below.
    if !clean {
        while reach < START_NOISE_SPAN * noise && reach < 0.1 * extent {
            reach *= 2.0;
            start = near(reach);
        }
    }
    // The start keeps to the one smooth face round the pick, not across a crease onto the faces
    // round it: a hole's wall shorter than the reach would otherwise start with its rim and the
    // face beyond, a patch no shape of the kind fits. A face too small for a start keeps the
    // patch as it was, unless the scan is clean and the shape a plane: a few triangles lie on it
    // exactly, and a coarse CAD mesh has no more round the pick (its long triangles' middles lie
    // far off), where the patch would reach over the rims onto the faces beyond.
    let mut smooth = smooth_part(&facings, seed, &start);
    // On a noisy scan the clicked triangle can be one the noise turned away from its face, and
    // its smooth part is itself alone: the smooth part from the triangles nearest the click is
    // taken then, the largest.
    if !clean && smooth.len() < START_LEAST {
        let mut nearest: Vec<(f64, usize)> =
            start.iter().filter_map(|&t| scan.corners(t).map(|[a, b, c]| (((a + b + c) / 3.0).dist(pick), t))).collect();
        nearest.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(_, t) in nearest.iter().skip(1).take(NOISY_SEEDS) {
            let part = smooth_part(&facings, t, &start);
            if part.len() > smooth.len() {
                smooth = part;
            }
        }
        // Still too few on a narrow face (an 8 mm end of a noisy plate: its smooth part held five
        // triangles, and the whole start, top and bottom with it, fitted a plane across them): the
        // triangles nearest the click, a patch on the face and wide enough not to lean.
        if smooth.len() < START_LEAST {
            smooth = nearest.iter().take(NOISY_START).map(|&(_, t)| t).collect();
        }
    }
    let start = if smooth.len() >= START_LEAST || (clean && kind == Kind::Plane && !smooth.is_empty()) { smooth } else { start };
    // Grown from the triangle the start began from: on a noisy scan, maybe one beside the click.
    let root = if clean { seed } else { start.first().copied().unwrap_or(seed) };
    // The shape read with the directions growth reads: a noisy scan's own normals mislead an axis.
    let solve = |region: &[usize], kind: Kind| solve_facing(scan, region, kind, SOLVE_LIMIT, &facings);
    let shape = solve(&start, kind).ok_or(FitError::NoFit)?;
    // On a noisy scan a triangle's direction, even smoothed, swings with the noise past the lean
    // and the bend allowed on a clean one, and the region stopped a few triangles from the click:
    // there the distance to the shape (three times the noise) holds it to the face, with a wider
    // lean against folding onto a face that turns away, and no bend test.
    let rules = |region: &[usize], shape: &Shape, tolerance: f64| {
        if clean {
            Growth { tolerance, lean: MAX_LEAN, bend: Some(bend_slack(&facings, region, shape)) }
        } else {
            Growth { tolerance, lean: NOISY_LEAN, bend: None }
        }
    };
    // Grow against the shape, fitting again while the region grows by a tenth, then once more
    // against the final shape; the turn allowed is read again from each fit.
    let grown = |start: Vec<usize>, shape: Shape, tolerance: f64| -> Result<(Vec<usize>, Shape), FitError> {
        let (mut region, mut shape) = (start, shape);
        for _ in 0..24 {
            // Early only once the region is wide enough to tell: a small patch of a wide shaft looks flat too.
            if flat_cylinder(scan, &region, &shape, 0.1 * extent) {
                return Err(FitError::NoFit);
            }
            let wider = grow_by(&facings, &[root], &shape, &rules(&region, &shape, tolerance), open);
            let more = wider.len() * 10 >= region.len() * 11;
            region = wider;
            shape = solve(&region, kind).unwrap_or(shape);
            if !more {
                break;
            }
        }
        let region = grow_by(&facings, &[root], &shape, &rules(&region, &shape, tolerance), open);
        let shape = solve(&region, kind).unwrap_or(shape);
        if region.len() < 3 || flat_cylinder(scan, &region, &shape, 0.0) {
            return Err(FitError::NoFit);
        }
        Ok((region, shape))
    };
    // A shape read off a small start can be too rough to grow from at a tight tolerance: a torus's
    // first fit, off by a fraction of a millimetre, let an exact torus grow at 0.2 mm no further than
    // its start. Then it grows at eight, four and twice the tolerance first, fitted again each time,
    // and is finished at the tolerance asked.
    // Only for the shapes whose first fit off a small start is unsure (a torus, a cone): a plane
    // or a cylinder refused at the tolerance is no such shape, and growing loose first would
    // find a strip of a tube that a plane fits.
    let unsure = matches!(kind, Kind::Torus | Kind::Cone);
    let (region, shape) = match grown(start.clone(), shape, tolerance) {
        Ok(found) => found,
        Err(why) if !unsure => return Err(why),
        Err(_) => {
            let (mut region, mut shape) = (start, shape);
            for loose in [8.0, 4.0, 2.0] {
                if let Ok(found) = grown(region.clone(), shape, loose * tolerance) {
                    (region, shape) = found;
                }
            }
            grown(region, shape, tolerance)?
        }
    };
    summarize(scan, region, shape)
}

/// Fits a `kind` of shape to all of `region` (triangles chosen by hand: selected, kept, or round
/// a click), not grown from a click: the region is taken as it is, and how far it lies off the
/// shape is in the fit's distances.
pub fn fit_region(scan: &Scan, region: &[usize], kind: Kind) -> Result<Fitted, FitError> {
    let mut region: Vec<usize> = region.iter().copied().filter(|&t| scan.corners(t).is_some()).collect();
    region.sort_unstable();
    region.dedup();
    if region.len() < 3 {
        return Err(FitError::NotOnTheScan);
    }
    // On a noisy scan the axis is read with the triangles' directions smoothed, as a click fit
    // reads it: their own directions mislead it, and a hole Find All read as a cylinder (r 3.99,
    // rms 0.28) was refused when kept and fitted as a region (RE-UX research 2026-12-10).
    let neighbours = edge_neighbours(scan);
    let clean = noise_round(scan, &neighbours, &region).is_none_or(|(noise, edge)| !(edge > 0.0 && noise > SMOOTH_ABOVE * edge));
    let shape = if clean {
        solve_with(scan, &region, kind, SOLVE_LIMIT)
    } else {
        let facings = Facings::new(*scan, &neighbours, RINGS);
        solve_facing(scan, &region, kind, SOLVE_LIMIT, &facings).or_else(|| solve_with(scan, &region, kind, SOLVE_LIMIT))
    }
    .ok_or(FitError::RegionNotThatShape)?;
    if flat_cylinder(scan, &region, &shape, 0.0) {
        return Err(FitError::RegionNotThatShape);
    }
    summarize(scan, region, shape)
}

/// A round hole (or boss) whose wall passes through `at`, read off cuts of the scan, as a hole is
/// measured by hand: where a hole's wall is short between a seat and a face, the region grown
/// round a click is no cylinder (a car wheel's stud holes, Ø 18.5 and 4 mm deep under a tapered
/// seat: refused, or fitted lying sideways), but a cut square to its axis is a clean circle. The
/// axis is tried along each way the scan's normals round the point spread (square to the wall's
/// own normal there): the cut through `at` square to it whose loop round `at` is the roundest
/// circle (within `tolerance`) gives the axis; cuts a little either side of it, where they are
/// circles of about the same size, set the axis through their centres. The cylinder is through
/// the circle at `at`, the region the triangles that cut crosses.
pub fn hole_by_sections(scan: &Scan, at: Vec3, tolerance: f64) -> Result<Fitted, FitError> {
    hole_by_sections_welded(scan, &crate::welded(scan.positions), at, tolerance)
}

/// [`hole_by_sections`] with the scan's points already welded (`weld`, as [`crate::welded`] gives
/// them), for many holes in one scan.
pub(crate) fn hole_by_sections_welded(scan: &Scan, weld: &[u32], at: Vec3, tolerance: f64) -> Result<Fitted, FitError> {
    let seed = crate::base::nearest_triangle(scan, at).ok_or(FitError::NotOnTheScan)?;
    let [a, b, c] = scan.corners(seed).ok_or(FitError::NotOnTheScan)?;
    let wall = (b - a).cross(c - a).normalized().ok_or(FitError::NotOnTheScan)?;
    if !(tolerance > 0.0 && tolerance.is_finite()) {
        return Err(FitError::NoFit);
    }
    let extent = scan.extent();
    let near = around(scan, seed, at, HOLE_REACH * extent);
    let mut spread = [[0.0f64; 3]; 3];
    for t in &near {
        let Some([a, b, c]) = scan.corners(*t) else { continue };
        let n = (b - a).cross(c - a);
        let n = [n.x, n.y, n.z];
        for (row, ni) in spread.iter_mut().zip(n) {
            for (cell, nj) in row.iter_mut().zip(n) {
                *cell += ni * nj;
            }
        }
    }
    let (_, axes) = solidcraft_geom::inertia::principal(&spread, 0.0).ok_or(FitError::NoFit)?;
    // The circle a cut square to `axis` through `from` makes round `from`: its centre (in the
    // world), radius, root mean square off it, and the triangles the loop crosses.
    let circle = |axis: Vec3, from: Vec3| -> Option<(Vec3, f64, f64, Vec<usize>)> {
        let x = axis.any_perp().normalized()?;
        let y = axis.cross(x);
        let plane = solidcore_record::Plane { origin: from, x, y };
        let runs = crate::section::section_welded(scan, weld, &plane);
        let origin = solidcore_record::Vec2::new(0.0, 0.0);
        let run = runs
            .iter()
            .filter(|r| r.closed && r.points.len() >= 8)
            .map(|r| (r, r.points.iter().map(|p| p.dist(origin)).fold(f64::INFINITY, f64::min)))
            .filter(|(_, d)| *d <= 2.0 * tolerance + HOLE_REACH * extent * 0.05)
            .min_by(|p, q| p.1.total_cmp(&q.1))?
            .0;
        let (centre, radius) = kasa(run.points.iter().map(|p| ([p.x, p.y], 1.0)))?;
        let centre2 = solidcore_record::Vec2::new(centre[0], centre[1]);
        let rms = (run.points.iter().map(|p| (p.dist(centre2) - radius).det_powi(2)).sum::<f64>() / run.points.len() as f64).sqrt();
        (radius > 0.0 && radius < 0.5 * extent && rms.is_finite()).then(|| (from + x * centre[0] + y * centre[1], radius, rms, run.triangles.clone()))
    };
    let mut best: Option<(Vec3, (Vec3, f64, f64, Vec<usize>))> = None;
    for start in axes {
        // Square to the wall's own normal: a hole's wall faces square to its axis.
        let Some(axis) = (start - wall * start.dot(wall)).normalized() else { continue };
        let Some(found) = circle(axis, at) else { continue };
        if found.2 <= tolerance && best.as_ref().is_none_or(|b| found.2 < b.1.2) {
            best = Some((axis, found));
        }
    }
    let (mut axis, (mut centre, radius, _, triangles)) = best.ok_or(FitError::NoFit)?;
    // The axis through the centres of the cuts either side that are circles of about its size.
    let step = (2.0 * tolerance).max(HOLE_STEP_SHARE * radius);
    let mut centres = vec![(0.0, centre)];
    for k in [-2.0, -1.0, 1.0, 2.0] {
        if let Some((c, r, rms, _)) = circle(axis, at + axis * (k * step))
            && rms <= tolerance
            && (r - radius).abs() <= HOLE_SAME_SIZE * radius
        {
            centres.push((k * step, c));
        }
    }
    if centres.len() >= 3 {
        let n = centres.len() as f64;
        let (mt, mc) = centres.iter().fold((0.0, Vec3::ZERO), |(t, c), (k, p)| (t + k, c + *p));
        let (mt, mc) = (mt / n, mc / n);
        let (stt, stc) = centres.iter().fold((0.0, Vec3::ZERO), |(tt, tc), (k, p)| (tt + (k - mt) * (k - mt), tc + (*p - mc) * (k - mt)));
        if stt > 0.0
            && let Some(along) = (axis * stt + stc).normalized()
        {
            axis = along;
            centre = mc + axis * (centre - mc).dot(axis);
        }
    }
    let mut fitted = summarize(scan, triangles, Shape::Cylinder { point: centre, axis, radius })?;
    fitted.arc = Some(std::f64::consts::TAU);
    Ok(fitted)
}

/// The wall of the hole `band` was read off ([`hole_by_sections`]: the triangles one cut crosses),
/// grown over its cylinder: the triangles reached across edges from the band whose corners all lie
/// within `tolerance` of it and that face square to its axis (within [`WALL_LEAN`]), none of
/// `taken`. `None` when the band is no cylinder.
pub(crate) fn hole_wall(scan: &Scan, neighbours: &crate::base::EdgeNeighbours, band: &Fitted, tolerance: f64, taken: &[bool]) -> Option<Fitted> {
    let shape = band.shape;
    let Shape::Cylinder { axis, .. } = shape else { return None };
    let axis = axis.normalized()?;
    let on = |t: usize| {
        !taken.get(t).copied().unwrap_or(true)
            && scan.corners(t).is_some_and(|[a, b, c]| {
                let square = (b - a).cross(c - a).normalized().is_some_and(|n| n.dot(axis).abs() <= WALL_LEAN.det_sin());
                square && [a, b, c].iter().all(|&p| shape.distance(p).abs() <= tolerance)
            })
    };
    let mut seen = vec![false; scan.triangle_count()];
    let mut wall: Vec<usize> = band.triangles.iter().copied().filter(|&t| on(t)).collect();
    for &t in &wall {
        if let Some(s) = seen.get_mut(t) {
            *s = true;
        }
    }
    let mut head = 0;
    while let Some(&t) = wall.get(head) {
        head += 1;
        for n in neighbours.of(scan, t) {
            if seen.get(n).is_some_and(|s| !s) && on(n) {
                seen[n] = true;
                wall.push(n);
            }
        }
    }
    if wall.is_empty() {
        return None;
    }
    let mut fitted = summarize(scan, wall, shape).ok()?;
    fitted.arc = band.arc;
    Some(fitted)
}

/// A hole's wall faces square to its axis within this (radians: 30°).
const WALL_LEAN: f64 = std::f64::consts::FRAC_PI_6;

/// How far round the point (a share of the scan's size) [`hole_by_sections`] reads the normals
/// that give the axis it tries, and the cut's loop may pass a twentieth of that from the point.
const HOLE_REACH: f64 = 0.03;
/// The cuts either side are this share of the radius apart (at least two tolerances) ...
const HOLE_STEP_SHARE: f64 = 0.1;
/// ... and set the axis where their circles are within this share of its radius.
const HOLE_SAME_SIZE: f64 = 0.05;

/// The triangles reached from `seed` across edges whose middles are within `reach` of `at`: the
/// part of the scan round a point.
pub fn around(scan: &Scan, seed: usize, at: Vec3, reach: f64) -> Vec<usize> {
    let neighbours = edge_neighbours(scan);
    connected(scan, &neighbours, seed, |t| scan.corners(t).is_some_and(|[a, b, c]| ((a + b + c) / 3.0).dist(at) <= reach))
}

/// Below this, the normals of a piece weighted by area (their sum's length over the area) nearly
/// cancel: the piece wraps round (a closed part, or one scanned all round), and no one surface
/// laid over it can cover it without folding. A sheet facing one way is near 1, half a tube 0.64.
const WRAPS: f64 = 0.3;
/// How far (cosine) a triangle may turn from the way the scan faces at a click and still be part
/// of what the click means on a piece that wraps round: 60°, so the part is one over which a
/// surface lies without folding.
const FACING: f64 = 0.5;

/// The part of the scan a click at `at` on the triangle `seed` means when no radius is given: the
/// piece clicked, unless it wraps round ([`WRAPS`]), when one surface cannot cover it; then the
/// triangles reached from the click that face within 60° of the way the scan faces there.
pub fn clicked_part(scan: &Scan, seed: usize, at: Vec3) -> Vec<usize> {
    let neighbours = edge_neighbours(scan);
    let whole = connected(scan, &neighbours, seed, |t| scan.corners(t).is_some());
    let doubled = |t: usize| scan.corners(t).map(|[a, b, c]| (b - a).cross(c - a)).filter(|n| n.len().is_finite());
    let (sum, area) = whole.iter().filter_map(|&t| doubled(t)).fold((Vec3::ZERO, 0.0), |(s, a), n| (s + n, a + n.len()));
    if !(area > 0.0) || sum.len() / area > WRAPS {
        return whole;
    }
    // The way the scan faces at the click: over the triangles within a few of their sides of it,
    // so its noise does not turn it.
    let side = (area / whole.len() as f64).sqrt();
    let near = connected(scan, &neighbours, seed, |t| scan.corners(t).is_some_and(|[a, b, c]| ((a + b + c) / 3.0).dist(at) <= 5.0 * side));
    let Some(facing) = near.iter().filter_map(|&t| doubled(t)).fold(Vec3::ZERO, |s, n| s + n).normalized() else { return whole };
    connected(scan, &neighbours, seed, |t| doubled(t).and_then(|n| n.normalized()).is_some_and(|n| n.dot(facing) >= FACING))
}

/// The shape of `kind` fitted to all of the triangles `region`, `None` when they have too little
/// to fit or are not that shape.
pub fn shape_of(scan: &Scan, region: &[usize], kind: Kind) -> Option<Shape> {
    solve(scan, region, kind)
}

/// [`shape_of`] on an even sample of about `limit` of the region's points: faster on a large
/// region, as close where the region is the shape.
pub fn shape_of_sampled(scan: &Scan, region: &[usize], kind: Kind, limit: usize) -> Option<Shape> {
    solve_with(scan, region, kind, limit.max(16))
}

/// `shape` fitted again to the region (about `limit` of its points), settling from where it is
/// rather than starting afresh: for a region that has grown a little round the shape fitted to
/// it before. A plane is fitted afresh, which is as quick.
pub fn refined(scan: &Scan, region: &[usize], shape: &Shape, limit: usize) -> Option<Shape> {
    let s = samples(scan, region, limit.max(16))?;
    let local = shape.moved(-s.origin);
    let settled = match local {
        Shape::Plane { .. } => plane(&s)?,
        Shape::Cylinder { point, axis, radius } => {
            let (state, _) = settle(&s, CylinderState::new(point, axis, radius), cylinder_row, cylinder_step);
            Shape::Cylinder { point: state.point - state.axis * state.point.dot(state.axis), axis: state.axis, radius: state.radius }
        }
        Shape::Sphere { center, radius } => {
            let (state, _) = settle(&s, (center, radius), sphere_row, sphere_step);
            Shape::Sphere { center: state.0, radius: state.1 }
        }
        Shape::Cone { apex, axis, half_angle } => {
            let (c, _) = settle(&s, ConeState::new(apex, axis, half_angle), cone_row, cone_step);
            Shape::Cone { apex: c.apex, axis: c.axis, half_angle: c.half_angle }
        }
        Shape::Torus { center, axis, major, minor } => {
            let (t, _) = settle(&s, TorusState::new(center, axis, major, minor), torus_row, torus_step);
            Shape::Torus { center: t.center, axis: t.axis, major: t.major, minor: t.minor }
        }
    };
    Some(settled.moved(s.origin))
}

/// Values of a fitted shape held while the rest settles ([`refit_held`]): a fit the user edits.
/// `axis` is a cylinder's, cone's or torus's axis, or a plane's normal; `radius` a cylinder's or
/// sphere's; `half_angle` (radians) a cone's; `major` and `minor` a torus's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hold {
    pub axis: Option<Vec3>,
    pub radius: Option<f64>,
    pub half_angle: Option<f64>,
    pub major: Option<f64>,
    pub minor: Option<f64>,
}

impl Hold {
    /// What is held that `kind` has no such value for (a plane's radius): their names.
    pub fn not_of(&self, kind: Kind) -> Vec<&'static str> {
        let has = |name: &str| match kind {
            Kind::Plane => name == "axis",
            Kind::Cylinder => matches!(name, "axis" | "radius"),
            Kind::Sphere => name == "radius",
            Kind::Cone => matches!(name, "axis" | "half_angle"),
            Kind::Torus => matches!(name, "axis" | "major" | "minor"),
        };
        [
            ("axis", self.axis.is_some()),
            ("radius", self.radius.is_some()),
            ("half_angle", self.half_angle.is_some()),
            ("major", self.major.is_some()),
            ("minor", self.minor.is_some()),
        ]
        .into_iter()
        .filter(|(name, held)| *held && !has(name))
        .map(|(name, _)| name)
        .collect()
    }

    /// `shape` with the held values put in.
    fn applied(&self, shape: Shape) -> Shape {
        let axis = |a: Vec3| self.axis.and_then(|h| h.normalized()).map_or(a, |h| if h.dot(a) < 0.0 { -h } else { h });
        match shape {
            Shape::Plane { point, normal } => Shape::Plane { point, normal: axis(normal) },
            Shape::Cylinder { point, axis: a, radius } => Shape::Cylinder { point, axis: axis(a), radius: self.radius.unwrap_or(radius) },
            Shape::Sphere { center, radius } => Shape::Sphere { center, radius: self.radius.unwrap_or(radius) },
            Shape::Cone { apex, axis: a, half_angle } => Shape::Cone { apex, axis: axis(a), half_angle: self.half_angle.unwrap_or(half_angle) },
            Shape::Torus { center, axis: a, major, minor } => {
                Shape::Torus { center, axis: axis(a), major: self.major.unwrap_or(major), minor: self.minor.unwrap_or(minor) }
            }
        }
    }
}

/// `row` and `step` with the numbers at `held` kept: their columns are zero, so the solve moves
/// them by nothing, and a step leaves them where they are.
fn holding<S, const N: usize>(
    held: Vec<usize>,
    row: impl Fn(&S, Vec3) -> (f64, [f64; N]),
    step: impl Fn(&S, &[f64; N]) -> Option<S>,
) -> (impl Fn(&S, Vec3) -> (f64, [f64; N]), impl Fn(&S, &[f64; N]) -> Option<S>) {
    let (a, b) = (held.clone(), held);
    (
        move |state: &S, p: Vec3| {
            let (r, mut j) = row(state, p);
            for &i in &a {
                j[i] = 0.0;
            }
            (r, j)
        },
        move |state: &S, change: &[f64; N]| {
            let mut change = *change;
            for &i in &b {
                change[i] = 0.0;
            }
            step(state, &change)
        },
    )
}

/// `start` (a shape fitted to `region`) with the values in `hold` put in and kept, and the rest
/// fitted again to the region: a fit whose radius or axis the user has typed. How far the region
/// lies from the shape is in the figures, as a fit's always are.
pub fn refit_held(scan: &Scan, region: &[usize], start: &Shape, hold: &Hold) -> Result<Fitted, FitError> {
    let mut region: Vec<usize> = region.iter().copied().filter(|&t| scan.corners(t).is_some()).collect();
    region.sort_unstable();
    region.dedup();
    if region.len() < 3 {
        return Err(FitError::NotOnTheScan);
    }
    let s = samples(scan, &region, SOLVE_LIMIT).ok_or(FitError::NoFit)?;
    let axis = if hold.axis.is_some() { [0usize, 1].as_slice() } else { &[] };
    let with = |more: &[(bool, usize)]| -> Vec<usize> { axis.iter().copied().chain(more.iter().filter(|m| m.0).map(|m| m.1)).collect() };
    let settled = match hold.applied(*start).moved(-s.origin) {
        Shape::Plane { normal, .. } if hold.axis.is_some() => {
            // The plane through the region's middle (the samples' origin), facing the way held.
            Shape::Plane { point: Vec3::ZERO, normal }
        }
        Shape::Plane { .. } => plane(&s).ok_or(FitError::NoFit)?,
        Shape::Cylinder { point, axis, radius } => {
            let (row, step) = holding(with(&[(hold.radius.is_some(), 4)]), cylinder_row, cylinder_step);
            let (c, _) = settle(&s, CylinderState::new(point, axis, radius), row, step);
            Shape::Cylinder { point: c.point - c.axis * c.point.dot(c.axis), axis: c.axis, radius: c.radius }
        }
        Shape::Sphere { center, radius } => {
            let held: Vec<usize> = hold.radius.is_some().then_some(3).into_iter().collect();
            let (row, step) = holding(held, sphere_row, sphere_step);
            let (c, _) = settle(&s, (center, radius), row, step);
            Shape::Sphere { center: c.0, radius: c.1 }
        }
        Shape::Cone { apex, axis, half_angle } => {
            let (row, step) = holding(with(&[(hold.half_angle.is_some(), 5)]), cone_row, cone_step);
            let (c, _) = settle(&s, ConeState::new(apex, axis, half_angle), row, step);
            Shape::Cone { apex: c.apex, axis: c.axis, half_angle: c.half_angle }
        }
        Shape::Torus { center, axis, major, minor } => {
            let (row, step) = holding(with(&[(hold.major.is_some(), 5), (hold.minor.is_some(), 6)]), torus_row, torus_step);
            let (c, _) = settle(&s, TorusState::new(center, axis, major, minor), row, step);
            Shape::Torus { center: c.center, axis: c.axis, major: c.major, minor: c.minor }
        }
    };
    summarize(scan, region, settled.moved(s.origin))
}

/// A cylinder's numbers as they settle for [`refined`].
#[derive(Clone, Copy)]
struct CylinderState {
    point: Vec3,
    axis: Vec3,
    radius: f64,
    e1: Vec3,
    e2: Vec3,
}

impl CylinderState {
    fn new(point: Vec3, axis: Vec3, radius: f64) -> Self {
        let (e1, e2) = in_plane(axis);
        CylinderState { point, axis, radius, e1, e2 }
    }
}

fn cylinder_row(c: &CylinderState, p: Vec3) -> (f64, [f64; 5]) {
    let d = p - c.point;
    let t = d.dot(c.axis);
    let side = d - c.axis * t;
    let Some(n) = side.normalized() else { return (-c.radius, [0.0, 0.0, 0.0, 0.0, -1.0]) };
    (side.len() - c.radius, [-t * n.dot(c.e1), -t * n.dot(c.e2), -n.dot(c.e1), -n.dot(c.e2), -1.0])
}

fn cylinder_step(c: &CylinderState, step: &[f64; 5]) -> Option<CylinderState> {
    let axis = (c.axis + c.e1 * step[0] + c.e2 * step[1]).normalized()?;
    Some(CylinderState::new(c.point + c.e1 * step[2] + c.e2 * step[3], axis, (c.radius + step[4]).max(1e-12)))
}

fn sphere_row(c: &(Vec3, f64), p: Vec3) -> (f64, [f64; 4]) {
    match (p - c.0).normalized() {
        Some(n) => (p.dist(c.0) - c.1, [-n.x, -n.y, -n.z, -1.0]),
        None => (-c.1, [0.0, 0.0, 0.0, -1.0]),
    }
}

fn sphere_step(c: &(Vec3, f64), step: &[f64; 4]) -> Option<(Vec3, f64)> {
    Some((c.0 + Vec3::new(step[0], step[1], step[2]), (c.1 + step[3]).max(1e-12)))
}

/// Whether `shape` is a "cylinder" far wider than the region it was fitted to, a region at least
/// `reach` across: a flat face, curved only by noise. Asked while the region grows too, so that a
/// flat face is refused before the region spreads over it. A cone or a torus as wide is as flat.
fn flat_cylinder(scan: &Scan, region: &[usize], shape: &Shape, reach: f64) -> bool {
    let Some(at) = region.first().and_then(|&t| scan.corners(t)) else { return false };
    let Some(radius) = curve_radius(shape, at[0]) else { return false };
    let mut corners = region.iter().filter_map(|&t| scan.corners(t)).flatten();
    let Some(first) = corners.next() else { return false };
    let (lo, hi) = corners.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
    let across = (hi - lo).len();
    across >= reach && radius > 20.0 * across
}

/// The radius a round shape curves by at `at`, a point of the region it was fitted to: a
/// cylinder's or sphere's, a torus's tube, a cone's radius there over the cosine of its half
/// angle. `None` for a plane, which does not curve.
fn curve_radius(shape: &Shape, at: Vec3) -> Option<f64> {
    match *shape {
        Shape::Cylinder { radius, .. } | Shape::Sphere { radius, .. } => Some(radius),
        Shape::Torus { minor, .. } => Some(minor),
        Shape::Cone { apex, axis, half_angle } => {
            let v = at - apex;
            Some((v - axis * v.dot(axis)).len() / half_angle.det_cos().max(1e-9))
        }
        Shape::Plane { .. } => None,
    }
}

/// Neighbours of a fit's start whose directions differ by more than this meet at a crease.
const START_CREASE: f64 = 30.0 * PI / 180.0;

/// On a noisy scan, a click fit's start reaches at least this many times the noise round the pick.
const START_NOISE_SPAN: f64 = 20.0;

/// A start keeps to its smooth face only when that holds at least this many triangles.
const START_LEAST: usize = 12;

/// The triangles of `patch` reached from `seed` without crossing a crease: across edges whose two
/// triangles face within [`START_CREASE`] of each other. On a clean scan each triangle's own
/// direction is read, not one smoothed over the triangles round it, which turns a sharp edge a
/// little at a time; on a noisy one (`facings` smoothed) its own direction turns with the noise
/// past any crease test, and the smoothed one is read.
fn smooth_part(facings: &Facings, seed: usize, patch: &[usize]) -> Vec<usize> {
    let (scan, neighbours) = (&facings.scan, facings.neighbours);
    let facing = |t: usize| facings.of(t);
    let mut inside = vec![false; scan.triangle_count()];
    for &t in patch {
        if let Some(slot) = inside.get_mut(t) {
            *slot = true;
        }
    }
    let cos = START_CREASE.det_cos();
    let mut found = Vec::new();
    if let Some(slot) = inside.get_mut(seed).filter(|s| **s) {
        *slot = false;
        found.push(seed);
    }
    // Smoothed, a 90° edge turns a few degrees from each triangle to the next, under any crease
    // test between neighbours: each is held to the seed's direction instead (an 8 mm end face of
    // a noisy plate took the top and bottom with it, and no plane fitted).
    let from_seed = if facings.rings > 0 { facing(seed) } else { None };
    let mut head = 0;
    while let Some(&t) = found.get(head) {
        head += 1;
        let Some(a) = from_seed.or_else(|| facing(t)) else { continue };
        for n in neighbours.of(scan, t) {
            if inside.get(n).copied().unwrap_or(false) && facing(n).is_some_and(|b| a.dot(b) >= cos) {
                inside[n] = false;
                found.push(n);
            }
        }
    }
    found
}

/// `seed` and every triangle reached from it across edges that `keep` takes.
fn connected(scan: &Scan, neighbours: &EdgeNeighbours, seed: usize, keep: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut seen = vec![false; scan.triangle_count()];
    let mut found = Vec::new();
    if let Some(s) = seen.get_mut(seed) {
        *s = true;
        found.push(seed);
    }
    let mut head = 0;
    while let Some(&t) = found.get(head) {
        head += 1;
        for n in neighbours.of(scan, t) {
            if seen.get(n).is_some_and(|s| !s) && keep(n) {
                seen[n] = true;
                found.push(n);
            }
        }
    }
    found
}

/// What a triangle must do to be on a shape as a region grows over it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Growth {
    /// How far (mm) each of its corners may be from the shape.
    pub tolerance: f64,
    /// How far (radians) its direction may lean from the shape's there.
    pub lean: f64,
    /// How far (radians) the turn from the triangle it is reached from to it may differ from the
    /// shape's turn between them: a neighbour that runs on in tangency but bends otherwise (the
    /// shaft past a round, the face beyond a fillet) is not on it. `None` asks nothing of the turn.
    pub bend: Option<f64>,
}

/// The directions triangles face as growth reads them: each its own normal on a clean scan; on a
/// noisy one, the area-weighted normal of the triangles within `rings` edges of it, each read
/// once and kept.
pub(crate) struct Facings<'a> {
    scan: Scan<'a>,
    neighbours: &'a EdgeNeighbours,
    rings: usize,
    known: std::cell::RefCell<std::collections::HashMap<usize, Option<Vec3>>>,
}

impl<'a> Facings<'a> {
    pub(crate) fn new(scan: Scan<'a>, neighbours: &'a EdgeNeighbours, rings: usize) -> Self {
        Facings { scan, neighbours, rings, known: Default::default() }
    }

    fn cross(&self, t: usize) -> Option<Vec3> {
        self.scan.corners(t).map(|[a, b, c]| (b - a).cross(c - a))
    }

    /// The way triangle `t` faces, either way round as it is wound.
    pub(crate) fn of(&self, t: usize) -> Option<Vec3> {
        if self.rings == 0 {
            return self.cross(t)?.normalized();
        }
        if let Some(known) = self.known.borrow().get(&t) {
            return *known;
        }
        let own = self.cross(t)?;
        let (mut seen, mut front, mut sum) = (vec![t], vec![t], own);
        for _ in 0..self.rings {
            let mut next = Vec::new();
            for &f in &front {
                for n in self.neighbours.of(&self.scan, f) {
                    if !seen.contains(&n) {
                        seen.push(n);
                        next.push(n);
                        // Turned to the sum so far, not to the triangle's own direction: on a
                        // noisy scan that one can lie nearly across the face, and the turns it
                        // gave came out at random and cancelled (an 8 mm face of a noisy block
                        // read 70° to 85° off its plane).
                        if let Some(c) = self.cross(n) {
                            sum += if c.dot(sum) < 0.0 { -c } else { c };
                        }
                    }
                }
            }
            front = next;
        }
        let facing = sum.normalized();
        self.known.borrow_mut().insert(t, facing);
        facing
    }
}

/// How noisy the scan is round the triangles `start`, and its typical edge there: a quadric fitted
/// to each of a few small patches spread over them, the lower middle of how far their points
/// stray from it (a patch over an edge strays far, and does not count); `None` with no patch to
/// read. A CAD mesh's patch (drawn exactly, and quiet where it is not:
/// [`crate::survey::cad_drawn`]) is read off its sharp edges instead ([`denoise::noise_off_creases`]),
/// as no noise when nothing there lies off one: every quadric on a coarse CAD mesh reaches over
/// its rims, and read millimetres of noise where there is none.
fn noise_round(scan: &Scan, neighbours: &EdgeNeighbours, start: &[usize]) -> Option<(f64, f64)> {
    const PATCH: usize = 60;
    let (mut spreads, mut edges) = (Vec::new(), Vec::new());
    for centre in crate::thinned(start, 9) {
        // The first triangles reached from the centre.
        let (mut patch, mut head) = (vec![centre], 0);
        while let Some(&t) = patch.get(head) {
            head += 1;
            for n in neighbours.of(scan, t) {
                if patch.len() < PATCH && !patch.contains(&n) {
                    patch.push(n);
                }
            }
        }
        edges.extend(patch.iter().filter_map(|&t| scan.corners(t)).flat_map(|[a, b, c]| [a.dist(b), b.dist(c), c.dist(a)]));
        let (positions, triangles) = crate::survey::piece_of(scan, &patch);
        let piece = Scan::new(&positions, &triangles);
        if crate::survey::cad_drawn(&piece, crate::remesh::typical_edge(&piece), true) {
            spreads.push(denoise::noise_off_creases(&piece).unwrap_or(0.0));
            continue;
        }
        if positions.len() < 16 {
            continue;
        }
        // The quadric's six numbers take their share of the points' spread.
        let m = positions.len() as f64;
        if let Some(spread) = crate::segment::quadric_spread_of(&positions) {
            spreads.push(spread * (m / (m - 6.0)).sqrt());
        }
    }
    if spreads.is_empty() || edges.is_empty() {
        return None;
    }
    spreads.sort_by(f64::total_cmp);
    edges.sort_by(f64::total_cmp);
    Some((spreads[(spreads.len() * 3) / 10], edges[edges.len() / 2]))
}

/// The share of a patch's vertices drawn exactly that makes it a CAD mesh's, not a scan's.
pub(crate) const DRAWN_PATCH: f64 = 0.25;

/// The connected triangles from `seeds` (each of them taken, on the shape or not) that lie on
/// `shape` by `rules`, and only those `open` allows when it is given.
pub(crate) fn grow_by(facings: &Facings, seeds: &[usize], shape: &Shape, rules: &Growth, open: Option<&[bool]>) -> Vec<usize> {
    let (scan, neighbours) = (&facings.scan, facings.neighbours);
    let cos = rules.lean.det_cos();
    let tolerance = rules.tolerance;
    let on = |t: usize| -> Option<(Vec3, Option<Vec3>)> {
        let [a, b, c] = scan.corners(t)?;
        if ![a, b, c].iter().all(|p| shape.distance(*p).abs() <= tolerance) {
            return None;
        }
        let middle = (a + b + c) / 3.0;
        let own = facings.of(t);
        match (own, shape.normal_at(middle)) {
            (Some(n), Some(m)) if n.dot(m).abs() < cos => None,
            // A sliver with no direction is judged by where it is alone.
            _ => Some((middle, own)),
        }
    };
    let mut seen = vec![false; scan.triangle_count()];
    let mut found = Vec::new();
    for &seed in seeds {
        if let Some(s) = seen.get_mut(seed).filter(|s| !**s) {
            *s = true;
            found.push(seed);
        }
    }
    let mut head = 0;
    while let Some(&t) = found.get(head) {
        head += 1;
        let here = scan.corners(t).map(|[a, b, c]| ((a + b + c) / 3.0, facings.of(t)));
        for n in neighbours.of(scan, t) {
            if seen.get(n).is_none_or(|s| *s) || open.is_some_and(|o| !o.get(n).copied().unwrap_or(false)) {
                continue;
            }
            let Some((there, own)) = on(n) else { continue };
            if let (Some(slack), Some((from, Some(a))), Some(b)) = (rules.bend, here, own)
                && let Some(off) = bend_off(shape, from, a, there, b)
                && off > slack
            {
                continue;
            }
            seen[n] = true;
            found.push(n);
        }
    }
    found
}

/// How far the turn between two triangles (at `from` facing `a`, at `to` facing `b`, either way)
/// differs from the shape's turn between those places, in radians.
fn bend_off(shape: &Shape, from: Vec3, a: Vec3, to: Vec3, b: Vec3) -> Option<f64> {
    let turn = |u: Vec3, v: Vec3| u.dot(v).abs().min(1.0).det_acos();
    Some((turn(a, b) - turn(shape.normal_at(from)?, shape.normal_at(to)?)).abs())
}

/// The slack the turn between neighbours is allowed on `shape`, from how far it is off in
/// `region` (fitted to it): half as much again as the most it is off between nearly every pair
/// (the 995th in a thousand: a faceted mesh turns at its facets' edges, a few pairs in many), and
/// at least 2°.
pub(crate) fn bend_slack(facings: &Facings, region: &[usize], shape: &Shape) -> f64 {
    let (scan, neighbours) = (&facings.scan, facings.neighbours);
    let mut inside = vec![false; scan.triangle_count()];
    for &t in region {
        if let Some(slot) = inside.get_mut(t) {
            *slot = true;
        }
    }
    let place = |t: usize| scan.corners(t).and_then(|[a, b, c]| Some(((a + b + c) / 3.0, facings.of(t)?)));
    let mut offs = Vec::new();
    for &t in region {
        let Some((from, a)) = place(t) else { continue };
        for n in neighbours.of(scan, t).filter(|&n| n > t && inside.get(n).copied().unwrap_or(false)) {
            if let Some(off) = place(n).and_then(|(to, b)| bend_off(shape, from, a, to, b)) {
                offs.push(off);
            }
        }
    }
    (1.5 * high_share(&mut offs, 0.995)).max(2f64.to_radians())
}

/// The value `share` of the way up `values` (0 for none), reordering them.
pub(crate) fn high_share(values: &mut [f64], share: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let k = ((values.len() - 1) as f64 * share.clamp(0.0, 1.0)).round() as usize;
    *values.select_nth_unstable_by(k, f64::total_cmp).1
}

/// The region's vertices (each corner of each triangle, weighted by a third of its area) about
/// their middle, and the area-weighted sum of the triangles' `n nᵀ`.
struct Samples {
    origin: Vec3,
    points: Vec<(Vec3, f64)>,
    /// Each point's triangle's unit normal, in the order of `points`.
    directions: Vec<Vec3>,
    normals: [[f64; 3]; 3],
    /// The region's size, the diagonal of its box.
    size: f64,
    /// Whether the directions are smoothed over the triangles round each (a noisy scan's).
    smoothed: bool,
}

fn samples(scan: &Scan, region: &[usize], limit: usize) -> Option<Samples> {
    samples_facing(scan, region, limit, None)
}

/// [`samples`], each triangle's direction the one `facings` reads when it is given.
fn samples_facing(scan: &Scan, region: &[usize], limit: usize, facings: Option<&Facings>) -> Option<Samples> {
    let mut points = Vec::with_capacity(region.len() * 3);
    let mut normals = [[0.0f64; 3]; 3];
    let (mut total, mut sum) = (0.0, Vec3::ZERO);
    for &t in region {
        let Some([a, b, c]) = scan.corners(t) else { continue };
        let cross = (b - a).cross(c - a);
        let area = cross.len() / 2.0;
        let Some(own) = cross.normalized() else { continue };
        let n = facings.and_then(|f| f.of(t)).unwrap_or(own);
        total += area;
        sum += (a + b + c) * (area / 3.0);
        for p in [a, b, c] {
            points.push((p, area / 3.0, n));
        }
        let n = [n.x, n.y, n.z];
        for (row, ni) in normals.iter_mut().zip(n) {
            for (cell, nj) in row.iter_mut().zip(n) {
                *cell += area * ni * nj;
            }
        }
    }
    if !(total > 0.0) || points.len() < 6 {
        return None;
    }
    let origin = sum / total;
    // An even sample of a large region fits as well and far faster.
    let points = crate::thinned(&points, limit);
    let weight: f64 = points.iter().map(|(_, w, _)| w).sum();
    let (lo, hi) = points.iter().fold((points[0].0, points[0].0), |(lo, hi), (p, _, _)| (lo.min(*p), hi.max(*p)));
    Some(Samples {
        origin,
        directions: points.iter().map(|(_, _, n)| *n).collect(),
        points: points.into_iter().map(|(p, w, _)| (p - origin, w / weight)).collect(),
        normals,
        size: (hi - lo).len(),
        smoothed: facings.is_some_and(|f| f.rings > 0),
    })
}

/// The shape of `kind` fitted to the region, `None` when it has too little to fit or does not fit.
fn solve(scan: &Scan, region: &[usize], kind: Kind) -> Option<Shape> {
    solve_with(scan, region, kind, SOLVE_LIMIT)
}

/// [`solve`] on at most about `limit` of the region's points.
fn solve_with(scan: &Scan, region: &[usize], kind: Kind, limit: usize) -> Option<Shape> {
    let s = samples(scan, region, limit)?;
    solved(&s, kind)
}

/// [`solve_with`], each triangle facing as `facings` reads it.
fn solve_facing(scan: &Scan, region: &[usize], kind: Kind, limit: usize, facings: &Facings) -> Option<Shape> {
    let s = samples_facing(scan, region, limit, Some(facings))?;
    solved(&s, kind)
}

/// The shape of `kind` fitted to the samples.
fn solved(s: &Samples, kind: Kind) -> Option<Shape> {
    let shape = match kind {
        Kind::Plane => plane(s)?,
        Kind::Cylinder => cylinder(s)?,
        Kind::Sphere => sphere(s)?,
        Kind::Cone => cone(s)?,
        Kind::Torus => torus(s)?,
    };
    // Back from about the region's middle.
    Some(shape.moved(s.origin))
}

/// The plane of least squares: through the middle, square to the way the points spread least.
fn plane(s: &Samples) -> Option<Shape> {
    let mut spread = [[0.0f64; 3]; 3];
    for &(p, w) in &s.points {
        let p = [p.x, p.y, p.z];
        for (row, pi) in spread.iter_mut().zip(p) {
            for (cell, pj) in row.iter_mut().zip(p) {
                *cell += w * pi * pj;
            }
        }
    }
    let (values, axes) = solidcraft_geom::inertia::principal(&spread, 0.0)?;
    // Points along a line spread in one direction only: no plane.
    if !(values[1] > 1e-12 * values[2].max(1e-300)) {
        return None;
    }
    Some(Shape::Plane { point: Vec3::ZERO, normal: axes[0].normalized()? })
}

/// The cylinder of least squares, from each likely axis (each of the directions the region's
/// normals spread least and most in: a cylinder's normals all lie square to its axis, but on a
/// hole seen in part, or one with a tapered seat, they spread less round it than along it), the
/// circle fitted looking along it (Kåsa's), then all five numbers settled together by damped
/// Gauss–Newton steps; the closest kept whose normals lie square to its axis (within
/// [`SQUARE_NORMALS`] on average). One start alone settled on an axis lying sideways along a car
/// wheel's stud hole, its diameter 16.5 or 11.8 mm for 18.5 (2026-11-29); such a cylinder's
/// normals lean far along its axis, and it is no fit.
fn cylinder(s: &Samples) -> Option<Shape> {
    let (values, axes) = solidcraft_geom::inertia::principal(&s.normals, 0.0)?;
    // Normals that all point one way have no axis to find (a flat patch with no noise).
    if !(values[1] > 1e-6 * values[2]) {
        return None;
    }
    let weight: f64 = s.points.iter().map(|&(_, w)| w).sum();
    if !(weight > 0.0) {
        return None;
    }
    let mut best: Option<(CylinderState, f64)> = None;
    for start in axes {
        let Some(axis) = start.normalized() else { continue };
        let (u, v) = in_plane(axis);
        let Some((centre, radius)) = kasa(s.points.iter().map(|&(p, w)| ([p.dot(u), p.dot(v)], w))) else { continue };
        let (c, cost) = settle(s, CylinderState::new(u * centre[0] + v * centre[1], axis, radius), cylinder_row, cylinder_step);
        let leaning = s.points.iter().zip(&s.directions).map(|(&(_, w), n)| w * n.dot(c.axis).abs()).sum::<f64>() / weight;
        let square = if s.smoothed { SQUARE_NORMALS_SMOOTHED } else { SQUARE_NORMALS };
        if !(cost.is_finite() && c.radius.is_finite() && c.radius > 0.0 && leaning <= square) {
            continue;
        }
        if best.as_ref().is_none_or(|b| cost < b.1) {
            best = Some((c, cost));
        }
    }
    let (c, _) = best?;
    // The point on the axis nearest the region's middle.
    let point = c.point - c.axis * c.point.dot(c.axis);
    Some(Shape::Cylinder { point, axis: c.axis, radius: c.radius })
}

/// A cylinder's normals lie square to its axis: on average within this (the sine of 15°), noise
/// and all.
const SQUARE_NORMALS: f64 = 0.26;
/// ... and on a noisy scan, its directions smoothed (the sine of 25°): a Ø 8 hole under 0.3 mm of
/// noise leaned 18.5° on average, smoothed, about its true axis, and was refused (RE-UX research
/// 2026-12-10).
const SQUARE_NORMALS_SMOOTHED: f64 = 0.42;

/// The sphere of least squares: the algebraic sphere through the points (`|p|² + d·p + e = 0`,
/// linear), then its centre and radius settled together by damped Gauss–Newton steps on the
/// points' distances.
fn sphere(s: &Samples) -> Option<Shape> {
    let (mut a, mut b) = ([[0.0f64; 4]; 4], [0.0f64; 4]);
    for &(p, w) in &s.points {
        let row = [p.x, p.y, p.z, 1.0];
        let rhs = -p.len2();
        for i in 0..4 {
            b[i] += w * row[i] * rhs;
            for j in 0..4 {
                a[i][j] += w * row[i] * row[j];
            }
        }
    }
    let d = solve_linear(a, b)?;
    let mut center = Vec3::new(-d[0] / 2.0, -d[1] / 2.0, -d[2] / 2.0);
    let squared = center.len2() - d[3];
    if !(squared.is_finite() && squared > 0.0) {
        return None;
    }
    let mut radius = squared.sqrt();
    let residual = |c: Vec3, r: f64| s.points.iter().map(|&(p, w)| w * (p.dist(c) - r).det_powi(2)).sum::<f64>();
    let mut cost = residual(center, radius);
    let mut lambda = 1e-3;
    for _ in 0..60 {
        let (mut h, mut g) = ([[0.0f64; 4]; 4], [0.0f64; 4]);
        for &(p, w) in &s.points {
            let Some(n) = (p - center).normalized() else { continue };
            let j = [-n.x, -n.y, -n.z, -1.0];
            let r = p.dist(center) - radius;
            for a in 0..4 {
                g[a] += w * r * j[a];
                for b in 0..4 {
                    h[a][b] += w * j[a] * j[b];
                }
            }
        }
        let mut accepted = false;
        for _ in 0..10 {
            let mut damped = h;
            for (a, row) in damped.iter_mut().enumerate() {
                row[a] += lambda * row[a].max(1e-12);
            }
            let Some(step) = solve_linear(damped, g.map(|x| -x)) else { break };
            let (next_center, next_radius) = (center + Vec3::new(step[0], step[1], step[2]), (radius + step[3]).max(1e-12));
            let next_cost = residual(next_center, next_radius);
            if next_cost.is_finite() && next_cost <= cost {
                let gain = cost - next_cost;
                (center, radius, cost) = (next_center, next_radius, next_cost);
                lambda = (lambda * 0.3).max(1e-12);
                accepted = gain > 1e-15 * cost.max(1e-300);
                break;
            }
            lambda *= 10.0;
        }
        if !accepted {
            break;
        }
    }
    (radius.is_finite() && radius > 0.0).then_some(Shape::Sphere { center, radius })
}

/// Damped Gauss–Newton (Levenberg–Marquardt) on the samples' distances from a shape of `N`
/// numbers: `row` gives a point's distance from the shape and its derivatives by the numbers,
/// `step` the shape changed by a step of them (`None` where that leaves no shape). Where it
/// settles, and the weighted mean square distance there.
fn settle<S: Copy, const N: usize>(
    s: &Samples,
    start: S,
    row: impl Fn(&S, Vec3) -> (f64, [f64; N]),
    step: impl Fn(&S, &[f64; N]) -> Option<S>,
) -> (S, f64) {
    let cost = |state: &S| -> f64 {
        s.points
            .iter()
            .map(|&(p, w)| {
                let r = row(state, p).0;
                w * r * r
            })
            .sum()
    };
    let (mut state, mut now) = (start, cost(&start));
    let mut lambda = 1e-3;
    for _ in 0..60 {
        let (mut h, mut g) = ([[0.0f64; N]; N], [0.0f64; N]);
        for &(p, w) in &s.points {
            let (r, j) = row(&state, p);
            if !(r.is_finite() && j.iter().all(|x| x.is_finite())) {
                continue;
            }
            for a in 0..N {
                g[a] += w * r * j[a];
                for b in 0..N {
                    h[a][b] += w * j[a] * j[b];
                }
            }
        }
        let mut accepted = false;
        for _ in 0..10 {
            let mut damped = h;
            for (a, row) in damped.iter_mut().enumerate() {
                row[a] += lambda * row[a].max(1e-12);
            }
            let Some(change) = solve_linear(damped, g.map(|x| -x)) else { break };
            let Some(next) = step(&state, &change) else {
                lambda *= 10.0;
                continue;
            };
            let next_cost = cost(&next);
            if next_cost.is_finite() && next_cost <= now {
                let gain = now - next_cost;
                (state, now) = (next, next_cost);
                lambda = (lambda * 0.3).max(1e-12);
                accepted = gain > 1e-15 * now.max(1e-300);
                break;
            }
            lambda *= 10.0;
        }
        if !accepted {
            break;
        }
    }
    (state, now)
}

/// A cone's numbers as they settle: its apex, its axis with two directions square to it (along
/// which the axis tips) and its half-angle.
#[derive(Clone, Copy)]
struct ConeState {
    apex: Vec3,
    axis: Vec3,
    half_angle: f64,
    e1: Vec3,
    e2: Vec3,
}

impl ConeState {
    fn new(apex: Vec3, axis: Vec3, half_angle: f64) -> Self {
        let (e1, e2) = in_plane(axis);
        ConeState { apex, axis, half_angle, e1, e2 }
    }
}

/// The direction square to the circle the normals' tips make on the unit sphere: a cone's normals
/// all lean the same way from its axis, so their tips lie in a plane square to it.
fn circle_of_normals(s: &Samples) -> Option<Vec3> {
    let mean = s.directions.iter().fold(Vec3::ZERO, |sum, n| sum + *n) / s.directions.len().max(1) as f64;
    let mut spread = [[0.0f64; 3]; 3];
    for n in &s.directions {
        let d = *n - mean;
        let d = [d.x, d.y, d.z];
        for (row, di) in spread.iter_mut().zip(d) {
            for (cell, dj) in row.iter_mut().zip(d) {
                *cell += di * dj;
            }
        }
    }
    let (_, axes) = solidcraft_geom::inertia::principal(&spread, 0.0)?;
    axes[0].normalized()
}

/// The cone of least squares: from each likely axis (square to the normals' spread, as a narrow
/// cone's; along it, as a wide one's; square to the circle of the normals' tips) the radius read
/// against the height along it is a line, whose slope is the half-angle and whose zero the apex;
/// all six numbers then settle together, and the closest is kept.
fn cone(s: &Samples) -> Option<Shape> {
    let (_, axes) = solidcraft_geom::inertia::principal(&s.normals, 0.0)?;
    let mut best: Option<(ConeState, f64)> = None;
    for axis in [Some(axes[0]), Some(axes[2]), circle_of_normals(s)].into_iter().flatten() {
        let Some(start) = axis.normalized().and_then(|axis| cone_start(s, axis)) else { continue };
        let (state, cost) = settle(s, start, cone_row, cone_step);
        if cost.is_finite() && best.is_none_or(|b| cost < b.1) {
            best = Some((state, cost));
        }
    }
    let (c, _) = best?;
    (c.half_angle > 0.0 && c.half_angle < FRAC_PI_2 && c.apex.is_finite()).then_some(Shape::Cone {
        apex: c.apex,
        axis: c.axis,
        half_angle: c.half_angle,
    })
}

/// A cone about `axis` through the circle the points make looking along it, from the line of
/// their radius against their height; `None` when the radius does not grow (a cylinder) or the
/// apex lies far off.
fn cone_start(s: &Samples, axis: Vec3) -> Option<ConeState> {
    let (u, v) = in_plane(axis);
    let (centre, _) = kasa(s.points.iter().map(|&(p, w)| ([p.dot(u), p.dot(v)], w)))?;
    let point = u * centre[0] + v * centre[1];
    let (mut sw, mut st, mut sr, mut stt, mut str) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(p, w) in &s.points {
        let d = p - point;
        let t = d.dot(axis);
        let rho = (d - axis * t).len();
        sw += w;
        st += w * t;
        sr += w * rho;
        stt += w * t * t;
        str += w * t * rho;
    }
    let denominator = sw * stt - st * st;
    if !(denominator > 0.0) {
        return None;
    }
    let slope = (sw * str - st * sr) / denominator;
    let offset = (sr - slope * st) / sw;
    // The axis turned the way the radius grows.
    let (axis, slope) = if slope < 0.0 { (-axis, -slope) } else { (axis, slope) };
    if !(slope > (0.2f64).to_radians().det_tan()) {
        return None;
    }
    let apex_t = -offset / slope;
    (apex_t.abs() < 1e4 * s.size.max(1e-9)).then(|| ConeState::new(point + axis * apex_t, axis, slope.det_atan().min(FRAC_PI_2 - 1e-3)))
}

fn cone_row(c: &ConeState, p: Vec3) -> (f64, [f64; 6]) {
    let v = p - c.apex;
    let t = v.dot(c.axis);
    let w = v - c.axis * t;
    let rho = w.len();
    let (sin, cos) = c.half_angle.det_sin_cos();
    let mut j = [0.0; 6];
    let to_apex = match w.normalized() {
        Some(n) => {
            j[0] = -cos * t * n.dot(c.e1) - sin * v.dot(c.e1);
            j[1] = -cos * t * n.dot(c.e2) - sin * v.dot(c.e2);
            -(n * cos - c.axis * sin)
        }
        None => {
            j[0] = -sin * v.dot(c.e1);
            j[1] = -sin * v.dot(c.e2);
            c.axis * sin
        }
    };
    (j[2], j[3], j[4]) = (to_apex.x, to_apex.y, to_apex.z);
    j[5] = -rho * sin - t * cos;
    (rho * cos - t * sin, j)
}

fn cone_step(c: &ConeState, step: &[f64; 6]) -> Option<ConeState> {
    let axis = (c.axis + c.e1 * step[0] + c.e2 * step[1]).normalized()?;
    let angle = (c.half_angle + step[5]).clamp(1e-3, FRAC_PI_2 - 1e-3);
    Some(ConeState::new(c.apex + Vec3::new(step[2], step[3], step[4]), axis, angle))
}

/// A torus's numbers as they settle.
#[derive(Clone, Copy)]
struct TorusState {
    center: Vec3,
    axis: Vec3,
    major: f64,
    minor: f64,
    e1: Vec3,
    e2: Vec3,
}

impl TorusState {
    fn new(center: Vec3, axis: Vec3, major: f64, minor: f64) -> Self {
        let (e1, e2) = in_plane(axis);
        TorusState { center, axis, major, minor, e1, e2 }
    }
}

/// The torus of least squares. For a tube radius tried (and each way the normals may point), the
/// points stepped back along their normals by it lie on the tube's middle circle: the radius whose
/// stepped points lie closest to a circle in space starts the solve (a sweep of 41 radii, then a
/// golden-section search between the best one's neighbours), and all seven numbers then settle.
fn torus(s: &Samples) -> Option<Shape> {
    let every = (s.points.len() / 2_000).max(1);
    let used: Vec<usize> = (0..s.points.len()).step_by(every).collect();
    if !(used.len() >= 8 && s.size > 0.0) {
        return None;
    }
    let weights: Vec<f64> = used.iter().map(|&i| s.points[i].1).collect();
    let circle = |minor: f64, sign: f64| -> Option<(TorusState, f64)> {
        let points: Vec<Vec3> = used.iter().map(|&i| s.points[i].0 - s.directions[i] * (sign * minor)).collect();
        let (center, axis, major, mean_square) = circle_in_space(&points, &weights)?;
        Some((TorusState::new(center, axis, major, minor), mean_square))
    };
    let mut best: Option<(TorusState, f64)> = None;
    for sign in [1.0, -1.0] {
        let (low, high) = ((s.size / 100.0).det_ln(), (3.0 * s.size).det_ln());
        let steps = 40;
        let width = (high - low) / f64::from(steps);
        let swept = (0..=steps)
            .filter_map(|k| {
                let r = low + width * f64::from(k);
                circle(r.det_exp(), sign).filter(|c| c.1.is_finite()).map(|c| (r, c.1))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((at, _)) = swept else { continue };
        let (mut a, mut b) = (at - width, at + width);
        let golden = (5.0f64.sqrt() - 1.0) / 2.0;
        let cost = |x: f64| circle(x.det_exp(), sign).map_or(f64::INFINITY, |c| c.1);
        let (mut c, mut d) = (b - golden * (b - a), a + golden * (b - a));
        let (mut fc, mut fd) = (cost(c), cost(d));
        for _ in 0..24 {
            if fc < fd {
                (b, d, fd) = (d, c, fc);
                c = b - golden * (b - a);
                fc = cost(c);
            } else {
                (a, c, fc) = (c, d, fd);
                d = a + golden * (b - a);
                fd = cost(d);
            }
        }
        let Some((start, _)) = circle(((a + b) / 2.0).det_exp(), sign) else { continue };
        if !(start.major < 1e4 * s.size && start.center.len() < 1e4 * s.size) {
            continue;
        }
        let (state, cost) = settle(s, start, torus_row, torus_step);
        if cost.is_finite() && best.is_none_or(|b| cost < b.1) {
            best = Some((state, cost));
        }
    }
    let (t, _) = best?;
    (t.minor > 0.0 && t.major.is_finite() && t.center.is_finite()).then_some(Shape::Torus {
        center: t.center,
        axis: t.axis,
        major: t.major,
        minor: t.minor,
    })
}

/// The plane weighted points spread in and the circle in it (Kåsa's): its centre, its unit axis,
/// its radius, and the points' weighted mean square distance from it. `None` for points in one
/// place or along a line.
fn circle_in_space(points: &[Vec3], weights: &[f64]) -> Option<(Vec3, Vec3, f64, f64)> {
    let total: f64 = weights.iter().sum();
    if !(total > 0.0) {
        return None;
    }
    let middle = points.iter().zip(weights).fold(Vec3::ZERO, |sum, (p, w)| sum + *p * *w) / total;
    let mut spread = [[0.0f64; 3]; 3];
    for (p, w) in points.iter().zip(weights) {
        let d = *p - middle;
        let d = [d.x, d.y, d.z];
        for (row, di) in spread.iter_mut().zip(d) {
            for (cell, dj) in row.iter_mut().zip(d) {
                *cell += w * di * dj;
            }
        }
    }
    let (values, axes) = solidcraft_geom::inertia::principal(&spread, 0.0)?;
    if !(values[2] > 0.0 && values[1] > 1e-9 * values[2]) {
        return None;
    }
    let axis = axes[0].normalized()?;
    let (u, v) = in_plane(axis);
    let (c, radius) = kasa(points.iter().zip(weights).map(|(p, w)| ([(*p - middle).dot(u), (*p - middle).dot(v)], *w)))?;
    let center = middle + u * c[0] + v * c[1];
    let square: f64 = points
        .iter()
        .zip(weights)
        .map(|(p, w)| {
            let d = *p - center;
            let t = d.dot(axis);
            let off = (d - axis * t).len() - radius;
            w * (off * off + t * t)
        })
        .sum();
    Some((center, axis, radius, square / total))
}

fn torus_row(c: &TorusState, p: Vec3) -> (f64, [f64; 7]) {
    let v = p - c.center;
    let t = v.dot(c.axis);
    let w = v - c.axis * t;
    let rho = w.len();
    let n = w.normalized().unwrap_or(c.e1);
    let q = rho - c.major;
    let tube = q.det_hypot(t);
    let mut j = [0.0; 7];
    if tube > 1e-300 {
        let m = (n * q + c.axis * t) / tube;
        j[0] = (-q * t * n.dot(c.e1) + t * v.dot(c.e1)) / tube;
        j[1] = (-q * t * n.dot(c.e2) + t * v.dot(c.e2)) / tube;
        (j[2], j[3], j[4]) = (-m.x, -m.y, -m.z);
        j[5] = -q / tube;
    }
    j[6] = -1.0;
    (tube - c.minor, j)
}

fn torus_step(c: &TorusState, step: &[f64; 7]) -> Option<TorusState> {
    let axis = (c.axis + c.e1 * step[0] + c.e2 * step[1]).normalized()?;
    Some(TorusState::new(c.center + Vec3::new(step[2], step[3], step[4]), axis, (c.major + step[5]).max(0.0), (c.minor + step[6]).max(1e-12)))
}

/// The circle that best fits weighted points on a plane (Kåsa's): its centre and radius.
pub(crate) fn kasa(points: impl Iterator<Item = ([f64; 2], f64)>) -> Option<([f64; 2], f64)> {
    let (mut a, mut b) = ([[0.0f64; 3]; 3], [0.0f64; 3]);
    for ([x, y], w) in points {
        let row = [x, y, 1.0];
        let rhs = -(x * x + y * y);
        for i in 0..3 {
            b[i] += w * row[i] * rhs;
            for j in 0..3 {
                a[i][j] += w * row[i] * row[j];
            }
        }
    }
    let d = crate::symmetry::solve3(&a, b)?;
    let centre = [-d[0] / 2.0, -d[1] / 2.0];
    let squared = centre[0] * centre[0] + centre[1] * centre[1] - d[2];
    (squared.is_finite() && squared > 0.0).then(|| (centre, squared.sqrt()))
}

/// The `N` × `N` system `a x = b` by Gaussian elimination with partial pivoting; `None` if singular.
fn solve_linear<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    for col in 0..N {
        let pivot = (col..N).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if !(a[pivot][col].abs() > 1e-300) {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let (pivot_row, pivot_b) = (a[col], b[col]);
        for (row, rhs) in a.iter_mut().zip(b.iter_mut()).skip(col + 1) {
            let f = row[col] / pivot_row[col];
            for (cell, p) in row.iter_mut().zip(pivot_row).skip(col) {
                *cell -= f * p;
            }
            *rhs -= f * pivot_b;
        }
    }
    let mut x = [0.0; N];
    for row in (0..N).rev() {
        let sum: f64 = (row + 1..N).map(|k| a[row][k] * x[k]).sum();
        x[row] = (b[row] - sum) / a[row][row];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// A vertex nearer the axis than this share of the region's farthest says nothing of how far round
/// the region goes: at a cone's tip the least noise puts it on any side.
const NEAR_AXIS: f64 = 0.1;

/// How well `shape` fits the region, and where its middle is.
fn summarize(scan: &Scan, triangles: Vec<usize>, shape: Shape) -> Result<Fitted, FitError> {
    let (mut area, mut sum, mut squares, mut count, mut max) = (0.0, Vec3::ZERO, 0.0, 0usize, 0.0f64);
    let mut along: (f64, f64) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut signed: (f64, f64) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut round: Vec<Vec3> = Vec::new();
    for &t in &triangles {
        let Some(corners) = scan.corners(t) else { continue };
        let [a, b, c] = corners;
        let w = (b - a).cross(c - a).len() / 2.0;
        area += w;
        sum += (a + b + c) * (w / 3.0);
        for p in corners {
            let d = shape.distance(p);
            squares += d * d;
            count += 1;
            max = max.max(d.abs());
            signed = (signed.0.min(d), signed.1.max(d));
            if let Shape::Cylinder { point: from, axis, .. } | Shape::Cone { apex: from, axis, .. } = shape {
                let s = (p - from).dot(axis);
                along = (along.0.min(s), along.1.max(s));
                round.push(p);
            }
        }
    }
    if !(area > 0.0 && count > 0) {
        return Err(FitError::NoFit);
    }
    let arc = match shape {
        Shape::Cylinder { point: from, axis, .. } | Shape::Cone { apex: from, axis, .. } => {
            let u = axis.any_perp().normalized().unwrap_or(Vec3::X);
            let off_axis = |p: Vec3| ((p - from) - axis * (p - from).dot(axis)).len();
            let least = NEAR_AXIS * round.iter().map(|&p| off_axis(p)).fold(0.0, f64::max);
            let telling = round.into_iter().filter(|&p| off_axis(p) > least);
            crate::pipe::angular_extent(telling, from, axis, u).map(|(start, end)| (end - start).clamp(0.0, 2.0 * PI))
        }
        _ => None,
    };
    let centre = sum / area;
    let cone_along = along;
    let (middle, half_length) = match shape {
        Shape::Plane { point, normal } => (centre - normal * (centre - point).dot(normal), 0.0),
        Shape::Cylinder { point, axis, .. } => (point + axis * ((along.0 + along.1) / 2.0), (along.1 - along.0) / 2.0),
        Shape::Sphere { center, .. } | Shape::Torus { center, .. } => (center, 0.0),
        Shape::Cone { apex, axis, .. } => {
            let (lo, hi) = cone_along;
            (apex + axis * ((lo + hi) / 2.0), (hi - lo) / 2.0)
        }
    };
    let form_error = signed.1 - signed.0;
    Ok(Fitted { shape, triangles, area, rms: (squares / count as f64).sqrt(), max, form_error, arc, middle, left_out: 0, half_length })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::nearest_triangle;
    use crate::test_meshes::{fine_cuboid, turned};

    /// A plate 60 × 40 × 8 with a round boss Ø 20 × 15 standing on it, both cut finely, turned and moved
    /// anywhere, with a little deterministic noise.
    fn plate_with_boss(noise: f64) -> (Vec<Vec3>, Vec<[u32; 3]>, Rigid) {
        let (mut positions, mut triangles) = fine_cuboid(Vec3::ZERO, Vec3::new(60.0, 40.0, 8.0), 20);
        let (sides, rows) = (96u32, 12u32);
        let base = positions.len() as u32;
        for k in 0..sides {
            let a = std::f64::consts::TAU * f64::from(k) / f64::from(sides);
            for j in 0..=rows {
                positions.push(Vec3::new(30.0 + 10.0 * a.det_cos(), 20.0 + 10.0 * a.det_sin(), 8.0 + 15.0 * f64::from(j) / f64::from(rows)));
            }
        }
        for k in 0..sides {
            let (a, b) = (base + k * (rows + 1), base + ((k + 1) % sides) * (rows + 1));
            for j in 0..rows {
                triangles.push([a + j, b + j, b + j + 1]);
                triangles.push([a + j, b + j + 1, a + j + 1]);
            }
        }
        for (i, p) in positions.iter_mut().enumerate() {
            let s = ((i as f64) * 12.9898).det_sin() * 43_758.545;
            *p += Vec3::new(0.0, 0.0, 1.0) * (noise * (s - s.floor() - 0.5));
        }
        let axis = Vec3::new(0.4, -0.2, 0.9).normalized().unwrap();
        let moved = turned(&positions, axis, 0.7, Vec3::new(-20.0, 55.0, 12.0));
        (moved, triangles, Rigid::turn(axis, 0.7))
    }

    use crate::place::Rigid;

    /// A click with no radius on a closed box means the side clicked (one surface cannot cover a
    /// box); on an open sheet, a bent one too, it means the whole sheet.
    #[test]
    fn a_click_on_a_part_that_wraps_round_means_the_side_facing_it() {
        let (p, t) = fine_cuboid(Vec3::ZERO, Vec3::new(40.0, 20.0, 10.0), 12);
        let scan = Scan::new(&p, &t);
        let at = Vec3::new(20.0, 10.0, 10.0);
        let seed = nearest_triangle(&scan, at).unwrap();
        let top = clicked_part(&scan, seed, at);
        assert!(!top.is_empty() && top.len() < t.len() / 2, "{} of {}", top.len(), t.len());
        for &k in &top {
            let [a, b, c] = scan.corners(k).unwrap();
            assert!((a.z - 10.0).abs() < 1e-9 && (b.z - 10.0).abs() < 1e-9 && (c.z - 10.0).abs() < 1e-9, "only the top");
        }
        // The box with its bottom left open is a tray turned over: it still wraps round.
        let open: Vec<[u32; 3]> =
            t.iter().copied().filter(|&[a, b, c]| !(p[a as usize].z == 0.0 && p[b as usize].z == 0.0 && p[c as usize].z == 0.0)).collect();
        let tray = Scan::new(&p, &open);
        let seed = nearest_triangle(&tray, at).unwrap();
        assert!(clicked_part(&tray, seed, at).len() < open.len() / 2);
        // A sheet bent through 120°: the whole of it.
        let n = 24u32;
        let at_ij = |i: u32, j: u32| {
            let a = f64::from(i) / f64::from(n) * 2.1 - 1.05;
            Vec3::new(20.0 * a.det_sin(), f64::from(j), 20.0 * (1.0 - a.det_cos()))
        };
        let mut sheet = Vec::new();
        let mut tris = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                sheet.push(at_ij(i, j));
            }
        }
        for j in 0..n {
            for i in 0..n {
                let k = j * (n + 1) + i;
                tris.push([k, k + 1, k + n + 2]);
                tris.push([k, k + n + 2, k + n + 1]);
            }
        }
        let bent = Scan::new(&sheet, &tris);
        let at = at_ij(2, 12);
        let seed = nearest_triangle(&bent, at).unwrap();
        assert_eq!(clicked_part(&bent, seed, at).len(), tris.len(), "a sheet is taken whole");
    }

    /// A ball R 12, half of it scanned, turned and moved anywhere: its centre and radius are found;
    /// a pick on a flat face is no sphere.
    #[test]
    fn a_sphere_fits_the_ball_picked() {
        let (rings, sides) = (24u32, 48u32);
        let mut positions = Vec::new();
        for i in 0..=rings {
            let polar = std::f64::consts::FRAC_PI_2 * f64::from(i) / f64::from(rings);
            for k in 0..sides {
                let a = std::f64::consts::TAU * f64::from(k) / f64::from(sides);
                positions.push(Vec3::new(12.0 * polar.det_sin() * a.det_cos(), 12.0 * polar.det_sin() * a.det_sin(), 12.0 * polar.det_cos()));
            }
        }
        let mut triangles = Vec::new();
        for i in 0..rings {
            for k in 0..sides {
                let (a, b) = (i * sides + k, i * sides + (k + 1) % sides);
                triangles.push([a, b, b + sides]);
                triangles.push([a, b + sides, a + sides]);
            }
        }
        let axis = Vec3::new(0.5, 0.1, -0.3).normalized().unwrap();
        let moved = turned(&positions, axis, 0.9, Vec3::new(40.0, -10.0, 7.0));
        let scan = Scan::new(&moved, &triangles);
        let seed = nearest_triangle(&scan, moved[(rings / 2 * sides) as usize]).unwrap();
        let fitted = fit(&scan, seed, Kind::Sphere, None).unwrap();
        let Shape::Sphere { center, radius } = fitted.shape else { panic!() };
        assert!((radius - 12.0).abs() < 0.05, "{radius}");
        assert!(center.dist(Vec3::new(40.0, -10.0, 7.0)) < 0.05, "{center:?}");

        let (positions, triangles, turn) = plate_with_boss(0.02);
        let scan = Scan::new(&positions, &triangles);
        let place = |p: Vec3| turn.turned(p) + Vec3::new(-20.0, 55.0, 12.0);
        let seed = nearest_triangle(&scan, place(Vec3::new(8.0, 8.0, 8.0))).unwrap();
        assert_eq!(fit(&scan, seed, Kind::Sphere, None), Err(FitError::NoFit));
    }

    /// A shaft R 150 × 40 long, picked on its wall: its first patch looks nearly flat, but it is
    /// found, not refused as a flat face.
    #[test]
    fn a_wide_shaft_is_not_taken_for_a_flat_face() {
        let (sides, rows) = (720u32, 8u32);
        let mut positions = Vec::new();
        for k in 0..sides {
            let a = std::f64::consts::TAU * f64::from(k) / f64::from(sides);
            for j in 0..=rows {
                positions.push(Vec3::new(150.0 * a.det_cos(), 150.0 * a.det_sin(), 40.0 * f64::from(j) / f64::from(rows)));
            }
        }
        let mut triangles = Vec::new();
        for k in 0..sides {
            let (a, b) = (k * (rows + 1), ((k + 1) % sides) * (rows + 1));
            for j in 0..rows {
                triangles.push([a + j, b + j, b + j + 1]);
                triangles.push([a + j, b + j + 1, a + j + 1]);
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let seed = nearest_triangle(&scan, Vec3::new(150.0, 0.0, 20.0)).unwrap();
        let fitted = fit(&scan, seed, Kind::Cylinder, None).unwrap();
        let Shape::Cylinder { radius, axis, .. } = fitted.shape else { panic!() };
        assert!((radius - 150.0).abs() < 0.01 && axis.z.abs() > 1.0 - 1e-9, "{radius} {axis:?}");
    }

    /// A turned part, turned and moved anywhere: a shaft R 20 from 0 to 20, a 45° chamfer of 5 to
    /// a face at 25, the other end rounded R 4 into a face at 0.
    fn turned_part() -> (Vec<Vec3>, Vec<[u32; 3]>, Rigid, Vec3) {
        use crate::test_meshes::{revolved, steps};
        let mut profile = vec![[-4.0, 0.0]];
        profile.extend(steps([-4.0, 1.0], [-4.0, 15.0], 14));
        // The round about (0, 16), R 4, from the face at −4 to the shaft.
        profile.extend((0..=16).map(|i| f64::from(i) / 16.0 * std::f64::consts::FRAC_PI_2).map(|a| [-4.0 * a.det_cos(), 16.0 + 4.0 * a.det_sin()]));
        profile.extend(steps([0.0, 20.0], [20.0, 20.0], 40).into_iter().skip(1));
        profile.extend(steps([20.0, 20.0], [25.0, 15.0], 12).into_iter().skip(1));
        profile.extend(steps([25.0, 15.0], [25.0, 1.0], 14).into_iter().skip(1));
        profile.push([25.0, 0.0]);
        let (positions, triangles) = revolved(&profile, 120, false);
        let axis = Vec3::new(0.3, 0.5, 0.8).normalized().unwrap();
        let shift = Vec3::new(14.0, -6.0, 30.0);
        (turned(&positions, axis, 1.1, shift), triangles, Rigid::turn(axis, 1.1), shift)
    }

    #[test]
    fn a_cone_fits_the_chamfer_picked() {
        let (positions, triangles, turn, shift) = turned_part();
        let scan = Scan::new(&positions, &triangles);
        let place = |p: Vec3| turn.turned(p) + shift;
        let seed = nearest_triangle(&scan, place(Vec3::new(17.5, 0.0, 22.5))).unwrap();
        let fitted = fit(&scan, seed, Kind::Cone, None).unwrap();
        let Shape::Cone { apex, axis, half_angle } = fitted.shape else { panic!() };
        // The chamfer's radius shrinks along +Z: its apex at z 40, on the axis.
        assert!((half_angle.to_degrees() - 45.0).abs() < 0.2, "{}", half_angle.to_degrees());
        assert!(apex.dist(place(Vec3::new(0.0, 0.0, 40.0))) < 0.2, "{apex:?}");
        assert!(axis.dot(turn.turned(-Vec3::Z)) > 1.0 - 1e-5, "{axis:?}");
        assert!(fitted.rms < 0.05, "{}", fitted.rms);
    }

    /// A 30° sector of a cone up to its tip, the tip's vertex 0.001 mm off to the far side (a
    /// scan's noise): the region goes 30° round, not as far as the tip happens to lie.
    #[test]
    fn a_cones_tip_does_not_widen_the_arc_it_reaches() {
        let (sides, rows, slope) = (6u32, 10u32, 30f64.to_radians().det_tan());
        let mut positions = vec![Vec3::new(-0.001, 0.0, 0.0)];
        for j in 1..=rows {
            for i in 0..=sides {
                let (z, a) = (f64::from(j), (f64::from(i) * 30.0 / f64::from(sides)).to_radians());
                positions.push(Vec3::new(z * slope * a.det_cos(), z * slope * a.det_sin(), z));
            }
        }
        let at = |i: u32, j: u32| 1 + (j - 1) * (sides + 1) + i;
        let mut triangles: Vec<[u32; 3]> = (0..sides).map(|i| [0, at(i + 1, 1), at(i, 1)]).collect();
        for j in 1..rows {
            for i in 0..sides {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let all: Vec<usize> = (0..triangles.len()).collect();
        let fitted = fit_region(&scan, &all, Kind::Cone).unwrap();
        let Shape::Cone { half_angle, .. } = fitted.shape else { panic!("{:?}", fitted.shape) };
        assert!((half_angle.to_degrees() - 30.0).abs() < 0.1, "{}", half_angle.to_degrees());
        let arc = fitted.arc.unwrap().to_degrees();
        assert!((arc - 30.0).abs() < 1.0, "{arc}");
    }

    /// Round the click on the chamfer, with the shaft and the end face within the radius: the cone
    /// is the chamfer's, grown no further than the radius, not one through all three. Fitted as
    /// it is, all the triangles within 12 mm give a cone far off the chamfer.
    #[test]
    fn a_cone_round_a_click_is_the_chamfer_within_the_radius() {
        let (positions, triangles, turn, shift) = turned_part();
        let scan = Scan::new(&positions, &triangles);
        let place = |p: Vec3| turn.turned(p) + shift;
        let at = place(Vec3::new(17.5, 0.0, 22.5));
        let seed = nearest_triangle(&scan, at).unwrap();
        let within = around(&scan, seed, at, 12.0);
        let whole = fit_region(&scan, &within, Kind::Cone).map_or(f64::INFINITY, |f| f.rms);
        assert!(whole > 0.5, "all of it as it is fits no cone well: {whole}");
        let fitted = fit_within(&scan, seed, Kind::Cone, None, &within).unwrap();
        let Shape::Cone { apex, half_angle, .. } = fitted.shape else { panic!() };
        assert!((half_angle.to_degrees() - 45.0).abs() < 0.2, "{}", half_angle.to_degrees());
        assert!(apex.dist(place(Vec3::new(0.0, 0.0, 40.0))) < 0.2, "{apex:?}");
        assert!(fitted.rms < 0.05, "{}", fitted.rms);
        assert!(fitted.triangles.iter().all(|t| within.contains(t)), "no further than the radius");
        // A radius tighter than the chamfer keeps to it.
        let small = around(&scan, seed, at, 3.0);
        let tight = fit_within(&scan, seed, Kind::Cone, None, &small).unwrap();
        assert!(tight.triangles.len() < fitted.triangles.len() && tight.triangles.iter().all(|t| small.contains(t)));
    }

    #[test]
    fn a_torus_fits_the_round_picked() {
        let (positions, triangles, turn, shift) = turned_part();
        let scan = Scan::new(&positions, &triangles);
        let place = |p: Vec3| turn.turned(p) + shift;
        let a = std::f64::consts::FRAC_PI_4;
        let seed = nearest_triangle(&scan, place(Vec3::new(16.0 + 4.0 * a.det_sin(), 0.0, -4.0 * a.det_cos()))).unwrap();
        // The round runs into the shaft and the face in tangency, and a pick's region takes a
        // strip or two of each (Find All takes the shaft and the face first).
        let fitted = fit(&scan, seed, Kind::Torus, None).unwrap();
        let Shape::Torus { center, axis, major, minor } = fitted.shape else { panic!() };
        assert!((minor - 4.0).abs() < 0.2, "{minor}");
        assert!((major - 16.0).abs() < 0.2, "{major}");
        assert!(center.dist(place(Vec3::ZERO)) < 0.2, "{center:?}");
        // On the round's own triangles alone it is exact.
        let true_round = Shape::Torus { center: place(Vec3::ZERO), axis: turn.turned(Vec3::Z), major: 16.0, minor: 4.0 };
        let own: Vec<usize> =
            fitted.triangles.iter().copied().filter(|&t| scan.corners(t).unwrap().iter().all(|p| true_round.distance(*p).abs() < 1e-6)).collect();
        let Some(Shape::Torus { major, minor, .. }) = shape_of(&scan, &own, Kind::Torus) else { panic!() };
        assert!((minor - 4.0).abs() < 1e-6 && (major - 16.0).abs() < 1e-6, "{major} {minor}");
        assert!(axis.dot(turn.turned(Vec3::Z)).abs() > 1.0 - 1e-5, "{axis:?}");
    }

    /// A whole ring (R30 round a 6 mm tube, 96 × 32 facets, its corners exactly on it) picked on
    /// its outside at the tolerance a dialog sends: the first fit off a small start is too rough to
    /// grow from at 0.1 mm, and it was refused as no torus; grown loose first, it fits exactly.
    #[test]
    fn a_whole_ring_fits_at_a_tight_tolerance() {
        let (n, m, major, minor) = (96u32, 32u32, 30.0, 6.0);
        let at = |i: u32, j: u32| {
            let (u, v) = (std::f64::consts::TAU * f64::from(i % n) / f64::from(n), std::f64::consts::TAU * f64::from(j % m) / f64::from(m));
            Vec3::new((major + minor * v.det_cos()) * u.det_cos(), (major + minor * v.det_cos()) * u.det_sin(), minor * v.det_sin())
        };
        let positions: Vec<Vec3> = (0..n).flat_map(|i| (0..m).map(move |j| (i, j))).map(|(i, j)| at(i, j)).collect();
        let id = |i: u32, j: u32| (i % n) * m + j % m;
        let triangles: Vec<[u32; 3]> = (0..n)
            .flat_map(|i| (0..m).flat_map(move |j| [[id(i, j), id(i + 1, j), id(i + 1, j + 1)], [id(i, j), id(i + 1, j + 1), id(i, j + 1)]]))
            .collect();
        let scan = Scan::new(&positions, &triangles);
        let seed = nearest_triangle(&scan, Vec3::new(0.0, -36.0, 0.0)).unwrap();
        let fitted = fit(&scan, seed, Kind::Torus, Some(0.1)).unwrap();
        let Shape::Torus { major: r, minor: t, .. } = fitted.shape else { panic!("{:?}", fitted.shape) };
        assert!((r - major).abs() < 0.05 && (t - minor).abs() < 0.05, "{r} {t}");
    }

    #[test]
    fn a_plane_fits_the_face_picked_and_stops_at_its_edges() {
        let (positions, triangles, turn) = plate_with_boss(0.02);
        let scan = Scan::new(&positions, &triangles);
        let place = |p: Vec3| turn.turned(p) + Vec3::new(-20.0, 55.0, 12.0);
        // A pick on the plate's top, away from the boss.
        let seed = nearest_triangle(&scan, place(Vec3::new(8.0, 8.0, 8.0))).unwrap();
        let fitted = fit(&scan, seed, Kind::Plane, None).unwrap();
        let Shape::Plane { normal, .. } = fitted.shape else { panic!() };
        assert!(normal.dot(turn.turned(Vec3::Z)).abs() > (0.05f64).to_radians().det_cos(), "{normal:?}");
        assert!(fitted.shape.distance(place(Vec3::new(50.0, 35.0, 8.0))).abs() < 0.01, "on the top");
        // The whole top, 60 × 40: the boss stands on it as a mesh of its own, so the top runs under it.
        let expected = 2400.0;
        assert!((fitted.area - expected).abs() < 0.03 * expected, "{} against {expected}", fitted.area);
        assert!(fitted.rms < 0.02, "{}", fitted.rms);
        // Its noise curves it a little everywhere, but it is no cylinder.
        assert_eq!(fit(&scan, seed, Kind::Cylinder, None), Err(FitError::NoFit));
    }

    /// A clean CAD mesh, every vertex on a rim or a corner: the noise round the pick reads as none,
    /// so the plane grows over the whole top at the default tolerance. Read from quadrics, each
    /// patch over the hole's rims read as millimetres of noise, and directions smoothed over three
    /// rings of long triangles leaned off the top; a click there was refused (holes.stl).
    #[test]
    fn a_plane_on_a_cad_mesh_takes_the_whole_face() {
        let (positions, triangles) = crate::test_meshes::holed_plate(40.0, 5.0, 8.0, 48);
        let scan = Scan::new(&positions, &triangles);
        let (noise, _) = noise_round(&scan, &edge_neighbours(&scan), &(0..scan.triangle_count()).collect::<Vec<_>>()).unwrap();
        assert!(noise < 0.01, "{noise}");
        for pick in [Vec3::new(14.0, 3.0, 5.0), Vec3::new(-17.0, -17.0, 5.0), Vec3::new(0.0, 12.0, 5.0)] {
            let seed = nearest_triangle(&scan, pick).unwrap();
            let fitted = fit(&scan, seed, Kind::Plane, None).unwrap_or_else(|e| panic!("{pick:?}: {e}"));
            // 40 × 40 less the 48-sided hole of radius 8.
            let expected = 1600.0 - 24.0 * 64.0 * (PI / 24.0).det_sin();
            assert!((fitted.area - expected).abs() < 1e-6 * expected, "{pick:?}: {} against {expected}", fitted.area);
            assert!(fitted.max < 1e-9, "{}", fitted.max);
        }
    }

    /// A noisy flat patch stored in 0.05 mm steps: over a quarter of its vertices are drawn by the
    /// rounding alone, but it was measured. Read as a CAD mesh's it had no noise, and a plane
    /// picked on it was refused.
    #[test]
    fn a_plane_fits_noise_stored_in_coarse_steps() {
        let (n, edge, sigma, step) = (40u32, 0.5, 0.1, 0.05);
        let mut seed = 7u64;
        let mut uniform = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut positions = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                let (u, v) = (uniform().max(1e-12), uniform());
                let gaussian = (-2.0 * u.det_ln()).sqrt() * (std::f64::consts::TAU * v).det_cos();
                let z = (sigma * gaussian / step).round() * step;
                positions.push(Vec3::new(f64::from(i) * edge, f64::from(j) * edge, z));
            }
        }
        let mut triangles = Vec::new();
        for j in 0..n {
            for i in 0..n {
                let k = j * (n + 1) + i;
                triangles.push([k, k + 1, k + n + 2]);
                triangles.push([k, k + n + 2, k + n + 1]);
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let all: Vec<usize> = (0..scan.triangle_count()).collect();
        let (noise, _) = noise_round(&scan, &edge_neighbours(&scan), &all).unwrap();
        assert!((0.7..=1.3).contains(&(noise / sigma)), "{noise}");
        let pick = nearest_triangle(&scan, Vec3::new(10.0, 10.0, 0.0)).unwrap();
        let fitted = fit(&scan, pick, Kind::Plane, None).unwrap();
        // Most of the 20 × 20 patch.
        assert!(fitted.area > 300.0, "{}", fitted.area);
    }

    /// The same plate turned off the axes and stored in single precision, as an STL has it: its
    /// faces on one plane differ by the rounding. Told apart only to the last bits it read as a
    /// noisy scan, and Fit Plane took only part of the face (1121 of 1400 mm² at the first pick).
    #[test]
    fn a_plane_on_a_tilted_cad_mesh_in_single_precision_takes_the_whole_face() {
        let (square, triangles) = crate::test_meshes::holed_plate(40.0, 5.0, 8.0, 48);
        let (axis, shift) = (Vec3::new(0.3, 0.5, 0.8).normalized().unwrap(), Vec3::new(23.0, -11.0, 17.0));
        let single = |v: f64| f64::from(v as f32);
        let positions: Vec<Vec3> =
            crate::test_meshes::turned(&square, axis, 0.7, shift).iter().map(|q| Vec3::new(single(q.x), single(q.y), single(q.z))).collect();
        let scan = Scan::new(&positions, &triangles);
        for pick in [Vec3::new(14.0, 3.0, 5.0), Vec3::new(-17.0, -17.0, 5.0), Vec3::new(0.0, 12.0, 5.0)] {
            let at = crate::test_meshes::turned(&[pick], axis, 0.7, shift)[0];
            let seed = nearest_triangle(&scan, at).unwrap();
            let fitted = fit(&scan, seed, Kind::Plane, None).unwrap_or_else(|e| panic!("{pick:?}: {e}"));
            // 40 × 40 less the 48-sided hole of radius 8.
            let expected = 1600.0 - 24.0 * 64.0 * (PI / 24.0).det_sin();
            assert!((fitted.area - expected).abs() < 1e-3 * expected, "{pick:?}: {} against {expected}", fitted.area);
            assert!(fitted.max < 1e-4, "{pick:?}: {}", fitted.max);
        }
    }

    /// A turned CAD part off the axes: on a patch at its step no vertex that is not drawn can be
    /// read. That says nothing of noise, and the patch stays a CAD mesh's; taken for noisy, the pick
    /// on its wall was refused.
    #[test]
    fn a_cad_patch_with_nothing_to_read_still_fits() {
        use crate::test_meshes::{revolved, steps, turned};
        let mut profile = vec![[0.0, 0.0]];
        profile.extend(steps([0.0, 8.0], [3.0, 8.0], 2));
        profile.extend(steps([3.0, 5.0], [6.0, 5.0], 2));
        profile.push([6.0, 0.0]);
        let (square, triangles) = revolved(&profile, 48, false);
        let single = |v: f64| f64::from(v as f32);
        let positions: Vec<Vec3> = turned(&square, Vec3::new(0.3, 0.5, 0.8).normalized().unwrap(), 0.7, Vec3::new(23.0, -11.0, 17.0))
            .iter()
            .map(|q| Vec3::new(single(q.x), single(q.y), single(q.z)))
            .collect();
        let scan = Scan::new(&positions, &triangles);
        let fitted = fit(&scan, 112, Kind::Cylinder, None).unwrap();
        assert!(fitted.area > 140.0, "{}", fitted.area);
    }

    #[test]
    fn a_cylinder_fits_the_boss_picked() {
        let (positions, triangles, turn) = plate_with_boss(0.0);
        let scan = Scan::new(&positions, &triangles);
        let place = |p: Vec3| turn.turned(p) + Vec3::new(-20.0, 55.0, 12.0);
        let seed = nearest_triangle(&scan, place(Vec3::new(40.0, 20.0, 15.0))).unwrap();
        let fitted = fit(&scan, seed, Kind::Cylinder, None).unwrap();
        let Shape::Cylinder { point, axis, radius } = fitted.shape else { panic!() };
        // A 96-sided boss: its circle of best fit lies between the corners' and the sides' radii.
        assert!((radius - 10.0).abs() < 0.01, "{radius}");
        assert!(axis.dot(turn.turned(Vec3::Z)).abs() > 1.0 - 1e-9, "{axis:?}");
        let on_axis = place(Vec3::new(30.0, 20.0, 0.0));
        assert!(((on_axis - point) - axis * (on_axis - point).dot(axis)).len() < 1e-6, "through the boss's middle");
        assert!((fitted.half_length - 7.5).abs() < 0.01, "{}", fitted.half_length);
        // The whole boss goes all the way round (less one side's 3.75°); its vertices are all on the
        // circle, so it has no form error.
        let arc = fitted.arc.unwrap().to_degrees();
        assert!(arc > 355.0 && arc <= 360.0, "{arc}");
        assert!(fitted.form_error < 1e-9, "{}", fitted.form_error);
        // Half of it, the triangles on one side of the axis: half way round.
        let side = turn.turned(Vec3::X);
        let half: Vec<usize> = fitted
            .triangles
            .iter()
            .copied()
            .filter(|&t| scan.corners(t).is_some_and(|[a, b, c]| ((a + b + c) / 3.0 - point).dot(side) > 0.0))
            .collect();
        let halved = fit_region(&scan, &half, Kind::Cylinder).unwrap();
        let arc = halved.arc.unwrap().to_degrees();
        assert!((arc - 180.0).abs() < 5.0, "{arc}");
        let plane = fit(&scan, nearest_triangle(&scan, place(Vec3::new(8.0, 8.0, 8.0))).unwrap(), Kind::Plane, None).unwrap();
        assert_eq!(plane.arc, None, "a plane has no axis to go round");
        assert!(plane.form_error < 1e-9, "{}", plane.form_error);
        // With noise of 0.1 mm from end to end across the plate, the top's form error is about all
        // of it: a little more, as the plane of best fit leans with the noise.
        let (positions, triangles, _) = plate_with_boss(0.1);
        let noisy = Scan::new(&positions, &triangles);
        let top = fit(&noisy, nearest_triangle(&noisy, place(Vec3::new(8.0, 8.0, 8.0))).unwrap(), Kind::Plane, None).unwrap();
        assert!(top.form_error > 0.08 && top.form_error < 0.12, "{}", top.form_error);
        assert!(top.form_error >= top.max, "the spread holds the largest distance either way");
        assert_eq!(
            fit(&scan, nearest_triangle(&scan, place(Vec3::new(8.0, 8.0, 8.0))).unwrap(), Kind::Cylinder, None),
            Err(FitError::NoFit),
            "a flat face has no axis"
        );
    }

    /// A wall shorter than the reach a fit starts from (a short boss Ø 11 × 4 on a wide disc, as a
    /// hole's wall in a plate): the start keeps to the wall, not the disc and the boss's top beyond
    /// its sharp edges, so a click on it fits the boss, at the scan's own tolerance and at a tight
    /// one, with a little noise.
    #[test]
    fn a_cylinder_fits_a_wall_shorter_than_its_start() {
        let mut profile: Vec<[f64; 2]> = (0..=49).map(|j| [0.0, 80.0 - 1.5 * f64::from(j)]).collect();
        profile.extend((0..=16).map(|j| [0.25 * f64::from(j), 5.5]));
        profile.extend((1..=9).map(|j| [4.0, 5.5 - 0.5 * f64::from(j)]));
        let (mut positions, triangles) = crate::test_meshes::revolved(&profile, 120, false);
        noisy(&mut positions, 0.01);
        let scan = Scan::new(&positions, &triangles);
        assert!(0.03 * scan.extent() > 4.0, "the start reaches past the wall");
        let seed = nearest_triangle(&scan, Vec3::new(5.5, 0.0, 2.0)).unwrap();
        for tolerance in [None, Some(0.1)] {
            let fitted = fit(&scan, seed, Kind::Cylinder, tolerance).unwrap_or_else(|e| panic!("{tolerance:?}: {e:?}"));
            let Shape::Cylinder { axis, radius, .. } = fitted.shape else { panic!("{:?}", fitted.shape) };
            assert!((radius - 5.5).abs() < 0.05 && axis.z.abs() > 1f64.to_radians().det_cos(), "{tolerance:?}: {radius} {axis:?}");
            assert!((fitted.half_length - 2.0).abs() < 0.3, "the whole wall: {}", fitted.half_length);
        }
    }

    /// A draw about as spread as a normal one of deviation 1: three uniform draws summed.
    fn draw(i: usize) -> f64 {
        let uniform = |k: usize| {
            let s = ((k as f64) * 12.9898 + 78.233).det_sin() * 43_758.545;
            s - s.floor() - 0.5
        };
        2.0 * (uniform(3 * i) + uniform(3 * i + 1) + uniform(3 * i + 2))
    }

    /// `positions` each moved by a noise of deviation `sigma` every way.
    fn noisy(positions: &mut [Vec3], sigma: f64) {
        for (i, p) in positions.iter_mut().enumerate() {
            *p += Vec3::new(draw(3 * i), draw(3 * i + 1), draw(3 * i + 2)) * sigma;
        }
    }

    /// A tube R 20, 30 long, scanned finely (edges about 0.7) with noise of a fifth of an edge, as a
    /// hand scanner's mesh comes before it is thinned: each triangle faces up to 20° or more off the
    /// tube. A cylinder picked on it takes nearly the whole tube, at its true radius, and a plane
    /// picked on a noisy plate the whole plate.
    #[test]
    fn a_noisy_fine_scan_is_fitted_whole() {
        let profile: Vec<[f64; 2]> = (0..=43).map(|j| [0.7 * f64::from(j), 20.0]).collect();
        let (mut positions, triangles) = crate::test_meshes::revolved(&profile, 180, false);
        noisy(&mut positions, 0.14);
        let scan = Scan::new(&positions, &triangles);
        let seed = nearest_triangle(&scan, Vec3::new(20.0, 0.0, 15.0)).unwrap();
        let fitted = fit(&scan, seed, Kind::Cylinder, None).unwrap();
        let Shape::Cylinder { axis, radius, .. } = fitted.shape else { panic!("{:?}", fitted.shape) };
        assert!((radius - 20.0).abs() < 0.05 && axis.z.abs() > 0.5f64.to_radians().det_cos(), "{radius} {axis:?}");
        assert!(fitted.triangles.len() > 9 * triangles.len() / 10, "{} of {}", fitted.triangles.len(), triangles.len());

        let n = 86u32;
        let mut positions: Vec<Vec3> = (0..=n).flat_map(|j| (0..=n).map(move |i| Vec3::new(0.7 * f64::from(i), 0.7 * f64::from(j), 0.0))).collect();
        let mut triangles = Vec::new();
        for j in 0..n {
            for i in 0..n {
                let k = j * (n + 1) + i;
                triangles.push([k, k + 1, k + n + 2]);
                triangles.push([k, k + n + 2, k + n + 1]);
            }
        }
        noisy(&mut positions, 0.14);
        let scan = Scan::new(&positions, &triangles);
        let seed = nearest_triangle(&scan, Vec3::new(30.0, 30.0, 0.0)).unwrap();
        let fitted = fit(&scan, seed, Kind::Plane, None).unwrap();
        let Shape::Plane { normal, .. } = fitted.shape else { panic!("{:?}", fitted.shape) };
        assert!(normal.z.abs() > 0.2f64.to_radians().det_cos(), "{normal:?}");
        assert!(fitted.triangles.len() > 9 * triangles.len() / 10, "{} of {}", fitted.triangles.len(), triangles.len());
    }
}

#[cfg(test)]
mod hole_wall_tests {
    use super::*;

    /// A strip of a hole's wall `sweep` radians round and `height` tall (radius 9.25 about Z), its
    /// radius wavy by `wave` mm, as a grid of triangles.
    fn wall_strip(sweep: f64, height: f64, wave: f64, seed: u64) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let (around, up) = (40u32, 24u32);
        let mut state = seed;
        let mut noise = || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((state >> 33) as f64 / f64::from(u32::MAX) - 0.5) * 2.0 * wave
        };
        let mut positions = Vec::new();
        for i in 0..=around {
            for j in 0..=up {
                let a = sweep * (f64::from(i) / f64::from(around) - 0.5);
                let r = 9.25 + noise();
                positions.push(Vec3::new(r * a.det_cos(), r * a.det_sin(), height * f64::from(j) / f64::from(up)));
            }
        }
        let at = |i: u32, j: u32| i * (up + 1) + j;
        let mut triangles = Vec::new();
        for i in 0..around {
            for j in 0..up {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        (positions, triangles)
    }

    /// A strip of a stud hole's wall seen in part (20° to 60° round, 4 to 15 mm deep, its radius
    /// rough by up to 0.1 mm) fits a cylinder along the hole, or none: never one lying sideways
    /// across it (a car wheel's stud hole, 2026-11-29: an axis along Y, Ø 16.5 or 11.8 for 18.5).
    #[test]
    fn a_strip_of_a_holes_wall_fits_along_the_hole_or_not_at_all() {
        let mut fitted = 0;
        for (k, (sweep, height, wave)) in
            [(20.0f64, 4.0, 0.05), (30.0, 6.0, 0.1), (40.0, 15.0, 0.05), (60.0, 10.0, 0.1), (25.0, 15.0, 0.1), (45.0, 4.0, 0.05)]
                .into_iter()
                .enumerate()
        {
            let (positions, triangles) = wall_strip(sweep.to_radians(), height, wave, 7 + k as u64);
            let scan = Scan::new(&positions, &triangles);
            let all: Vec<usize> = (0..scan.triangle_count()).collect();
            if let Ok(f) = fit_region(&scan, &all, Kind::Cylinder) {
                let Shape::Cylinder { axis, radius, .. } = f.shape else { panic!("a cylinder") };
                assert!(axis.dot(Vec3::Z).abs() > 2f64.to_radians().det_cos(), "{sweep}° × {height} mm: axis {axis:?}, radius {radius}");
                fitted += 1;
            }
        }
        assert!(fitted >= 3, "the wider strips fit: {fitted}");
    }

    /// A wheel's lug hole: Ø 18.5 and 4 mm of straight wall under a tapered seat (to Ø 42 over
    /// 8 mm) in a hub 12 mm thick, tilted and moved off the origin. Read off cuts at a point on
    /// its wall, the hole is a cylinder along its own axis, its diameter 18.5; grown round the
    /// click, it is refused, never fitted lying sideways.
    #[test]
    fn a_short_hole_under_a_tapered_seat_is_read_off_cuts_along_its_axis() {
        use crate::test_meshes::{revolved, turned};
        let profile = [[0.0, 9.25], [0.0, 35.0], [12.0, 35.0], [12.0, 21.0], [4.0, 9.25]];
        let (positions, triangles) = revolved(&profile, 128, true);
        let tilt = Vec3::new(1.0, 2.0, 0.5).normalized().unwrap();
        let shift = Vec3::new(40.0, -12.0, 7.0);
        let positions = turned(&positions, tilt, 0.6, shift);
        let place = |p: Vec3| turned(&[p], tilt, 0.6, shift)[0];
        let axis = (place(Vec3::Z) - place(Vec3::ZERO)).normalized().unwrap();
        let scan = Scan::new(&positions, &triangles);
        let at = place(Vec3::new(9.25, 0.0, 2.0));
        let read = hole_by_sections(&scan, at, 0.05).expect("the hole");
        let Shape::Cylinder { axis: got, radius, point } = read.shape else { panic!("a cylinder") };
        assert!(got.dot(axis).abs() > 0.5f64.to_radians().det_cos(), "axis {got:?} against {axis:?}");
        assert!((radius - 9.25).abs() < 0.05, "radius {radius}");
        let off = (point - shift) - axis * (point - shift).dot(axis);
        assert!(off.len() < 0.05, "the axis passes {off:?} off the hole's");
        if let Ok(grown) = fit(&scan, crate::base::nearest_triangle(&scan, at).unwrap(), Kind::Cylinder, None) {
            let Shape::Cylinder { axis: grown, .. } = grown.shape else { panic!("a cylinder") };
            assert!(grown.dot(axis).abs() > 2f64.to_radians().det_cos(), "grown sideways: {grown:?}");
        }
    }
}

#[cfg(test)]
mod hold_tests {
    use super::*;

    /// A tube of `radius` about Z, 30 mm long, its points `noise` mm off at random.
    fn tube(radius: f64, noise: f64) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let (sides, rows) = (72u32, 15u32);
        let mut positions = Vec::new();
        for k in 0..sides {
            let a = std::f64::consts::TAU * f64::from(k) / f64::from(sides);
            for j in 0..=rows {
                let s = (f64::from(k * 31 + j) * 12.9898).det_sin() * 43_758.545;
                let r = radius + noise * (s - s.floor() - 0.5);
                positions.push(Vec3::new(r * a.det_cos(), r * a.det_sin(), 30.0 * f64::from(j) / f64::from(rows)));
            }
        }
        let mut triangles = Vec::new();
        for k in 0..sides {
            let (a, b) = (k * (rows + 1), ((k + 1) % sides) * (rows + 1));
            for j in 0..rows {
                triangles.push([a + j, b + j, b + j + 1]);
                triangles.push([a + j, b + j + 1, a + j + 1]);
            }
        }
        (positions, triangles)
    }

    #[test]
    fn a_typed_radius_is_kept_and_the_fit_says_how_far_the_scan_lies_from_it() {
        let (p, t) = tube(10.0, 0.02);
        let scan = Scan::new(&p, &t);
        let all: Vec<usize> = (0..t.len()).collect();
        let free = fit_region(&scan, &all, Kind::Cylinder).unwrap();
        let held = refit_held(&scan, &all, &free.shape, &Hold { radius: Some(10.5), ..Hold::default() }).unwrap();
        let Shape::Cylinder { radius, axis, .. } = held.shape else { panic!("{:?}", held.shape) };
        assert_eq!(radius, 10.5);
        assert!(axis.dot(Vec3::Z).abs() > 0.9999, "{axis:?}");
        assert!((held.rms - 0.5).abs() < 0.02 && held.rms > free.rms, "{} against {}", held.rms, free.rms);
        let back = refit_held(&scan, &all, &held.shape, &Hold { radius: Some(10.0), ..Hold::default() }).unwrap();
        assert!(back.rms < 0.02, "{}", back.rms);
    }

    #[test]
    fn a_typed_axis_is_kept_and_the_radius_settles_to_it() {
        let (p, t) = tube(8.0, 0.0);
        let scan = Scan::new(&p, &t);
        let all: Vec<usize> = (0..t.len()).collect();
        let free = fit_region(&scan, &all, Kind::Cylinder).unwrap();
        let tilted = Vec3::new(0.0, 0.05, 1.0).normalized().unwrap();
        let held = refit_held(&scan, &all, &free.shape, &Hold { axis: Some(-tilted), ..Hold::default() }).unwrap();
        let Shape::Cylinder { axis, .. } = held.shape else { panic!() };
        assert!(axis.dot(tilted).abs() > 1.0 - 1e-12, "{axis:?}");
        assert!(held.rms > free.rms);
        assert!(Hold { radius: Some(1.0), ..Hold::default() }.not_of(Kind::Plane) == vec!["radius"]);
        assert!(Hold { axis: Some(Vec3::Z), ..Hold::default() }.not_of(Kind::Sphere) == vec!["axis"]);
    }

    #[test]
    fn a_plane_faces_the_way_typed_through_the_region_middle() {
        let p = vec![Vec3::new(0.0, 0.0, 1.0), Vec3::new(10.0, 0.0, 1.0), Vec3::new(10.0, 10.0, 1.0), Vec3::new(0.0, 10.0, 1.0)];
        let t = vec![[0, 1, 2], [0, 2, 3], [0, 1, 3]];
        let scan = Scan::new(&p, &t);
        let free = fit_region(&scan, &[0, 1, 2], Kind::Plane).unwrap();
        let held = refit_held(&scan, &[0, 1, 2], &free.shape, &Hold { axis: Some(Vec3::new(0.0, 0.0, 2.0)), ..Hold::default() }).unwrap();
        let Shape::Plane { point, normal } = held.shape else { panic!() };
        assert!(normal.dot(Vec3::Z).abs() > 1.0 - 1e-12 && (point.z - 1.0).abs() < 1e-9 && held.rms < 1e-9);
    }
}
