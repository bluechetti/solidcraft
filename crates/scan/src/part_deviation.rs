//! The part's own deviation from a model that says the design's intent, told apart from the
//! model being wrong. A model plane that the scan reads surely as the same plane turned by a
//! little (a cast bracket's plate a tenth of a degree out of square with its boss, 2026-12-12)
//! is a deviation of the part: no model square to the rest can follow it, and none should. It is
//! reported on its own, and the scan and the model can be measured again with only that turn set
//! aside. A plane that stands off by its depth, a large turn, a weak reading or a plane that
//! answers to no other face of the model is the model's, and stays so.

use cad_geom::det::DetMath as _;
use std::collections::BTreeMap;

use cad_values::Vec3;
use solidcraft_geom::prelude::*;

use crate::Scan;
use crate::fit::Shape;
use crate::form::FaceOff;

/// A model plane the part stands turned from: on `face`, the model's plane (unit `normal`) and the
/// plane the scan reads there turned to the unit `tilted` about `pivot`, a point of the model's
/// plane under the middle of the scan on the face, `degrees` apart; the turn moves the face by at
/// most `span` (mm) where the scan is, over the scan's `area` (mm²) on it, whose farthest point
/// lies `reach` (mm) from the pivot. `sense` is the sign the scan's distances take along `normal`
/// (1 when a point outside along it reads positive); `unsure` is how far the plane read may be off
/// where the scan is (mm, [`crate::form::FaceRead::unsure`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tilt {
    pub face: u32,
    pub normal: Vec3,
    pub pivot: Vec3,
    pub tilted: Vec3,
    pub degrees: f64,
    pub span: f64,
    pub area: f64,
    pub reach: f64,
    pub sense: f64,
    pub unsure: f64,
}

impl Tilt {
    /// The turn as one vector: about its axis, as long as the sine of its angle.
    pub fn turn(&self) -> Vec3 {
        self.normal.cross(self.tilted)
    }

    /// How unsure the turn is (radians, one standard deviation): the plane read may be off by
    /// `unsure` where the scan is, and over `reach` that turns it by `unsure / reach`.
    fn turn_unsure(&self) -> f64 {
        if self.reach > 0.0 { self.unsure / self.reach } else { f64::INFINITY }
    }

    /// How far the turned plane stands from the model's at `p`, along the model's normal: what the
    /// turn alone moves the face by there.
    pub fn delta(&self, p: Vec3) -> f64 {
        let on = p - self.normal * (p - self.pivot).dot(self.normal);
        let along = self.normal.dot(self.tilted);
        if along.abs() < 1e-12 {
            return 0.0;
        }
        -(on - self.pivot).dot(self.tilted) / along
    }
}

/// A turn is the part's only from this many degrees ...
pub const LEAST_DEGREES: f64 = 0.02;
/// ... to this many: more is a feature of the design (a draft), or a model built wrong.
pub const MOST_DEGREES: f64 = 0.5;
/// The turn moves the face by no more than this many tolerances where the scan is.
pub const MOST_SPAN: f64 = 3.0;
/// The face is read surely: this many independent readings or more ...
pub const LEAST_READINGS: f64 = 500.0;
/// ... and the plane read settled within this share of the tolerance.
pub const MOST_UNSURE: f64 = 0.1;
/// Two model planes are parallel when their normals' cross is no longer than this.
const PARALLEL: f64 = 1e-6;

/// The model planes among `offs` (the faces the scan stands off, [`crate::form::read`]) that the
/// part stands turned from: where the scan's best shape on the face is a plane, surely read
/// ([`LEAST_READINGS`], [`MOST_UNSURE`]), turned by [`LEAST_DEGREES`] to [`MOST_DEGREES`] from
/// the model's and moving the face by at most [`MOST_SPAN`] tolerances where the scan is, and
/// where the model's plane is the design's intent: parallel to another plane of the model
/// (`shapes`, the model's faces' shapes, those the scan does not reach too). The turn is about the point under the middle of the scan on
/// the face, so a plane that also stands off by its depth keeps that offset as the model's.
/// `faces` names the model face nearest each scan point; `values` are the scan's distances from
/// the model.
pub fn tilts(scan: &Scan, values: &[f32], faces: &[u32], offs: &[FaceOff], shapes: &BTreeMap<u32, Shape>, tolerance: f64) -> Vec<Tilt> {
    let mut found = Vec::new();
    if !(tolerance > 0.0 && tolerance.is_finite()) {
        return found;
    }
    for off in offs {
        let (Shape::Plane { point, normal }, Shape::Plane { normal: read, .. }) = (off.model, off.best) else { continue };
        if off.read.weak || off.read.readings < LEAST_READINGS || off.read.unsure > MOST_UNSURE * tolerance {
            continue;
        }
        let (Some(n), Some(mut b)) = (normal.normalized(), read.normalized()) else { continue };
        if b.dot(n) < 0.0 {
            b = -b;
        }
        let degrees = b.dot(n).clamp(-1.0, 1.0).det_acos().to_degrees();
        if !(LEAST_DEGREES..=MOST_DEGREES).contains(&degrees) {
            continue;
        }
        let parallel = shapes.iter().any(|(k, s)| *k != off.face && matches!(s, Shape::Plane { normal: m, .. } if m.cross(n).len() <= PARALLEL));
        if !parallel {
            continue;
        }
        let on: Vec<(Vec3, f64)> = faces
            .iter()
            .enumerate()
            .filter(|(_, f)| **f == off.face)
            .filter_map(|(i, _)| Some((*scan.positions.get(i)?, f64::from(*values.get(i)?))))
            .filter(|(_, v)| v.is_finite())
            .collect();
        if on.is_empty() {
            continue;
        }
        let middle = on.iter().fold(Vec3::ZERO, |m, (p, _)| m + *p) / on.len() as f64;
        let pivot = middle - n * (middle - point).dot(n);
        // Which way the scan's distances run along the model's normal.
        let lean: f64 = on.iter().map(|(p, v)| v * (*p - point).dot(n)).sum();
        let sense = if lean < 0.0 { -1.0 } else { 1.0 };
        let reach = on
            .iter()
            .map(|(p, _)| {
                let d = *p - pivot;
                (d - n * d.dot(n)).len()
            })
            .fold(0.0, f64::max);
        let mut tilt =
            Tilt { face: off.face, normal: n, pivot, tilted: b, degrees, span: 0.0, area: off.read.area, reach, sense, unsure: off.read.unsure };
        tilt.span = on.iter().map(|(p, _)| tilt.delta(*p).abs()).fold(0.0, f64::max);
        if tilt.span > MOST_SPAN * tolerance {
            continue;
        }
        found.push(tilt);
    }
    found
}

/// Two turns agree when what tells them apart moves neither face by more than this share of the
/// tolerance at its farthest point: the faces turn as one, to within what the tolerance can see.
const AGREE_SHARE: f64 = 0.25;
/// ... or when the two readings cannot tell them apart: within this many of their standard
/// deviations.
const AGREE_SIGMAS: f64 = 3.0;

/// The largest set of `tilts` (by the scan's area on them) that turn as one: the part's one
/// deviation (a plate standing a tenth of a degree off its boss), not each face's own excuse.
/// Two faces' turns agree when their difference, as a turn vector (about its axis, as long as
/// its angle), moves neither face by more than [`AGREE_SHARE`] of the tolerance at the face's
/// farthest point (`|Δ| · reach ≤ tolerance / 4`: 0.064° over the 45 mm of a plate's half at a
/// tolerance of 0.2 mm), or lies within [`AGREE_SIGMAS`] of the two readings' own uncertainty
/// (`unsure / reach` each, in quadrature). Each face is tried as the set's seed; a face whose turn
/// agrees with no larger set stays the model's.
pub fn agreeing(tilts: &[Tilt], tolerance: f64) -> Vec<Tilt> {
    let agree = |a: &Tilt, b: &Tilt| {
        let apart = (a.turn() - b.turn()).len();
        let seen = AGREE_SHARE * tolerance / a.reach.max(b.reach).max(1e-9);
        let unsure = Some(AGREE_SIGMAS * (a.turn_unsure() * a.turn_unsure() + b.turn_unsure() * b.turn_unsure()).sqrt())
            .filter(|u| u.is_finite())
            .unwrap_or(0.0);
        apart <= seen.max(unsure)
    };
    let mut best: Vec<Tilt> = Vec::new();
    let mut best_area = 0.0;
    for seed in tilts {
        let group: Vec<Tilt> = tilts.iter().filter(|t| agree(seed, t)).copied().collect();
        let area: f64 = group.iter().map(|t| t.area).sum();
        if area > best_area {
            (best, best_area) = (group, area);
        }
    }
    best
}

/// The scan's distances from the model with the part's turns set aside: a point on a turned face
/// measured from the face turned as the part is, its depth and everything else as the model has
/// it. Nothing of the model changes.
pub fn aside(positions: &[Vec3], values: &[f32], faces: &[u32], tilts: &[Tilt]) -> Vec<f32> {
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let tilt = faces.get(i).and_then(|f| tilts.iter().find(|t| t.face == *f));
            match (tilt, positions.get(i)) {
                (Some(t), Some(p)) if v.is_finite() => (f64::from(*v) - t.sense * t.delta(*p)) as f32,
                _ => *v,
            }
        })
        .collect()
}

/// A place on the model's surface moved onto its face turned as the part is (as [`aside`]): the
/// model's places to measure the scan from with the turns set aside.
pub fn moved(place: Vec3, face: u32, tilts: &[Tilt]) -> Vec3 {
    match tilts.iter().find(|t| t.face == face) {
        Some(t) => place + t.normal * t.delta(place),
        None => place,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form::FaceRead;

    /// A 90 mm square plate's top, its scan points on a grid, standing `tilt` degrees about the
    /// Y axis and `lift` mm above the model's plane z = 0; with a second model plane (its bottom)
    /// parallel, as a design's plate has.
    #[allow(clippy::type_complexity)]
    fn plate(tilt: f64, lift: f64, readings: f64, unsure: f64) -> (Vec<Vec3>, Vec<[u32; 3]>, Vec<f32>, Vec<u32>, Vec<FaceOff>, BTreeMap<u32, Shape>) {
        let slope = tilt.to_radians().det_tan();
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        for j in 0..=30u32 {
            for i in 0..=30u32 {
                let (x, y) = (3.0 * f64::from(i) - 45.0, 3.0 * f64::from(j) - 45.0);
                positions.push(Vec3::new(x, y, lift + slope * x));
            }
        }
        for j in 0..30u32 {
            for i in 0..30u32 {
                let a = j * 31 + i;
                triangles.push([a, a + 1, a + 31]);
                triangles.push([a + 1, a + 32, a + 31]);
            }
        }
        let values: Vec<f32> = positions.iter().map(|p| p.z as f32).collect();
        let faces = vec![1u32; positions.len()];
        let n = Vec3::new(-slope, 0.0, 1.0).normalized().unwrap();
        let model = Shape::Plane { point: Vec3::ZERO, normal: Vec3::new(0.0, 0.0, 1.0) };
        let best = Shape::Plane { point: Vec3::new(0.0, 0.0, lift), normal: n };
        let read = FaceRead { area: 8100.0, readings, rms: 0.02, noise: 0.02, unsure, weak: false, few: false };
        let off = FaceOff { face: 1, model, best, area: 8100.0, at: Vec3::ZERO, off: lift, read };
        let mut shapes = BTreeMap::new();
        shapes.insert(1, model);
        shapes.insert(2, Shape::Plane { point: Vec3::new(0.0, 0.0, -10.0), normal: Vec3::new(0.0, 0.0, -1.0) });
        (positions, triangles, values, faces, vec![off], shapes)
    }

    #[test]
    fn a_plate_turned_a_tenth_of_a_degree_is_the_parts_and_set_aside_fits() {
        let (positions, triangles, values, faces, offs, shapes) = plate(0.13, 0.0, 10_000.0, 0.0003);
        let scan = Scan::new(&positions, &triangles);
        let found = tilts(&scan, &values, &faces, &offs, &shapes, 0.2);
        let [t] = found.as_slice() else { panic!("{found:?}") };
        assert!((t.degrees - 0.13).abs() < 1e-6, "{t:?}");
        // 45 mm each side of the middle at 0.13°: 0.102 mm.
        assert!((t.span - 45.0 * 0.13f64.to_radians().det_tan()).abs() < 1e-6, "{t:?}");
        let set_aside = aside(scan.positions, &values, &faces, &found);
        assert!(set_aside.iter().all(|v| v.abs() < 1e-6), "{:?}", &set_aside[..5]);
        // The model's corner moved onto the turned plane is where the scan's corner is.
        let corner = moved(Vec3::new(45.0, 45.0, 0.0), 1, &found);
        assert!((corner.z - 45.0 * 0.13f64.to_radians().det_tan()).abs() < 1e-6, "{corner:?}");
    }

    /// Three caps of a plate, two turned 0.13° and 0.15° about Y, one 0.13° about X: the two
    /// that turn as one are the part's (0.02° apart moves a 45 mm face by 0.016 mm, within a
    /// quarter of 0.2), the third stays the model's (0.18° apart moves it by 0.14 mm).
    #[test]
    fn only_the_faces_that_turn_as_one_are_the_parts() {
        let turned = |face: u32, about: Vec3, degrees: f64, area: f64| {
            let normal = Vec3::new(0.0, 0.0, 1.0);
            let r = degrees.to_radians();
            // The normal turned about `about` (X or Y) by `degrees`.
            let tilted = (normal * r.det_cos() + about.cross(normal) * r.det_sin()).normalized().unwrap();
            Tilt { face, normal, pivot: Vec3::ZERO, tilted, degrees, span: 0.1, area, reach: 45.0, sense: 1.0, unsure: 0.0003 }
        };
        let y = Vec3::new(0.0, 1.0, 0.0);
        let x = Vec3::new(1.0, 0.0, 0.0);
        let all = [turned(1, y, 0.13, 2600.0), turned(2, y, 0.15, 1500.0), turned(3, x, 0.13, 3000.0)];
        let faces: Vec<u32> = agreeing(&all, 0.2).iter().map(|t| t.face).collect();
        assert_eq!(faces, vec![1, 2], "the two together hold 4,100 mm², the lone one 3,000");
        // At a tolerance four times finer the two no longer turn as one: the larger alone.
        let faces: Vec<u32> = agreeing(&all, 0.05).iter().map(|t| t.face).collect();
        assert_eq!(faces, vec![3]);
    }

    #[test]
    fn a_depth_read_wrong_stays_the_models() {
        // Turned a little and lifted 0.3 mm: the turn is set aside, the lift is not.
        let (positions, triangles, values, faces, offs, shapes) = plate(0.13, 0.3, 10_000.0, 0.0003);
        let scan = Scan::new(&positions, &triangles);
        let found = tilts(&scan, &values, &faces, &offs, &shapes, 0.2);
        let set_aside = aside(scan.positions, &values, &faces, &found);
        assert!(set_aside.iter().all(|v| (v - 0.3).abs() < 1e-5), "{:?}", &set_aside[..5]);
        // Lifted only: nothing is the part's.
        let (positions, triangles, values, faces, offs, shapes) = plate(0.0, 0.3, 10_000.0, 0.0003);
        let scan = Scan::new(&positions, &triangles);
        assert!(tilts(&scan, &values, &faces, &offs, &shapes, 0.2).is_empty());
    }

    #[test]
    fn a_large_turn_a_weak_reading_or_a_lone_plane_is_not_the_parts() {
        let tolerance = 0.2;
        // Turned a degree: a draft or a model built wrong.
        let (positions, triangles, values, faces, offs, shapes) = plate(1.0, 0.0, 10_000.0, 0.0003);
        let scan = Scan::new(&positions, &triangles);
        assert!(tilts(&scan, &values, &faces, &offs, &shapes, tolerance).is_empty());
        // 0.45° moves the plate's edges 45 tan 0.45° = 0.35 mm: within three tolerances of 0.2,
        // past three of 0.1.
        let (positions, triangles, values, faces, offs, shapes) = plate(0.45, 0.0, 10_000.0, 0.0003);
        let scan = Scan::new(&positions, &triangles);
        assert_eq!(tilts(&scan, &values, &faces, &offs, &shapes, tolerance).len(), 1);
        assert!(tilts(&scan, &values, &faces, &offs, &shapes, 0.1).is_empty());
        // Few readings, or unsure.
        let (positions, triangles, values, faces, offs, shapes) = plate(0.13, 0.0, 100.0, 0.0003);
        let scan = Scan::new(&positions, &triangles);
        assert!(tilts(&scan, &values, &faces, &offs, &shapes, tolerance).is_empty());
        let (positions, triangles, values, faces, offs, shapes) = plate(0.13, 0.0, 10_000.0, 0.05);
        let scan = Scan::new(&positions, &triangles);
        assert!(tilts(&scan, &values, &faces, &offs, &shapes, tolerance).is_empty());
        // No other plane of the model parallel to it: no intent to hold it to.
        let (positions, triangles, values, faces, offs, mut shapes) = plate(0.13, 0.0, 10_000.0, 0.0003);
        let scan = Scan::new(&positions, &triangles);
        shapes.remove(&2);
        assert!(tilts(&scan, &values, &faces, &offs, &shapes, tolerance).is_empty());
    }
}
