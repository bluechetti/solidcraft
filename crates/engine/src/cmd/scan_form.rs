//! Scan Deviation's `form`: why a scan is off its model, face by face of the model
//! (`solidcraft_scan::form`). The model's faces are read from the kernel as the planes, cylinders,
//! cones, spheres and tori they are; a face of any other kind has no shape to compare.

use std::collections::{BTreeMap, BTreeSet};

use solidcore_record::Vec3;
use solidcraft_geom::Vec3Geom as _;
use solidcraft_kernel::FaceSurface;
use solidcraft_scan::Scan;
use solidcraft_scan::deviation::NO_FACE;
use solidcraft_scan::fit::Shape;
use solidcraft_scan::form::FaceOff;

use crate::schema::scan::{ScanForm, ScanFormFace, ScanModelSide, ScanModelSideFace, ScanModelSideFeature};

/// The most faces a reply names.
const MOST_FACES: usize = 5;

fn shape_of(surface: FaceSurface) -> Shape {
    match surface {
        FaceSurface::Plane { normal, point } => Shape::Plane { point, normal: Vec3::from(normal) },
        FaceSurface::Cylinder { origin, axis, radius } => Shape::Cylinder { point: origin, axis: Vec3::from(axis), radius },
        FaceSurface::Cone { apex, axis, half_angle } => Shape::Cone { apex, axis: Vec3::from(axis), half_angle },
        FaceSurface::Sphere { center, radius } => Shape::Sphere { center, radius },
        FaceSurface::Torus { center, axis, major, minor } => Shape::Torus { center, axis: Vec3::from(axis), major, minor },
    }
}

/// The reading of the scan `positions`/`triangles` against `model`: `values` and `faces` as
/// `solidcraft_scan::deviation::measure_on_faces` gave them against `model`'s mesh.
pub(super) fn read(
    model: &solidcraft_kernel::Body,
    positions: &[Vec3],
    triangles: &[[u32; 3]],
    values: &[f32],
    faces: &[u32],
    tolerance: f64,
    far: f64,
) -> ScanForm {
    let named: BTreeSet<u32> = faces.iter().copied().filter(|f| *f != NO_FACE).collect();
    let shapes: BTreeMap<u32, Shape> =
        named.into_iter().filter_map(|f| Some((f, shape_of(solidcraft_kernel::face_surface(model, f as usize)?)))).collect();
    let form = solidcraft_scan::form::read(&Scan::new(positions, triangles), values, faces, &shapes, tolerance, far);
    ScanForm {
        within: form.split.within,
        model_off: form.split.model_off,
        extent_off: form.split.extent_off,
        shape_off: form.split.shape_off,
        shape_far_off: form.split.shape_far_off,
        unread: form.split.unread,
        unmatched: form.split.unmatched,
        faces: form.faces.iter().take(MOST_FACES).map(face_of).collect(),
        model: None,
    }
}

/// The most features a model-side reading names.
const MOST_FEATURES: usize = 8;

/// The model's surface read against the scan, face by face (`solidcraft_scan::deviation::model_side`),
/// each face with the feature its name says made it (`feature_name` gives a feature's name by its
/// id): which features hold what the scan does not bear out. `surface` is the model meshed as
/// Scan Deviation measures against it, `scan` the scan's mesh; the same places and distances as
/// the verdict's `model_within`.
#[allow(clippy::too_many_arguments)]
pub(super) fn model_side(
    model: &solidcraft_doc::ModelBody,
    feature_name: &dyn Fn(u64) -> Option<String>,
    surface: &solidcraft_geom::Mesh,
    scan: &std::sync::Arc<solidcraft_geom::Mesh>,
    tolerance: f64,
    far: f64,
    reach: f64,
) -> ScanModelSide {
    use solidcraft_scan::deviation;
    let places = deviation::places_on_faces(surface, deviation::MOST_PLACES);
    let (tree, rim) = (super::select::scan_tree(scan), super::select::scan_rim(scan));
    let (whole, faces) = deviation::model_side(&places, deviation::Against::of(scan, &tree, &rim), tolerance, far, reach);
    let all: f64 = places.iter().map(|(_, area, _)| area).sum();
    let names = solidcraft_doc::naming::face_names(model);
    let made_by = |face: u32| names.get(face as usize).and_then(|name| solidcraft_doc::persistent_name::made_by(name)).and_then(feature_name);
    let off = |f: &deviation::FaceSide| f.side.near_off + f.side.far_off + f.side.no_scan;
    let mut by_feature: BTreeMap<String, ScanModelSideFeature> = BTreeMap::new();
    for f in faces.iter().filter(|f| off(f) > 0.0) {
        let feature = made_by(f.face).unwrap_or_else(|| "(unnamed faces)".to_owned());
        let entry =
            by_feature.entry(feature.clone()).or_insert(ScanModelSideFeature { feature, faces: 0, near_off: 0.0, far_off: 0.0, no_scan: 0.0 });
        entry.faces += 1;
        if all > 0.0 {
            entry.near_off += f.side.near_off / all;
            entry.far_off += f.side.far_off / all;
            entry.no_scan += f.side.no_scan / all;
        }
    }
    let mut features: Vec<ScanModelSideFeature> = by_feature.into_values().collect();
    features.sort_by(|a, b| (b.near_off + b.far_off + b.no_scan).total_cmp(&(a.near_off + a.far_off + a.no_scan)).then(a.feature.cmp(&b.feature)));
    features.truncate(MOST_FEATURES);
    let kind = |face: u32| match solidcraft_kernel::face_surface(&model.body, face as usize) {
        Some(FaceSurface::Plane { .. }) => "plane",
        Some(FaceSurface::Cylinder { .. }) => "cylinder",
        Some(FaceSurface::Cone { .. }) => "cone",
        Some(FaceSurface::Sphere { .. }) => "sphere",
        Some(FaceSurface::Torus { .. }) => "torus",
        None => "other",
    };
    ScanModelSide {
        within: whole.within,
        near_off: whole.near_off,
        far_off: whole.far_off,
        no_scan: whole.no_scan,
        unchecked: whole.unchecked,
        features,
        faces: faces
            .iter()
            .filter(|f| off(f) > 0.0)
            .take(MOST_FACES)
            .map(|f| ScanModelSideFace {
                face: f.face,
                kind: kind(f.face).into(),
                feature: made_by(f.face),
                near_off: f.side.near_off,
                far_off: f.side.far_off,
                no_scan: f.side.no_scan,
                at: [f.worst_at.x, f.worst_at.y, f.worst_at.z],
                off: f.worst,
            })
            .collect(),
    }
}

fn face_of(f: &FaceOff) -> ScanFormFace {
    let radius = |s: &Shape| match *s {
        Shape::Cylinder { radius, .. } | Shape::Sphere { radius, .. } => Some(radius),
        _ => None,
    };
    let half_angle = |s: &Shape| match *s {
        Shape::Cone { half_angle, .. } => Some(half_angle.to_degrees()),
        _ => None,
    };
    let way = |s: &Shape| match *s {
        Shape::Plane { normal, .. } => Some(normal),
        _ => s.axis().map(|(_, axis)| axis),
    };
    // Either way along a line is the same axis; a plane's normal is fitted either way too.
    let tilt = way(&f.best).zip(way(&f.model)).map(|(a, b)| a.dot(b).abs().min(1.0).acos().to_degrees());
    ScanFormFace {
        face: f.face,
        kind: match f.model {
            Shape::Plane { .. } => "plane",
            Shape::Cylinder { .. } => "cylinder",
            Shape::Cone { .. } => "cone",
            Shape::Sphere { .. } => "sphere",
            Shape::Torus { .. } => "torus",
        }
        .into(),
        area: f.area,
        at: [f.at.x, f.at.y, f.at.z],
        off: f.off,
        radius: radius(&f.best),
        model_radius: radius(&f.model),
        half_angle: half_angle(&f.best),
        model_half_angle: half_angle(&f.model),
        tilt,
    }
}

/// A face of the model in the wrong place or of the wrong size, in words: the verdict's note.
pub(super) fn said(form: &ScanForm) -> Option<String> {
    let worst = form.faces.first()?;
    let mut how = Vec::new();
    if let (Some(best), Some(model)) = (worst.radius, worst.model_radius) {
        how.push(format!("radius {best:.3} mm on the scan, {model:.3} in the model"));
    }
    if let (Some(best), Some(model)) = (worst.half_angle, worst.model_half_angle) {
        how.push(format!("half angle {best:.2}° on the scan, {model:.2}° in the model"));
    }
    if let Some(tilt) = worst.tilt.filter(|t| *t >= 0.01) {
        how.push(format!("{tilt:.2}° off the model's"));
    }
    Some(format!(
        "{:.1} % of the scan is beyond the tolerance of the model's own face there, though a {} placed or sized otherwise holds it; the largest, face {}: {:.0} mm² of the scan up to {:.2} mm off at [{:.1}, {:.1}, {:.1}]{}",
        100.0 * form.model_off,
        worst.kind,
        worst.face,
        worst.area,
        worst.off,
        worst.at[0],
        worst.at[1],
        worst.at[2],
        if how.is_empty() { String::new() } else { format!(" ({})", how.join("; ")) }
    ))
}
