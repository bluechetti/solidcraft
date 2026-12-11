//! Coil from Scan's reading: a coil spring (a wire wound round an axis as it climbs) is read off the
//! pieces Find All fits to it: short stretches of a helix fit tori alike (the wire's radius, the
//! coil's), each leaning by the helix's angle, centred on one axis. The axis is their mean; the
//! pitch is the climb per turn that lines every point of the wire up on one helix (searched over
//! the points' angles round the axis and heights along it); the turns are as many as the scan's
//! height holds.

use cad_geom::det::DetMath as _;
use std::collections::BTreeSet;
use std::f64::consts::{PI, TAU};

use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;

use crate::fit::Shape;
use crate::hole_form::snapped;
use crate::in_plane;
use crate::reconstruct::Face;

/// Tori this near alike in either radius (a share) are pieces of one coil.
const ALIKE: f64 = 0.05;
/// The fewest tori a coil is read from, and the least share of the shapes' area they cover.
const LEAST_PIECES: usize = 4;
const LEAST_SHARE: f64 = 0.6;
/// A torus whose axis is further than this from the coil's (a cosine, about 25°) is no piece.
const LEANS: f64 = 0.9;
/// Steps the pitch is searched in, and the most points it is searched with.
const PITCH_STEPS: usize = 600;
const MOST_POINTS: usize = 20_000;
/// How tightly the points must line up on one helix for a coil to be read: the length of their
/// mean phase (1 for all on one line; points round a wire half a pitch thick, all on one helix,
/// give about 0.2 to 0.5; points that line up on no helix, about none).
const LEAST_LINED_UP: f64 = 0.15;

/// A coil spring as Coil makes one.
#[derive(Clone, Debug, PartialEq)]
pub struct Coil {
    /// On the axis at the height the wire's centre starts at, and the unit direction it climbs.
    pub base: Vec3,
    pub axis: Vec3,
    /// From the axis toward where the wire's centre starts (unit, square to the axis).
    pub start: Vec3,
    /// The coil's diameter (to the wire's centre) and the wire's.
    pub diameter: f64,
    pub wire: f64,
    /// The climb per turn, and how many turns.
    pub pitch: f64,
    pub turns: f64,
    /// Turning clockwise about `axis` as it climbs (a left-hand coil).
    pub clockwise: bool,
    pub faces: BTreeSet<usize>,
}

fn unit(v: Vec3) -> Vec3 {
    v.normalized().unwrap_or(Vec3::ZERO)
}

/// The coil the tori among `faces` make, if they make one; `points` gives a face's points.
pub fn read(faces: &[Face], points: &dyn Fn(usize) -> Vec<Vec3>, tolerance: f64) -> Option<Coil> {
    let tori: Vec<(usize, Vec3, Vec3, f64, f64)> = faces
        .iter()
        .enumerate()
        .filter(|(_, f)| f.area > 0.0)
        .filter_map(|(k, f)| match f.shape {
            Shape::Torus { center, axis, major, minor } if major > minor => Some((k, center, unit(axis), major, minor)),
            _ => None,
        })
        .collect();
    if tori.len() < LEAST_PIECES {
        return None;
    }
    // The most common torus, by area: the others alike with it.
    let largest = tori.iter().max_by(|a, b| faces[a.0].area.total_cmp(&faces[b.0].area))?;
    let (major, minor) = (largest.3, largest.4);
    let mut lean = largest.2;
    let alike: Vec<&(usize, Vec3, Vec3, f64, f64)> = tori
        .iter()
        .filter(|t| (t.3 - major).abs() <= ALIKE * major && (t.4 - minor).abs() <= ALIKE * minor + tolerance && t.2.dot(lean).abs() >= LEANS)
        .collect();
    if alike.len() < LEAST_PIECES {
        return None;
    }
    let total: f64 = faces.iter().map(|f| f.area).sum();
    let covered: f64 = alike.iter().map(|t| faces[t.0].area).sum();
    if covered < LEAST_SHARE * total {
        return None;
    }
    // The axis: the pieces' axes turned one way and averaged (their leans cancel round a turn),
    // through their centres' middle.
    let mut sum = Vec3::ZERO;
    for t in &alike {
        sum += if t.2.dot(lean) < 0.0 { -t.2 } else { t.2 };
    }
    lean = unit(sum);
    let middle = alike.iter().fold(Vec3::ZERO, |s, t| s + t.1) / alike.len() as f64;
    let axis = lean;
    let (u, v) = in_plane(axis);
    let mut wire_points: Vec<Vec3> = alike.iter().flat_map(|t| points(t.0)).collect();
    if wire_points.len() > MOST_POINTS {
        let step = wire_points.len() / MOST_POINTS + 1;
        wire_points = wire_points.into_iter().step_by(step).collect();
    }
    if wire_points.len() < 50 {
        return None;
    }
    // The axis through the middle of the points round it (the tori's centres are pulled by their
    // lean): a circle fitted to them seen along the axis.
    let flat: Vec<(f64, f64)> = wire_points.iter().map(|p| ((*p - middle).dot(u), (*p - middle).dot(v))).collect();
    let (cx, cy) = circle_centre(&flat)?;
    let centre = middle + u * cx + v * cy;
    let samples: Vec<(f64, f64)> = wire_points
        .iter()
        .map(|p| {
            let d = *p - centre;
            (d.dot(v).det_atan2(d.dot(u)), d.dot(axis))
        })
        .collect();
    let (low, high) = samples.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), s| (l.min(s.1), h.max(s.1)));
    // The pitch the lean says, then searched about it (both hands) for the one that lines the
    // points up best on one helix.
    let leaning: f64 = alike.iter().map(|t| t.2.dot(axis).abs().clamp(-1.0, 1.0).det_acos()).sum::<f64>() / alike.len() as f64;
    let guess = (TAU * major * leaning.det_tan()).max(2.0 * minor);
    let lined_up = |pitch: f64| {
        let (mut c, mut s) = (0.0, 0.0);
        for &(theta, h) in &samples {
            let phase = TAU * h / pitch - theta;
            c += phase.det_cos();
            s += phase.det_sin();
        }
        ((c * c + s * s).sqrt() / samples.len() as f64, s.det_atan2(c))
    };
    let mut best = (0.0, 0.0, 0.0);
    for hand in [1.0, -1.0] {
        for k in 0..=PITCH_STEPS {
            let pitch = hand * guess * (0.5 + 1.5 * k as f64 / PITCH_STEPS as f64);
            let (r, phase) = lined_up(pitch);
            if r > best.0 {
                best = (r, pitch, phase);
            }
        }
    }
    // Refined about the best step.
    let step = guess * 1.5 / PITCH_STEPS as f64;
    for k in -50..=50 {
        let pitch = best.1 + step * f64::from(k) / 50.0;
        let (r, phase) = lined_up(pitch);
        if r > best.0 {
            best = (r, pitch, phase);
        }
    }
    let (strength, coarse, coarse_phase) = best;
    if strength < LEAST_LINED_UP || coarse == 0.0 {
        return None;
    }
    // Refined on the pieces: each piece's middle (its points' mean height, at their mean angle)
    // lies on the wire's centre line, the angle unwound by the coarse helix; a line through them
    // climbs by the pitch a turn.
    let mids: Vec<(f64, f64)> = alike
        .iter()
        .filter_map(|t| {
            let ps = points(t.0);
            if ps.is_empty() {
                return None;
            }
            let (mut c, mut s, mut h) = (0.0, 0.0, 0.0);
            for p in &ps {
                let d = *p - centre;
                let a = d.dot(v).det_atan2(d.dot(u));
                c += a.det_cos();
                s += a.det_sin();
                h += d.dot(axis);
            }
            let h = h / ps.len() as f64;
            let theta = s.det_atan2(c);
            let expected = TAU * h / coarse - coarse_phase;
            Some((theta + TAU * ((expected - theta) / TAU).round(), h))
        })
        .collect();
    let (pitch, phase) = match line_through(&mids) {
        // h = a + b θ: a turn climbs 2π b; the phase is 2π a / pitch.
        Some((a, b)) if b != 0.0 && (TAU * b / coarse - 1.0).abs() < 0.25 => (TAU * b, TAU * a / (TAU * b)),
        _ => (coarse, coarse_phase),
    };
    let clockwise = pitch < 0.0;
    let wire = snapped(2.0 * minor, (0.01 * 2.0 * minor).max(0.25 * tolerance));
    let diameter = snapped(2.0 * major, 0.01 * 2.0 * major);
    let climb = snapped(pitch.abs(), 0.01 * pitch.abs());
    let r = 0.5 * wire;
    let start_height = low + r;
    let turns = ((high - low - wire) / pitch.abs() * 4.0).round() / 4.0;
    if !(turns > 0.0) {
        return None;
    }
    // On the helix, 2π h / pitch − θ = phase: the angle the wire starts at, at the start height.
    let theta = TAU * start_height / pitch - phase;
    let start = unit(u * theta.det_cos() + v * theta.det_sin());
    let base = centre + axis * start_height;
    Some(Coil { base, axis, start, diameter, wire, pitch: climb, turns, clockwise, faces: alike.iter().map(|t| t.0).collect() })
        .filter(|c| c.diameter > c.wire && (c.turns * PI).is_finite())
}

/// The surface the scan's normals say a rigid motion sweeps, read from them alone (Pottmann and
/// Randrup, "Rotational and helical surface approximation for reverse engineering", 1998): a surface
/// swept by a motion has every normal square to the motion's velocity there, v(p) = c̄ + c × p, so
/// (c̄ · n + c · (p × n)) = 0 at every point p with normal n. The least squares c (unit) and c̄ are
/// the smallest eigenvector of a 6 × 6 problem, reduced to 3 × 3 by solving for c̄. The motion's
/// axis runs along c through c × c̄ (from where the points were measured), and it climbs c · c̄ a
/// radian: 0 is a turn (a surface of revolution), large is a slide (an extrusion).
/// `samples` are (point, unit normal, weight). Returns (a point on the axis, its unit direction,
/// the climb per turn, and the share of the weight whose normal lies within [`MOTION_FITS`] of
/// square to the motion's velocity there). `None` for too few samples or a singular problem.
pub fn motion(samples: &[(Vec3, Vec3, f64)]) -> Option<(Vec3, Vec3, f64, f64)> {
    if samples.len() < 12 {
        return None;
    }
    let total: f64 = samples.iter().map(|s| s.2).sum();
    if !(total > 0.0) {
        return None;
    }
    // Measured from the middle and in units of the samples' spread, for a problem that is well
    // conditioned whatever the part's place and size.
    let middle = samples.iter().fold(Vec3::ZERO, |m, s| m + s.0 * s.2) / total;
    let size = (samples.iter().map(|s| (s.0 - middle).dot(s.0 - middle) * s.2).sum::<f64>() / total).sqrt();
    if !(size > 0.0) {
        return None;
    }
    // M = Σ w g gᵀ, g = (p × n, n): blocks A (c c), B (c c̄), C (c̄ c̄).
    let (mut a, mut b, mut c) = ([[0.0f64; 3]; 3], [[0.0f64; 3]; 3], [[0.0f64; 3]; 3]);
    for &(p, n, w) in samples {
        let q = (p - middle) / size;
        let m = q.cross(n);
        let (mv, nv) = ([m.x, m.y, m.z], [n.x, n.y, n.z]);
        for i in 0..3 {
            for j in 0..3 {
                a[i][j] += w * mv[i] * mv[j];
                b[i][j] += w * mv[i] * nv[j];
                c[i][j] += w * nv[i] * nv[j];
            }
        }
    }
    let ci = inverse3(&c)?;
    // c̄ = −C⁻¹ Bᵀ c, so the reduced matrix is A − B C⁻¹ Bᵀ.
    let mut reduced = a;
    for i in 0..3 {
        for j in 0..3 {
            let mut sum = 0.0;
            for k in 0..3 {
                for l in 0..3 {
                    sum += b[i][k] * ci[k][l] * b[j][l];
                }
            }
            reduced[i][j] -= sum;
        }
    }
    let (_, axes) = solidcraft_geom::inertia::principal(&reduced, 0.0)?;
    let dir = axes[0].normalized()?;
    let cv = [dir.x, dir.y, dir.z];
    let mut bar = [0.0f64; 3];
    for (i, slot) in bar.iter_mut().enumerate() {
        for k in 0..3 {
            for l in 0..3 {
                *slot -= ci[i][k] * b[l][k] * cv[l];
            }
        }
    }
    let cbar = Vec3::new(bar[0], bar[1], bar[2]);
    // Back in mm: a point on the axis, and the climb a radian.
    let point = middle + dir.cross(cbar) * size;
    let climb = dir.dot(cbar) * size;
    let fits: f64 = samples
        .iter()
        .filter(|&&(p, n, _)| {
            let q = (p - middle) / size;
            let v = cbar + dir.cross(q);
            let len = v.len();
            len > 0.0 && (v.dot(n) / len).abs() <= MOTION_FITS
        })
        .map(|s| s.2)
        .sum();
    (point.x.is_finite() && climb.is_finite()).then_some((point, dir, TAU * climb, fits / total))
}

/// A screw thread on a shank or in a bore: its flanks swept by one helical motion about the axis
/// of a cylinder of the part's, as deep as a thread's teeth are for its pitch.
#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    /// A point on the axis and its unit direction; heights are measured from the point along it.
    pub point: Vec3,
    pub axis: Vec3,
    /// The climb per turn, and whether it is right-handed (climbs along `axis` turning
    /// anticlockwise about it).
    pub pitch: f64,
    pub right: bool,
    /// The diameters over the crests and at the roots.
    pub major: f64,
    pub minor: f64,
    /// How far along the axis the teeth run, least and most.
    pub from: f64,
    pub to: f64,
    /// In a bore (the material round the teeth) rather than on a shank.
    pub internal: bool,
    /// Where round the axis its teeth lie ([`helix_phase`] of the flanks' points).
    pub phase: f64,
    /// The faces of its flanks.
    pub faces: BTreeSet<usize>,
}

/// Where round a thread's axis (through `point` along `axis`) the teeth stand whose flanks the
/// triangles `samples` (each its middle and its area) lie on, as an angle: the circular mean, by
/// area, of `2π h / pitch − θ` (`+ θ` for a left hand) over those between a quarter and three
/// quarters of the teeth's depth (each flank's middle), `h` and `θ` the height along the axis and
/// the angle round it, in the frame [`in_plane`] gives the axis. By area, not by point: a CAD
/// mesh's vertices bunch where its flanks curve, and counted one each they moved the mean by
/// 0.6 rad from a scan's of the same thread. Two threads of one pitch and hand whose phases differ
/// by `φ` are one turned by `φ` about the axis. `None` for too few samples there.
pub fn helix_phase(samples: &[(Vec3, f64)], point: Vec3, axis: Vec3, pitch: f64, right: bool, root: f64, crest: f64) -> Option<f64> {
    let (u, v) = in_plane(axis);
    let (low, high) = (root + 0.25 * (crest - root), root + 0.75 * (crest - root));
    let way = if right { 1.0 } else { -1.0 };
    let (mut cs, mut sn, mut n) = (0.0, 0.0, 0usize);
    for &(q, w) in samples {
        let d = q - point;
        let h = d.dot(axis);
        let r = d - axis * h;
        let radius = r.len();
        if !(radius >= low && radius <= high && w > 0.0) {
            continue;
        }
        let phase = TAU * h / pitch - way * r.dot(v).det_atan2(r.dot(u));
        cs += w * phase.det_cos();
        sn += w * phase.det_sin();
        n += 1;
    }
    (n >= 12 && (cs * cs + sn * sn).sqrt() > 0.0).then(|| sn.det_atan2(cs))
}

/// Where round a thread's axis the crests of its teeth stand, read from points `samples` (each a
/// point and its weight) on the thread's surface: the angle of the first harmonic, along the
/// helix's `2π h / pitch − θ` (`+ θ` for a left hand), of how far each lies past the middle of
/// the teeth's depth, over the points from a little below the root to a little past the crest.
/// [`helix_phase`] averages the flanks alone, and on a 60° thread their two sides nearly cancel,
/// so how a surface is sampled turns its answer: on an M10 x 1.5 blank cut as the thread a scan
/// was made from, it read the blank's facets 0.42 rad from the scan; this reads the facets, and
/// exact points on the blank, within 0.02 rad of it. Here the crests pull one way and the roots
/// the other.
/// `None` for too few points there.
pub fn tooth_phase(samples: &[(Vec3, f64)], point: Vec3, axis: Vec3, pitch: f64, right: bool, root: f64, crest: f64) -> Option<f64> {
    let (u, v) = in_plane(axis);
    let depth = crest - root;
    let (middle, low, high) = (0.5 * (root + crest), root - TOOTH_BAND * depth, crest + TOOTH_BAND * depth);
    let way = if right { 1.0 } else { -1.0 };
    let (mut cs, mut sn, mut n) = (0.0, 0.0, 0usize);
    for &(q, w) in samples {
        let d = q - point;
        let h = d.dot(axis);
        let r = d - axis * h;
        let radius = r.len();
        if !(radius >= low && radius <= high && w > 0.0) {
            continue;
        }
        let phase = TAU * h / pitch - way * r.dot(v).det_atan2(r.dot(u));
        let pull = w * (radius - middle);
        cs += pull * phase.det_cos();
        sn += pull * phase.det_sin();
        n += 1;
    }
    (n >= 12 && (cs * cs + sn * sn).sqrt() > 0.0).then(|| sn.det_atan2(cs))
}

/// How far below a thread's root and past its crest, as a share of its depth, [`tooth_phase`]
/// still takes a point: the root and crest a fit reads are a little off the surface's.
const TOOTH_BAND: f64 = 0.25;

/// Each triangle of a mesh as its middle and its area, for [`helix_phase`].
pub fn triangle_samples(positions: &[Vec3], triangles: &[[u32; 3]]) -> Vec<(Vec3, f64)> {
    triangles
        .iter()
        .filter_map(|t| {
            let [a, b, c] = t.map(|k| positions.get(k as usize).copied());
            let (a, b, c) = (a?, b?, c?);
            Some(((a + b + c) / 3.0, (b - a).cross(c - a).len() / 2.0))
        })
        .collect()
}

/// Rounds of fitting the motion again to the samples it fits.
const THREAD_REFITS: usize = 4;
/// The share of the pieces read as a thread's flanks that must fit one helical motion: half (the
/// rest the teeth's run-out, the chamfer they start from, pieces joined across a crest).
const LEAST_THREAD_SHARE: f64 = 0.5;
/// The fewest turns a thread's flanks that fit run along its axis.
const LEAST_TURNS: f64 = 2.0;
/// The fewest triangles a thread's flanks are read from.
const LEAST_THREAD_TRIANGLES: usize = 200;
/// A thread's teeth are this deep against its pitch, crest to root (an ISO metric thread's are
/// 0.61; a trapezoidal one's 0.5; a whitworth's 0.64), with room for a scan's noise and a crest
/// rounded off.
const THREAD_DEPTH: (f64, f64) = (0.3, 0.9);

/// A screw thread off the flank faces `pieces` (Find All's faces of the flanks: tori, each a piece
/// of a flank turned once, and freeform pieces, as their triangles of `scan`), when they are swept
/// by one helical motion ([`motion`]), their teeth as deep for their pitch as a thread's
/// ([`THREAD_DEPTH`]), on or in a cylinder of `faces` about the same axis whose radius lies
/// between the teeth's roots and crests. `sign` turns the scan's winding out of the material.
/// `None` for anything else: a spring (read first, by [`read`]) has no such cylinder, a knurl or a
/// gear no one helical motion.
pub fn read_thread(scan: &crate::Scan, faces: &[Face], pieces: &[(usize, Vec<usize>)], sign: f64, tolerance: f64) -> Option<Thread> {
    let triangles: Vec<usize> = pieces.iter().flat_map(|(_, t)| t.iter().copied()).collect();
    if triangles.len() < LEAST_THREAD_TRIANGLES {
        return None;
    }
    let step = (triangles.len() / MOTION_SAMPLES).max(1);
    // (triangle, middle, normal out of the material, area)
    let samples: Vec<(usize, Vec3, Vec3, f64)> = triangles
        .iter()
        .step_by(step)
        .filter_map(|&t| {
            let [a, b, c] = scan.corners(t)?;
            let cross = (b - a).cross(c - a);
            Some((t, (a + b + c) / 3.0, cross.normalized()? * sign, cross.len() / 2.0))
        })
        .filter(|s| s.3 > 0.0)
        .collect();
    let as_motion = |list: &[(usize, Vec3, Vec3, f64)]| -> Vec<(Vec3, Vec3, f64)> { list.iter().map(|s| (s.1, s.2, s.3)).collect() };
    let fitting = |(point, axis, pitch): (Vec3, Vec3, f64)| {
        let climb = pitch / TAU;
        move |s: &&(usize, Vec3, Vec3, f64)| {
            let v = axis * climb + axis.cross(s.1 - point);
            let len = v.len();
            len > 0.0 && (v.dot(s.2) / len).abs() <= MOTION_FITS
        }
    };
    // Fitted again to the samples the motion fits, a few rounds: the pieces hold more than the
    // flanks (the teeth's run-out and the chamfer they start from, pieces Find All joined across a
    // crest at a coarse scan's tolerance), which pull one fit of them all off the flanks' pitch
    // (1.61 for an M10 × 1.5 at 0.2 mm triangles; 1.516 fitted again).
    let (mut point, mut axis, mut pitch, _) = motion(&as_motion(&samples))?;
    let mut kept: Vec<(usize, Vec3, Vec3, f64)> = samples.clone();
    for _ in 0..THREAD_REFITS {
        let next: Vec<(usize, Vec3, Vec3, f64)> = samples.iter().filter(fitting((point, axis, pitch))).copied().collect();
        if next.len() < LEAST_THREAD_TRIANGLES / 2 || next.len() == kept.len() {
            break;
        }
        (point, axis, pitch, _) = motion(&as_motion(&next))?;
        kept = next;
    }
    let kept: Vec<(usize, Vec3, Vec3, f64)> = samples.iter().filter(fitting((point, axis, pitch))).copied().collect();
    let area = |list: &[(usize, Vec3, Vec3, f64)]| list.iter().map(|s| s.3).sum::<f64>();
    let share = area(&kept) / area(&samples).max(1e-300);
    if !(share >= LEAST_THREAD_SHARE) {
        return None;
    }
    // The teeth's sizes off the flanks' own triangles' corners, which lie on the surface.
    let mut radial: Vec<f64> = Vec::new();
    let mut heights: Vec<f64> = Vec::new();
    for s in &kept {
        for q in scan.corners(s.0).into_iter().flatten() {
            let d = q - point;
            let h = d.dot(axis);
            radial.push((d - axis * h).len());
            heights.push(h);
        }
    }
    let at = |v: &mut Vec<f64>, share: f64| -> Option<f64> {
        v.sort_by(f64::total_cmp);
        v.get(((v.len() as f64 - 1.0) * share).round() as usize).copied()
    };
    let (root, crest) = (at(&mut radial, 0.02)?, at(&mut radial, 0.98)?);
    // The ends a hundredth in: past them lie the last slivers of a tooth fading out.
    let (from, to) = (at(&mut heights, 0.01)?, at(&mut heights, 0.99)?);
    let depth = crest - root;
    // Teeth that stand out of the tolerance's band (a CAD mesh's is its long facets', not a
    // noise: 0.43 mm on an exported M10 x 1.5, whose teeth are 0.92 deep).
    let deep_enough = depth >= THREAD_DEPTH.0 * pitch.abs() && depth <= THREAD_DEPTH.1 * pitch.abs() && depth > tolerance;
    if !(deep_enough && crest > 2.0 * pitch.abs() && to - from >= LEAST_TURNS * pitch.abs()) {
        return None;
    }
    let slack = (2.0 * tolerance).max(0.05 * depth);
    let on_cylinder = faces.iter().any(|f| match f.shape {
        Shape::Cylinder { point: c, axis: a, radius } => {
            let a = unit(a);
            let off = point - c;
            a.dot(axis).abs() >= COAXIAL_COS
                && (off - a * off.dot(a)).len() <= slack.max(0.02 * crest)
                && radius >= root - slack
                && radius <= crest + slack
        }
        _ => false,
    });
    if !on_cylinder {
        return None;
    }
    // On a shank the flanks face away from the axis, in a bore toward it.
    let outward: f64 = kept
        .iter()
        .map(|&(_, p, n, w)| {
            let d = p - point;
            let r = d - axis * d.dot(axis);
            r.normalized().map_or(0.0, |r| r.dot(n) * w)
        })
        .sum();
    let middles: Vec<(Vec3, f64)> = kept.iter().map(|s| (s.1, s.3)).collect();
    let phase = helix_phase(&middles, point, axis, pitch.abs(), pitch > 0.0, root, crest)?;
    Some(Thread {
        point,
        axis,
        pitch: pitch.abs(),
        right: pitch > 0.0,
        major: 2.0 * crest,
        minor: 2.0 * root,
        from,
        to,
        internal: outward < 0.0,
        phase,
        faces: pieces.iter().map(|(k, _)| *k).collect(),
    })
}

/// A cylinder runs along a thread's axis when their directions are this near (a cosine: 2°).
const COAXIAL_COS: f64 = 0.9994;

/// A normal fits the motion when it is within this of square to its velocity (a sine: about 6°).
pub const MOTION_FITS: f64 = 0.1;
/// The share of a spring's surface that must fit one helical motion for it to be read from its
/// normals ([`read_by_motion`]).
const LEAST_MOTION_SHARE: f64 = 0.9;
/// How far a wire's span across the coil may be from the width its spread says a round wire has
/// (a share).
const ROUND_WIRE: f64 = 0.15;
/// The most samples a motion is read from.
const MOTION_SAMPLES: usize = 40_000;

/// The inverse of a symmetric 3 × 3 matrix, `None` when it is singular against its size.
fn inverse3(m: &[[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let scale = m.iter().flatten().fold(0.0f64, |s, x| s.max(x.abs()));
    if !(det.abs() > 1e-12 * scale.det_powi(3)) {
        return None;
    }
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            let (r0, r1) = ((j + 1) % 3, (j + 2) % 3);
            let (c0, c1) = ((i + 1) % 3, (i + 2) % 3);
            *cell = (m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0]) / det;
        }
    }
    Some(out)
}

/// A coil spring read from the scan's normals alone, where Find All fitted its wire with no tori
/// (a fine wire, a noisy scan): nearly all of the surface ([`LEAST_MOTION_SHARE`] of its area) swept
/// by one helical motion ([`motion`]) climbing at least a wire's thickness a turn; the coil's
/// diameter the mean of the points' distances from the axis and the wire their spread across it;
/// the turns, start and hand as [`read`] finds them. `faces` are all of Find All's, which it then
/// stands for. `None` when the scan is no such spring.
pub fn read_by_motion(scan: &crate::Scan, faces: &[Face], tolerance: f64) -> Option<Coil> {
    let n = scan.triangle_count();
    let step = (n / MOTION_SAMPLES).max(1);
    let samples: Vec<(Vec3, Vec3, f64)> = (0..n)
        .step_by(step)
        .filter_map(|t| {
            let [a, b, c] = scan.corners(t)?;
            let cross = (b - a).cross(c - a);
            let area = cross.len() / 2.0;
            Some(((a + b + c) / 3.0, cross.normalized()?, area))
        })
        .filter(|s| s.2 > 0.0)
        .collect();
    let (point, axis, pitch, share) = motion(&samples)?;
    if share < LEAST_MOTION_SHARE {
        return None;
    }
    // The sizes from the scan's own points, which lie on the surface (a triangle's middle lies
    // inside a round by its sag): distances from the axis, and heights along it.
    let (u, v) = in_plane(axis);
    let mut used = vec![false; scan.positions.len()];
    for tri in scan.triangles {
        for &k in tri {
            if let Some(x) = used.get_mut(k as usize) {
                *x = true;
            }
        }
    }
    let points: Vec<Vec3> = scan.positions.iter().zip(&used).filter(|(_, u)| **u).map(|(p, _)| *p).collect();
    let points: Vec<Vec3> = points.iter().step_by((points.len() / MOTION_SAMPLES).max(1)).copied().collect();
    if points.len() < 12 {
        return None;
    }
    let weight = points.len() as f64;
    let radial: Vec<f64> = points.iter().map(|p| ((*p - point) - axis * (*p - point).dot(axis)).len()).collect();
    let mean = radial.iter().sum::<f64>() / weight;
    // A tube's points stray from its centre line's radius by up to the wire's radius, as a circle's
    // cos does: their spread across the mean is r / √2.
    let spread = (radial.iter().map(|r| (r - mean).det_powi(2)).sum::<f64>() / weight).sqrt();
    let minor = spread * std::f64::consts::SQRT_2;
    if !(minor > 0.0 && mean > minor && pitch.abs() >= 2.0 * minor * (1.0 - 0.05)) {
        return None;
    }
    // A round wire: its points span its width across the coil, as a circle's cos spans ±1 where its
    // spread is 1 / √2 (a helical gear's teeth or a thread's flanks span what their spread does not
    // say of a circle).
    let (near, far) = radial.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), r| (l.min(*r), h.max(*r)));
    if ((far - near) / (2.0 * minor) - 1.0).abs() > ROUND_WIRE {
        return None;
    }
    let heights: Vec<f64> = points.iter().map(|p| (*p - point).dot(axis)).collect();
    let (low, high) = heights.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), x| (l.min(*x), h.max(*x)));
    // The phase: points line up on the helix 2π h / pitch − θ = phase.
    let (mut cs, mut sn) = (0.0, 0.0);
    for (p, h) in points.iter().zip(&heights) {
        let d = *p - point;
        let theta = d.dot(v).det_atan2(d.dot(u));
        let phase = TAU * h / pitch - theta;
        cs += phase.det_cos();
        sn += phase.det_sin();
    }
    if (cs * cs + sn * sn).sqrt() / weight < LEAST_LINED_UP {
        return None;
    }
    let phase = sn.det_atan2(cs);
    let wire = snapped(2.0 * minor, (0.01 * 2.0 * minor).max(0.25 * tolerance));
    let diameter = snapped(2.0 * mean, 0.01 * 2.0 * mean);
    let climb = snapped(pitch.abs(), 0.01 * pitch.abs());
    let start_height = low + 0.5 * wire;
    let turns = ((high - low - wire) / pitch.abs() * 4.0).round() / 4.0;
    if !(turns > 0.0) {
        return None;
    }
    let theta = TAU * start_height / pitch - phase;
    let start = unit(u * theta.det_cos() + v * theta.det_sin());
    let base = point + axis * start_height;
    let faces = (0..faces.len()).collect();
    Some(Coil { base, axis, start, diameter, wire, pitch: climb, turns, clockwise: pitch < 0.0, faces })
        .filter(|c| c.diameter > c.wire && (c.turns * PI).is_finite())
}

/// The line `y = a + b x` through `points` (least squares), `None` for fewer than two or all at
/// one `x`.
fn line_through(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    let n = points.len() as f64;
    if points.len() < 2 {
        return None;
    }
    let (mx, my) = (points.iter().map(|p| p.0).sum::<f64>() / n, points.iter().map(|p| p.1).sum::<f64>() / n);
    let sxx: f64 = points.iter().map(|p| (p.0 - mx).det_powi(2)).sum();
    let sxy: f64 = points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    (sxx > 0.0).then(|| (my - sxy / sxx * mx, sxy / sxx))
}

/// The centre of the circle fitted to `points` (least squares, algebraic).
fn circle_centre(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    // x² + y² + D x + E y + F = 0.
    let mut a = vec![vec![0.0; 3]; 3];
    let mut b = vec![0.0; 3];
    for &(x, y) in points {
        let row = [x, y, 1.0];
        let rhs = -(x * x + y * y);
        for i in 0..3 {
            for j in 0..3 {
                a[i][j] += row[i] * row[j];
            }
            b[i] += row[i] * rhs;
        }
    }
    let s = crate::solve_dense(a, b)?;
    Some((-0.5 * s[0], -0.5 * s[1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Points on a wire of radius `r` wound `turns` round Z at radius `big`, climbing `pitch`
    /// a turn from height 0, and the tori a fit to every quarter turn would give.
    fn spring(big: f64, r: f64, pitch: f64, turns: f64) -> (Vec<Face>, Vec<Vec<Vec3>>) {
        let quarters = (turns * 4.0) as usize;
        let lean = (pitch / (TAU * big)).det_atan();
        let mut faces = Vec::new();
        let mut points = Vec::new();
        for q in 0..quarters {
            let mut ps = Vec::new();
            for i in 0..40 {
                let t = (q as f64 + i as f64 / 40.0) * PI / 2.0;
                let along = Vec3::new(-t.det_sin(), t.det_cos(), pitch / (TAU * big));
                let out = Vec3::new(t.det_cos(), t.det_sin(), 0.0);
                let up = along.cross(out).normalized().unwrap();
                let c = Vec3::new(big * t.det_cos(), big * t.det_sin(), pitch * t / TAU);
                for j in 0..12 {
                    let a = TAU * j as f64 / 12.0;
                    ps.push(c + (out * a.det_cos() + up * a.det_sin()) * r);
                }
            }
            let t = (q as f64 + 0.5) * PI / 2.0;
            let tilt = Vec3::new(-t.det_sin(), t.det_cos(), 0.0) * -lean.det_sin() + Vec3::Z * lean.det_cos();
            faces.push(Face {
                shape: Shape::Torus { center: Vec3::new(0.0, 0.0, pitch * t / TAU), axis: tilt, major: big * 1.005, minor: r },
                area: 100.0,
            });
            points.push(ps);
        }
        (faces, points)
    }

    /// A wire of radius `r` wound `turns` round Z at radius `big`, climbing `pitch` a turn (`hand`
    /// −1 for a left-hand coil), as a mesh: rings of 16 points round the wire, 64 rings a turn.
    fn spring_mesh(big: f64, r: f64, pitch: f64, turns: f64, hand: f64) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let (rings, around) = ((64.0 * turns) as usize, 16usize);
        let mut positions = Vec::new();
        for i in 0..=rings {
            let t = hand * TAU * turns * i as f64 / rings as f64;
            let along = Vec3::new(-t.det_sin() * hand, t.det_cos() * hand, pitch / (TAU * big)).normalized().unwrap();
            let out = Vec3::new(t.det_cos(), t.det_sin(), 0.0);
            let up = along.cross(out).normalized().unwrap();
            let c = Vec3::new(big * t.det_cos(), big * t.det_sin(), pitch * t.abs() / TAU);
            for j in 0..around {
                let a = TAU * j as f64 / around as f64;
                positions.push(c + (out * a.det_cos() + up * a.det_sin()) * r);
            }
        }
        let mut triangles = Vec::new();
        let at = |i: usize, j: usize| (i * around + j % around) as u32;
        for i in 0..rings {
            for j in 0..around {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        (positions, triangles)
    }

    /// A spring Find All fits no tori to (a fine wire, a noisy scan) is read from its normals alone:
    /// every normal of a wire wound round an axis is square to one screw motion's velocity, so the
    /// motion gives the axis and the climb, and the points' distances from the axis the coil and
    /// the wire: Ø 30 coil, Ø 4 wire, 8 a turn, 5 turns, either hand.
    #[test]
    fn a_spring_is_read_from_its_normals_alone_either_hand() {
        for hand in [1.0, -1.0] {
            let (p, t) = spring_mesh(15.0, 2.0, 8.0, 5.0, hand);
            let scan = crate::Scan::new(&p, &t);
            let coil = read_by_motion(&scan, &[], 0.06).unwrap_or_else(|| panic!("hand {hand}: no coil"));
            assert!(coil.axis.z.abs() > 0.999, "{coil:?}");
            assert_eq!((coil.diameter, coil.wire, coil.pitch, coil.turns), (30.0, 4.0, 8.0, 5.0), "hand {hand}: {coil:?}");
            // Clockwise about the axis it climbs: a left-hand coil.
            let climbs_up = coil.axis.z > 0.0;
            assert_eq!(coil.clockwise, (hand < 0.0) == climbs_up, "hand {hand}: {coil:?}");
        }
    }

    /// No spring where the normals say a turn or a slide: a plain cylinder (every normal square to
    /// both a turn about its axis and a slide along it, which climb nothing or without end) and a
    /// box (whose faces no one motion sweeps).
    #[test]
    fn a_cylinder_or_a_box_is_no_spring_by_its_normals() {
        let mut p = Vec::new();
        let (rings, around) = (40usize, 48usize);
        for i in 0..=rings {
            for j in 0..around {
                let a = TAU * j as f64 / around as f64;
                p.push(Vec3::new(10.0 * a.det_cos(), 10.0 * a.det_sin(), 40.0 * i as f64 / rings as f64));
            }
        }
        let mut t = Vec::new();
        for i in 0..rings {
            for j in 0..around {
                let at = |i: usize, j: usize| (i * around + j % around) as u32;
                t.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                t.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        assert!(read_by_motion(&crate::Scan::new(&p, &t), &[], 0.06).is_none(), "a cylinder");
        let (bp, bt) = crate::test_meshes::fine_cuboid(Vec3::ZERO, Vec3::new(40.0, 30.0, 20.0), 12);
        assert!(read_by_motion(&crate::Scan::new(&bp, &bt), &[], 0.06).is_none(), "a box");
    }

    #[test]
    fn a_spring_is_read_with_its_pitch_turns_and_hand() {
        let (faces, points) = spring(15.0, 2.0, 8.0, 5.0);
        let coil = read(&faces, &|k| points[k].clone(), 0.06).unwrap();
        assert!(coil.axis.z > 0.999, "{coil:?}");
        assert_eq!((coil.diameter, coil.wire, coil.pitch, coil.turns, coil.clockwise), (30.0, 4.0, 8.0, 5.0, false), "{coil:?}");
        assert!(coil.base.dist(Vec3::ZERO) < 0.2, "{coil:?}");
        assert!(coil.start.dist(Vec3::X) < 0.05, "{coil:?}");
        // Wound the other way.
        let mirrored: Vec<Vec<Vec3>> = points.iter().map(|ps| ps.iter().map(|p| Vec3::new(p.x, -p.y, p.z)).collect()).collect();
        let left = read(&faces, &|k| mirrored[k].clone(), 0.06).unwrap();
        assert!(left.clockwise && left.pitch == 8.0, "{left:?}");
    }
}
