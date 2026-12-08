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

use crate::schema::scan::{ScanForm, ScanFormFace};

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
