//! Why a scan is off its model, read face by face of the model: whether the model's face is in
//! the wrong place or of the wrong size, or the scan there is off every face of that kind.
//!
//! A model says what the designer meant: a bore is a cylinder, a seat is a plane. The scan of the
//! real part is off it for two reasons that ask for different things. Where a plane, cylinder,
//! cone, sphere or torus of the model's own kind, placed and sized freely, holds the scan, the
//! model is wrong there and a number in it mends it. Where even the best of that kind does not,
//! the part itself is off that shape (a barrel out of round, a flange bowed) or the model has the
//! wrong kind of face there (a feature it lacks), and no number of the face mends it. The share
//! within the tolerance alone tells neither from the other.
//!
//! The split is a reading: it changes no verdict.

use std::collections::BTreeMap;

use solidcore_record::Vec3;

use crate::Scan;
use crate::deviation::{NO_FACE, point_areas};
use crate::fit::{self, Shape};

/// How many of a face's scan points its best shape is fitted to (an even sample of more).
const FIT_POINTS: usize = 4000;

/// A face with fewer scan triangles wholly on it than this is not fitted: too little to read a
/// shape from.
const LEAST_TRIANGLES: usize = 8;

/// The scan's surface by why it is or is not on the model, as shares of its area that add up to 1
/// (each point a third of its triangles', as [`crate::deviation::shares`] counts).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Split {
    /// Within the tolerance of the model.
    pub within: f64,
    /// Beyond the tolerance of the model, within it of the best shape of the model face's own
    /// kind: the model's face is in the wrong place or of the wrong size.
    pub model_off: f64,
    /// Beyond the tolerance of the model, yet on the model face's own surface carried past its
    /// edge: the face ends short there (a hole, a cut or a neighbour the part does not have).
    pub extent_off: f64,
    /// Beyond the tolerance of even that best shape, by no more than `far`: the part is off the
    /// shape there, or the model's face is of the wrong kind.
    pub shape_off: f64,
    /// Farther than `far` from that best shape: a feature the model lacks, or another shape.
    pub shape_far_off: f64,
    /// Beyond the tolerance on a model face no shape was read for: a spline, a swept or revolved
    /// face, or one with too little of the scan on it.
    pub unread: f64,
    /// Too far from the model to measure.
    pub unmatched: f64,
}

/// A model face that is in the wrong place or of the wrong size, and the shape that holds the
/// scan there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceOff {
    pub face: u32,
    /// The model's face, and the best shape of its kind on the scan.
    pub model: Shape,
    pub best: Shape,
    /// The scan's area (mm²) on this face beyond the tolerance of the model and within it of
    /// `best`.
    pub area: f64,
    /// The farthest such point from the model, and how far (mm, outside the model positive).
    pub at: Vec3,
    pub off: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub split: Split,
    /// The faces with any area in [`Split::model_off`], the largest area first.
    pub faces: Vec<FaceOff>,
}

/// The reading of `scan` against its model: `values` each point's distance from the model and
/// `faces` the model face it is nearest (both as [`crate::deviation::measure_on_faces`] gives
/// them), `shapes` the model's faces that are a plane, cylinder, cone, sphere or torus.
pub fn read(scan: &Scan, values: &[f32], faces: &[u32], shapes: &BTreeMap<u32, Shape>, tolerance: f64, far: f64) -> Form {
    let n = scan.positions.len().min(values.len()).min(faces.len());
    let area = point_areas(scan.positions, scan.triangles, n);
    let value = |i: usize| values.get(i).copied().map(f64::from).filter(|v| v.is_finite());
    // The scan's triangles wholly on one face, measured at every corner.
    let mut on: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (t, tri) in scan.triangles.iter().enumerate() {
        let [a, b, c] = tri.map(|i| i as usize);
        let Some(&face) = faces.get(a).filter(|f| **f != NO_FACE && shapes.contains_key(f)) else { continue };
        if faces.get(b) == Some(&face) && faces.get(c) == Some(&face) && [a, b, c].iter().all(|&i| i < n && value(i).is_some()) {
            on.entry(face).or_default().push(t);
        }
    }
    let best: BTreeMap<u32, Shape> = on
        .iter()
        .filter(|(_, region)| region.len() >= LEAST_TRIANGLES)
        .filter_map(|(face, region)| Some((*face, best_shape(scan, region, shapes.get(face)?, &area, tolerance, far))))
        .collect();
    let mut split = Split::default();
    let mut off: BTreeMap<u32, FaceOff> = BTreeMap::new();
    for i in 0..n {
        let a = area[i];
        let Some(v) = value(i) else {
            split.unmatched += a;
            continue;
        };
        if v.abs() <= tolerance {
            split.within += a;
            continue;
        }
        let face = faces[i];
        let (Some(shape), Some(model)) = (best.get(&face), shapes.get(&face)) else {
            split.unread += a;
            continue;
        };
        let d = shape.distance(scan.positions[i]).abs();
        if model.distance(scan.positions[i]).abs() <= tolerance {
            split.extent_off += a;
        } else if d <= tolerance {
            split.model_off += a;
            let entry = off.entry(face).or_insert(FaceOff { face, model: *model, best: *shape, area: 0.0, at: scan.positions[i], off: v });
            entry.area += a;
            if v.abs() > entry.off.abs() {
                (entry.at, entry.off) = (scan.positions[i], v);
            }
        } else if d <= far {
            split.shape_off += a;
        } else {
            split.shape_far_off += a;
        }
    }
    let all: f64 = area.iter().sum();
    if all > 0.0 {
        for share in [
            &mut split.within,
            &mut split.model_off,
            &mut split.extent_off,
            &mut split.shape_off,
            &mut split.shape_far_off,
            &mut split.unread,
            &mut split.unmatched,
        ] {
            *share /= all;
        }
    }
    let mut faces: Vec<FaceOff> = off.into_values().collect();
    faces.sort_by(|a, b| b.area.total_cmp(&a.area).then(a.face.cmp(&b.face)));
    Form { split, faces }
}

/// The best shape of `model`'s kind on the scan's `region`: the least-squares one, as a form is
/// measured, settled from where the model's is, then again without what lies beyond `far` of
/// that (the scan of a feature the face does not have, which would pull it off the face). Where
/// it holds less of the region within the tolerance than the model's own shape does, the
/// model's stands: what is read as the model's to mend is never more than a shape of its kind
/// mends.
fn best_shape(scan: &Scan, region: &[usize], model: &Shape, area: &[f64], tolerance: f64, far: f64) -> Shape {
    let held = |shape: &Shape| -> f64 {
        let mut held = 0.0;
        for &t in region {
            for &i in scan.triangles.get(t).into_iter().flatten() {
                let i = i as usize;
                if let (Some(p), Some(a)) = (scan.positions.get(i), area.get(i))
                    && shape.distance(*p).abs() <= tolerance
                {
                    held += a;
                }
            }
        }
        held
    };
    let sound = |shape: &Shape| scan.positions.first().is_some_and(|p| shape.distance(*p).is_finite());
    let Some(first) = fit::refined(scan, region, model, FIT_POINTS).filter(sound) else { return *model };
    let near: Vec<usize> =
        region.iter().copied().filter(|&t| scan.corners(t).is_some_and(|corners| corners.iter().all(|p| first.distance(*p).abs() <= far))).collect();
    let fitted = if near.len() >= LEAST_TRIANGLES && near.len() < region.len() {
        fit::refined(scan, &near, &first, FIT_POINTS).filter(sound).unwrap_or(first)
    } else {
        first
    };
    if held(&fitted) >= held(model) { fitted } else { *model }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tube about Z as a scan: `radius(angle)` out, 40 mm long, in 96 by 20 quads.
    fn tube(radius: impl Fn(f64) -> f64) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let (round, along) = (96u32, 20u32);
        let mut positions = Vec::new();
        for j in 0..=along {
            for i in 0..round {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(round);
                let r = radius(a);
                positions.push(Vec3::new(r * a.cos(), r * a.sin(), 2.0 * f64::from(j)));
            }
        }
        let mut triangles = Vec::new();
        for j in 0..along {
            for i in 0..round {
                let (a, b) = (j * round + i, j * round + (i + 1) % round);
                triangles.push([a, b, a + round]);
                triangles.push([b, b + round, a + round]);
            }
        }
        (positions, triangles)
    }

    fn against(positions: &[Vec3], triangles: &[[u32; 3]], model: Shape, tolerance: f64) -> Form {
        let values: Vec<f32> = positions.iter().map(|p| model.distance(*p) as f32).collect();
        let faces = vec![7u32; positions.len()];
        read(&Scan::new(positions, triangles), &values, &faces, &BTreeMap::from([(7, model)]), tolerance, 3.0 * tolerance)
    }

    fn bore(radius: f64) -> Shape {
        Shape::Cylinder { point: Vec3::ZERO, axis: Vec3::new(0.0, 0.0, 1.0), radius }
    }

    fn whole(s: &Split) -> f64 {
        s.within + s.model_off + s.extent_off + s.shape_off + s.shape_far_off + s.unread + s.unmatched
    }

    #[test]
    fn a_bore_modelled_too_small_is_the_models_to_mend() {
        let (positions, triangles) = tube(|_| 10.3);
        let form = against(&positions, &triangles, bore(10.0), 0.1);
        assert!(form.split.model_off > 0.999, "{:?}", form.split);
        assert!((whole(&form.split) - 1.0).abs() < 1e-9);
        let [face] = form.faces.as_slice() else { panic!("one face: {:?}", form.faces) };
        assert_eq!(face.face, 7);
        let Shape::Cylinder { radius, .. } = face.best else { panic!("a cylinder: {:?}", face.best) };
        assert!((radius - 10.3).abs() < 1e-6, "{radius}");
        assert!((face.off - 0.3).abs() < 1e-5, "{}", face.off);
    }

    #[test]
    fn a_bore_out_of_round_is_not_the_models() {
        // 0.25 mm out of round each way: no cylinder holds it within 0.1. Within it where
        // |cos 2a| <= 0.4, 0.26 of the turn.
        let (positions, triangles) = tube(|a| 10.0 + 0.25 * (2.0 * a).cos());
        let form = against(&positions, &triangles, bore(10.0), 0.1);
        // The best cylinder on the sampled points is 0.03 mm larger than the model's, and holds
        // a little the model's does not.
        assert!(form.split.model_off < 0.06, "{:?}", form.split);
        assert!(form.split.shape_off > 0.65, "{:?}", form.split);
        assert!(form.split.within > 0.2 && form.split.within < 0.32, "{:?}", form.split);
        assert_eq!(form.split.shape_far_off, 0.0);
        assert!((whole(&form.split) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_bore_out_of_round_and_too_small_is_split_between_the_two() {
        let (positions, triangles) = tube(|a| 10.4 + 0.15 * (2.0 * a).cos());
        let form = against(&positions, &triangles, bore(10.0), 0.1);
        // Against the model all of it is off; the best cylinder (10.4) holds where the lobes are
        // within 0.1: |cos 2a| <= 2/3, 0.465 of the turn.
        assert_eq!(form.split.within, 0.0);
        assert!((form.split.model_off - 0.465).abs() < 0.03, "{:?}", form.split);
        assert!((form.split.shape_off - 0.535).abs() < 0.03, "{:?}", form.split);
    }

    #[test]
    fn a_boss_the_model_lacks_is_far_off_and_does_not_move_the_face() {
        // A bore right all round but for a pad 2 mm proud over a twelfth of the turn (its points
        // stand for half of each step's wall as well).
        let (positions, triangles) = tube(|a| if a < std::f64::consts::TAU / 12.0 { 12.0 } else { 10.0 });
        let form = against(&positions, &triangles, bore(10.0), 0.1);
        assert!((form.split.shape_far_off - 1.0 / 12.0).abs() < 0.04, "{:?}", form.split);
        assert!(form.split.within > 0.85, "{:?}", form.split);
        assert_eq!(form.split.model_off, 0.0);
        assert!(form.faces.is_empty());
    }

    #[test]
    fn scan_past_a_faces_edge_is_the_faces_extent_not_its_place() {
        // The model's bore is right, but the scan's distances are to a model that ends halfway
        // along (the far half measured to the end's rim, 0.5 mm and more away).
        let (positions, triangles) = tube(|_| 10.0);
        let model = bore(10.0);
        let values: Vec<f32> = positions.iter().map(|p| if p.z > 20.0 { (p.z - 20.0).max(0.5) as f32 } else { 0.0 }).collect();
        let faces = vec![7u32; positions.len()];
        let form = read(&Scan::new(&positions, &triangles), &values, &faces, &BTreeMap::from([(7, model)]), 0.1, 0.3);
        assert!((form.split.extent_off - 0.475).abs() < 0.03, "{:?}", form.split);
        assert_eq!(form.split.model_off, 0.0);
        assert!(form.faces.is_empty());
    }

    #[test]
    fn a_face_with_no_shape_is_unread_and_a_point_too_far_unmatched() {
        let (positions, triangles) = tube(|_| 10.3);
        let model = bore(10.0);
        let mut values: Vec<f32> = positions.iter().map(|p| model.distance(*p) as f32).collect();
        let faces = vec![7u32; positions.len()];
        values[..96].iter_mut().for_each(|v| *v = f32::NAN);
        let form = read(&Scan::new(&positions, &triangles), &values, &faces, &BTreeMap::new(), 0.1, 0.3);
        assert!(form.split.unmatched > 0.0 && form.split.unread > 0.9, "{:?}", form.split);
        assert!((whole(&form.split) - 1.0).abs() < 1e-9);
        assert!(form.faces.is_empty());
    }
}
