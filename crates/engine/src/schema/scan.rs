//! Contracts and result types for the commands in `cmd/scan.rs`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::features::FeatureResult;
use super::types::{AngleExpr, Direction3, LengthExpr, Point3};

/// The ways a scan could stand on the ground, steadiest first: its broad flat faces and the poses
/// it would rest in, then lying along its own axes. Reads only; `scan.stand_on_base` stands it on
/// one.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanBasesParams {
    /// The mesh body. Default: the selected mesh body, else the design's only mesh body.
    #[serde(default)]
    pub body: Option<String>,
    /// Explicit scans to place together, instead of `body` and its registered set.
    #[serde(default)]
    pub bodies: Option<Vec<String>>,
    /// With one named or selected scan, place only that scan and its derived geometry.
    #[serde(default)]
    pub alone: Option<bool>,
}

/// Move a scan by one of the placing moves; one undo step, kept as a Move feature. A scan already
/// in place is not moved.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanPlaceParams {
    /// The mesh body. Default: the selected mesh body, else the design's only mesh body.
    #[serde(default)]
    pub body: Option<String>,
    /// Explicit scans to place together, instead of `body` and its registered set.
    #[serde(default)]
    pub bodies: Option<Vec<String>>,
    /// With one named or selected scan, place only that scan and its derived geometry.
    #[serde(default)]
    pub alone: Option<bool>,
}

/// Lay a scan along its own directions, or square to one of its flat faces. One undo step, kept
/// as a Move feature.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanQuickAlignParams {
    /// The mesh body. Default: the selected mesh body, else the design's only mesh body.
    #[serde(default)]
    pub body: Option<String>,
    /// Explicit scans to place together, instead of `body` and its registered set.
    #[serde(default)]
    pub bodies: Option<Vec<String>>,
    /// With one named or selected scan, place only that scan and its derived geometry.
    #[serde(default)]
    pub alone: Option<bool>,
    /// What it is laid square to: `box` (its spread and the smallest box round it), `flat_face`
    /// (its largest flat face, wherever it lies, face down), or a point [x, y, z] on the scan (the
    /// flat face grown there, face down). Default `box`.
    #[serde(default)]
    pub square_to: Option<ScanSquareTo>,
}

/// What Align to Own Axes lays a scan square to.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ScanSquareTo {
    Kind(ScanSquareKind),
    Point(Point3),
}

/// Align to Own Axes's ways to square a scan.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScanSquareKind {
    Box,
    FlatFace,
}

/// Turn a scan by quarter turns about a world axis through the middle of its box, exactly (a
/// rotation of whole quarters, no rounding), then up or down until its lowest point is on the grid
/// (Z = 0), as Align to Own Axes and Stand on Base leave it. One undo step, kept as a Move feature.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanTurnParams {
    /// The mesh body. Default: the selected mesh body, else the design's only mesh body.
    #[serde(default)]
    pub body: Option<String>,
    /// Explicit scans to place together, instead of `body` and its registered set.
    #[serde(default)]
    pub bodies: Option<Vec<String>>,
    /// With one named or selected scan, place only that scan and its derived geometry.
    #[serde(default)]
    pub alone: Option<bool>,
    /// The world axis turned about: `x`, `y` or `z`.
    pub about: ScanTurnAxis,
    /// How many quarter turns, right-handed about the axis (negative the other way). Default 1.
    #[serde(default)]
    pub quarters: Option<i32>,
}

/// The world axis Turn Scan turns about.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScanTurnAxis {
    #[serde(alias = "X")]
    X,
    #[serde(alias = "Y")]
    Y,
    #[serde(alias = "Z")]
    Z,
}

/// Stand a scan on a base: the smallest turn that puts the base face down, then the base flat on
/// the grid (Z = 0) with its middle over the origin. One undo step, kept as a Move feature.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanStandParams {
    /// The mesh body. Default: the selected mesh body, else the design's only mesh body.
    #[serde(default)]
    pub body: Option<String>,
    /// Explicit scans to place together, instead of `body` and its registered set.
    #[serde(default)]
    pub bodies: Option<Vec<String>>,
    /// With one named or selected scan, place only that scan and its derived geometry.
    #[serde(default)]
    pub alone: Option<bool>,
    /// Which of `scan.bases`'s bases, from 0. Default: the steadiest, or, when the scan was last
    /// stood on a base this way and nothing has changed since, the next one. Ignored with `point`.
    #[serde(default)]
    pub base: Option<u32>,
    /// A point on the scan, in mm: the flat face around it is grown and the scan stands on it.
    /// A point on a curved wall is refused. Default: the point picked on the scan, if any.
    #[serde(default)]
    pub point: Option<Point3>,
    /// Three or more points on the scan, in mm (feet, rails, a rim): the scan stands on the plane
    /// fitted through them, the part above it. Used instead of `point` and `base`.
    #[serde(default)]
    pub points: Option<Vec<Point3>>,
}

/// A line drawn along a scan's rough mirror plane, to search near it.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanGuide {
    /// One end of the line, in mm.
    pub from: Point3,
    /// The other end, in mm.
    pub to: Point3,
    /// The way the person was looking when they drew it, from the scan toward the eye. The plane
    /// is searched near the one through the line and this direction, turned about the line by up
    /// to 40° and tilted by up to 15°. Default: straight down from above, `[0, 0, 1]`.
    #[serde(default)]
    pub toward: Option<Point3>,
}

/// Find the plane a scan is a mirror image about and keep it as a construction plane, named
/// `Symmetry Plane` (`Symmetry Plane 2`, … when that is taken), to sketch on. A plane given, or the
/// one near a guide, is kept however much of the scan matches it (the reply says how much); the
/// best plane found unasked is refused when the scan is no mirror image about it. With a region
/// chosen (`triangles`, `saved`, or what is selected on the scan), the plane is that region's:
/// found on it and measured on it alone, whatever the rest of the scan does.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanSymmetryParams {
    /// The mesh body. Default: the selected mesh body, else the design's only mesh body.
    #[serde(default)]
    pub body: Option<String>,
    /// A line along the rough mirror plane, to find that plane rather than the best one. Default:
    /// the line between the first and last points picked on the scan, if there are two.
    #[serde(default)]
    pub guide: Option<ScanGuide>,
    /// The mirror plane itself, to use as it is (the plane a dialog shows). Instead of `guide`.
    #[serde(default)]
    pub plane: Option<ScanPlane>,
    /// Keep the plane as a construction plane. Default: true; false only reports it.
    #[serde(default)]
    pub keep: Option<bool>,
    /// The region whose mirror plane is wanted: the scan's triangle numbers. Default: what is
    /// selected on the scan, else the whole scan.
    #[serde(default)]
    pub triangles: Option<Vec<u64>>,
    /// The region whose mirror plane is wanted: a kept selection (Keep Selection).
    #[serde(default)]
    pub saved: Option<String>,
}

/// Square a scan to its mirror plane: the smallest turn that lays the plane along the YZ plane,
/// then sideways until it is X = 0, so the origin's YZ plane is the mirror plane to sketch on. One
/// undo step, kept as a Move feature. A plane given, or the one near a guide, is used however much
/// of the scan matches it; the best plane found unasked is refused when the scan is no mirror image
/// about it.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanSquareParams {
    /// The mesh body. Default: the selected mesh body, else the design's only mesh body.
    #[serde(default)]
    pub body: Option<String>,
    /// Explicit scans to place together, instead of `body` and its registered set.
    #[serde(default)]
    pub bodies: Option<Vec<String>>,
    /// With one named or selected scan, place only that scan and its derived geometry.
    #[serde(default)]
    pub alone: Option<bool>,
    /// A line along the rough mirror plane, to find that plane rather than the best one. Default:
    /// the line between the first and last points picked on the scan, if there are two.
    #[serde(default)]
    pub guide: Option<ScanGuide>,
    /// The mirror plane itself, to use as it is (the plane a dialog shows). Instead of `guide`.
    #[serde(default)]
    pub plane: Option<ScanPlane>,
    /// The origin plane the mirror plane is laid on: `YZ` (the default: X = 0) or `XZ` (Y = 0,
    /// as cars, vans and aircraft are drawn: once stood on its wheels the length runs along X).
    #[serde(default)]
    pub onto: Option<String>,
    /// Keep the standing direction level. Defaults to automatic base detection for a searched plane.
    #[serde(default)]
    pub keep_base: Option<bool>,
}

/// A mirror plane given by a point and the way it faces.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanPlane {
    /// A point of the plane, in mm.
    pub point: Point3,
    /// The way the plane faces (either way; need not be unit length).
    pub normal: Direction3,
}

/// Complete a scan by its mirror image: the scan reflected in its mirror plane, and the reflected
/// triangles kept where the scan has nothing, added to the scan itself. It is a guess that the two
/// sides are alike. One undo step, kept as a Mirror Fill step of the scan's in the timeline (its
/// plane and reach only), so it can be edited, suppressed or deleted. A scan missing nothing on
/// either side is refused.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanCompleteParams {
    /// The mesh body. Default: the selected mesh body, else the design's only mesh body.
    #[serde(default)]
    pub body: Option<String>,
    /// The mirror plane to reflect in. Default: the one found near `guide`, else the best one found.
    /// A scan seen from one side matches little of itself, so this plane is used however little.
    #[serde(default)]
    pub plane: Option<ScanPlane>,
    /// A line along the rough mirror plane, to find that plane rather than the best one. Ignored
    /// with `plane`. Default: the line between the first and last points picked on the scan.
    #[serde(default)]
    pub guide: Option<ScanGuide>,
    /// How far from the scan a reflected triangle must lie to count as missing from it. Default:
    /// one and a half typical edges of the scan, or three times the plane's mismatch if more.
    #[serde(default)]
    pub reach: Option<LengthExpr>,
}

/// What `scan.complete_by_mirroring` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanCompleteResult {
    /// The scan.
    pub body: String,
    /// The mesh body the reflected triangles were added to: the scan itself (a Mirror Fill step;
    /// once a body of its own, `<scan> Mirror Fill`).
    pub fill: String,
    /// The plane reflected in, and how well the scan matches itself in it.
    pub mirror: ScanMirror,
    /// Separate pieces added, their triangles (added to the scan's) and area (mm²).
    pub pieces: usize,
    pub triangles: usize,
    pub area: f64,
    /// Corners of the pieces put on a vertex of the scan, so they meet it.
    pub joined: usize,
    /// The reach used, in mm.
    pub reach: f64,
    /// When the scan is no mirror image about the plane: what was added is right for a scan of
    /// one side of a mirror-image part, but a part that is no mirror image does not have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// The feature that keeps it, as a feature command replies.
    #[schemars(with = "FeatureResult")]
    pub feature: Value,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// A scan's mirror plane and how well the scan matches its reflection in it.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanMirror {
    /// A point of the plane over the middle of the scan, in mm.
    pub point: [f64; 3],
    /// A unit vector square to the plane.
    pub normal: [f64; 3],
    /// The typical distance from a point's reflection to the scan, over the best four fifths, in mm.
    pub rms: f64,
    /// The share of the scan whose reflection lands on the scan, 0 to 1.
    pub coverage: f64,
    /// Whether the scan is a mirror image about it: 85 % matched (or 60 % with both sides of the
    /// thing there and matching out to their ends), typically within 2 % of its size. From
    /// Complete by Mirroring: 85 % matched, since a part on one side only would get an image the
    /// thing has not.
    pub symmetric: bool,
    /// For a mirror image under 85 % of which matches: how much does not, in words. That part is
    /// the thing's own, on one side only, and is not to be taken for noise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partly: Option<String>,
}

/// What `scan.symmetry` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanSymmetryResult {
    /// The mesh body.
    pub body: String,
    /// The plane found.
    pub mirror: ScanMirror,
    /// With a region chosen: how many triangles it holds. The plane was found and measured on
    /// those alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<usize>,
    /// The construction plane that keeps it, as `construct.plane.three_points` replies, unless
    /// `keep` was false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<FeatureResult>")]
    pub plane: Option<Value>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Fit a plane or a cylinder to the part of a scan round a point on it, and keep it as a
/// construction plane or axis to model from. The region grows from the point to every connected
/// triangle that lies on the shape; a region that is not that shape is refused.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanFitParams {
    /// The mesh body. Default: the body of the point picked on a scan, else the selected mesh body,
    /// else the design's only mesh body.
    #[serde(default)]
    pub body: Option<String>,
    /// A point on the scan, in mm, where the region grows from. Default: what is selected on the
    /// scan (fitted as it is), else the point picked on the scan.
    #[serde(default)]
    pub point: Option<Point3>,
    /// With the point, the region is the scan within this length of it, fitted as it is instead of
    /// grown.
    #[serde(default)]
    pub radius: Option<LengthExpr>,
    /// The region chosen by hand instead of grown from the point: the scan's triangle numbers.
    #[serde(default)]
    pub triangles: Option<Vec<u64>>,
    /// The region chosen by hand: a kept selection (Keep Selection).
    #[serde(default)]
    pub saved: Option<String>,
    /// How far a triangle may be from the shape and still belong to it, a length above 0. Default:
    /// 0.15 % of the scan's size.
    #[serde(default)]
    pub tolerance: Option<LengthExpr>,
    /// Keep the shape as a construction plane or axis. Default: true; false only reports it.
    #[serde(default)]
    pub keep: Option<bool>,
    /// What keeps it: `construction` (a construction plane, axis or point; the default), `face` (a
    /// surface of the shape trimmed to the region the scan has of it) or `both`.
    #[serde(default)]
    pub make: Option<ScanFitMake>,
    /// Fit a point cloud's points directly, with no surface made first: the cloud's name or id.
    /// With `point` and `radius` the points within the radius of the point, else all of them.
    /// Only a construction shape is kept (`make` face needs a mesh).
    #[serde(default)]
    pub cloud: Option<String>,
    /// The shape most points lie on within `tolerance` (a random-sample consensus), so stray
    /// points (the table under a part) do not pull it: with `cloud`, and for a region chosen by
    /// hand (`triangles`, `saved`, what is selected; a region grown from a point is grown against
    /// the shape already). Default false.
    #[serde(default)]
    pub robust: Option<bool>,
    /// Values typed over the fit, kept while the rest is fitted again to the same region: the
    /// shape's numbers edited, with `rms`, `max` and `form_error` saying how far the scan lies from
    /// the shape they make. Each must be one the shape has (a plane has only `axis`, its normal).
    #[serde(default)]
    pub hold: Option<ScanFitHold>,
}

/// Values of a fitted shape kept while the rest is fitted again (`hold`).
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanFitHold {
    /// A cylinder's, cone's or torus's axis, or a plane's normal: a direction [x, y, z], not zero.
    #[serde(default)]
    pub axis: Option<[f64; 3]>,
    /// A cylinder's or sphere's radius, a length above 0.
    #[serde(default)]
    pub radius: Option<LengthExpr>,
    /// A cone's half-angle, above 0° and under 90°.
    #[serde(default)]
    pub half_angle: Option<AngleExpr>,
    /// A torus's radius to the middle of its tube, a length of 0 or more.
    #[serde(default)]
    pub major: Option<LengthExpr>,
    /// A torus's tube radius, a length above 0.
    #[serde(default)]
    pub minor: Option<LengthExpr>,
}

/// What a fitted shape is kept as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ScanFitMake {
    /// A construction plane, axis or point.
    #[default]
    Construction,
    /// A surface of the shape trimmed to the region the scan has of it.
    Face,
    /// Both.
    Both,
}

/// A fitted plane.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFittedPlane {
    /// The middle of the region, on the plane, in mm.
    pub point: [f64; 3],
    /// A unit vector square to the plane.
    pub normal: [f64; 3],
}

/// A fitted cylinder.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFittedCylinder {
    /// The middle of the region's reach along the axis, on the axis, in mm.
    pub point: [f64; 3],
    /// A unit vector along the axis.
    pub axis: [f64; 3],
    /// The radius and the diameter, in mm.
    pub radius: f64,
    pub diameter: f64,
    /// How far the region reaches along the axis, in mm.
    pub length: f64,
}

/// A fitted sphere.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFittedSphere {
    /// Its centre, in mm.
    pub center: [f64; 3],
    /// The radius and the diameter, in mm.
    pub radius: f64,
    pub diameter: f64,
}

/// A cone fitted to the scan.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanFittedCone {
    /// Its apex, and its axis (unit) from the apex the way it widens.
    pub apex: [f64; 3],
    pub axis: [f64; 3],
    /// Its half-angle, in degrees.
    pub half_angle: f64,
}

/// A torus fitted to the scan.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanFittedTorus {
    /// Its centre, and its axis (unit).
    pub center: [f64; 3],
    pub axis: [f64; 3],
    /// The radius of its middle circle and of its tube, in mm.
    pub major: f64,
    pub minor: f64,
}

/// What `scan.fit_plane`, `scan.fit_cylinder`, `scan.fit_sphere`, `scan.fit_cone` and
/// `scan.fit_torus` return.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFitResult {
    /// The mesh body, or with `cloud` the point cloud's name.
    pub body: String,
    /// The plane fitted (`scan.fit_plane`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<ScanFittedPlane>,
    /// The cylinder fitted (`scan.fit_cylinder`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cylinder: Option<ScanFittedCylinder>,
    /// The sphere fitted (`scan.fit_sphere`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sphere: Option<ScanFittedSphere>,
    /// The cone fitted (`scan.fit_cone`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cone: Option<ScanFittedCone>,
    /// The torus fitted (`scan.fit_torus`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torus: Option<ScanFittedTorus>,
    /// How many triangles the region holds (0 for a point cloud), and its area in mm².
    pub triangles: usize,
    pub area: f64,
    /// With `cloud`: how many points were fitted to, and how many of them lie on the shape (all
    /// of them unless `robust`; the figures below are of those).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inliers: Option<usize>,
    /// The region's points' distance from the shape: root mean square and largest, in mm.
    pub rms: f64,
    pub max: f64,
    /// The spread of the region's points' signed distances from the shape, largest less smallest,
    /// in mm: its form error.
    pub form_error: f64,
    /// How far round its axis a cylinder's or a cone's region goes, in degrees: 360 less the widest
    /// gap between its points. Under 90° the radius is uncertain, and `warning` says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage_deg: Option<f64>,
    /// The share of the region's area that is surface the scanner never saw (filled, mirrored,
    /// made from sparse points), when any is, and what that means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unseen: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// The construction plane, axis or point that keeps it, as the construction command replies,
    /// unless `keep` was false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<FeatureResult>")]
    pub feature: Option<Value>,
    /// The trimmed face, with `make` face or both: the surface body and the features that made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<ScanFitFace>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// The trimmed face a fitted shape was kept as.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFitFace {
    /// The surface body.
    pub surface: String,
    /// The sketch its outline or profile is drawn in.
    pub sketch: u64,
    /// The feature that made it (Patch or Surface Revolve), as that command replies.
    #[schemars(with = "FeatureResult")]
    pub feature: Value,
    /// How far round its axis it turns, in degrees (a plane: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep: Option<f64>,
}

/// Measure how far a scan is from the model built from it and colour the scan by it in the
/// viewport: within the tolerance one colour, above and below it two others, deepening to the
/// limit. A view, not a change to the design: no undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanDeviationParams {
    /// The scan (mesh body). Default: the selected mesh body, else the design's only mesh body.
    #[serde(default)]
    pub scan: Option<String>,
    /// The model it is measured against: a solid or surface body, or a mesh body (a CAD model that
    /// came as an STL). Default: the selected solid or surface body, else the design's only one;
    /// with none, the only other mesh body.
    #[serde(default)]
    pub body: Option<String>,
    /// How far off still counts as on the model, a length above 0. Default: the scan's tolerance (`scan.tolerance`): the one kept, else three times its noise, at least 0.1 mm.
    #[serde(default)]
    pub tolerance: Option<LengthExpr>,
    /// Where the colours stop deepening, a length above the tolerance. Default: 0.5 mm. Points
    /// more than four times as far count as parts of the scan the model leaves out.
    #[serde(default)]
    pub limit: Option<LengthExpr>,
    /// True: the limit is read from the scan instead, the distance 99 % of the measured points lie
    /// within (at least just above the tolerance), so a few stray points do not wash out the
    /// colours of the rest. Not with `limit`. Default: false.
    #[serde(default)]
    pub auto_limit: Option<bool>,
    /// The colours in steps instead of a smooth scale: 0 (smooth, the default) or 2 to 12 steps on
    /// each side of within.
    #[serde(default)]
    pub bands: Option<u32>,
    /// Places on the scan whose distances are labelled in the view, each read at the scan point
    /// nearest it (`scan.deviation_pin` adds them by clicking). Default: none.
    #[serde(default)]
    pub pins: Option<Vec<Point3>>,
    /// True: the reply also says why the scan is off the model, face by face of the model
    /// (`form`). Against a solid or surface body only. Default: false.
    #[serde(default)]
    pub form: Option<bool>,
    /// True: the reply also reads the part of the scan selected (`region`): its size, the shapes
    /// it lies on and the deviation on it alone. Default: false.
    #[serde(default)]
    pub selected: Option<bool>,
    /// False takes the map away again. Default: true.
    #[serde(default)]
    pub show: Option<bool>,
}

/// A scan point labelled with its distance from the model.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanDeviationPin {
    /// Where on the scan, mm.
    pub at: [f64; 3],
    /// Its distance from the model, mm: outside it positive, inside negative.
    pub value: f64,
}

/// Take the reference markers (small spheres) off a scan: the one at `at` fitted and every other
/// of its radius found, or the ones given; the holes they leave closed. Kept as a Scan Clean step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanMarkersParams {
    /// The scan (mesh body). Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// A place on one marker: it is fitted there, and every other marker of its radius found.
    #[serde(default)]
    pub at: Option<Point3>,
    /// The markers' centres, instead of `at` (with `radius`).
    #[serde(default)]
    pub centres: Option<Vec<Point3>>,
    /// The markers' radius, with `centres`.
    #[serde(default)]
    pub radius: Option<LengthExpr>,
    /// How far a point may be off a marker's sphere and still be on it. Default: from the fit.
    #[serde(default)]
    pub tolerance: Option<LengthExpr>,
    /// Shape each patch to carry the surface across. Default: true.
    #[serde(default)]
    pub fair: Option<bool>,
    /// True finds the markers and changes nothing. Default: false.
    #[serde(default)]
    pub preview: Option<bool>,
    /// Write the scan back into its Insert Mesh feature instead of adding a step.
    #[serde(default)]
    pub in_place: Option<bool>,
    /// The step's name.
    #[serde(default)]
    pub name: Option<String>,
}

/// What `scan.remove_markers` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanMarkersResult {
    pub body: String,
    /// The markers' radius, mm, and their centres.
    pub radius: f64,
    pub centres: Vec<[f64; 3]>,
    /// Triangles taken off, holes closed and holes that could not be (none on a preview).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_triangles: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filled: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<usize>,
    /// The scan's triangles after.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triangles: Option<usize>,
    /// The Scan Clean step (or Insert Mesh feature, `in_place`) that keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<u64>,
    /// `false` when the scan needed nothing of this step: it is as it was, no step was added, and
    /// `note` says why. Left out when the step was done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// The model's faces whose mesh, which the scan is measured against, lies farther from the face
/// than a quarter of the tolerance: a distance read on one of them can be that far out.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanDeviationMeshOff {
    /// How many faces.
    pub faces: usize,
    /// The farthest any of their triangles lies from its face, mm.
    pub worst: f64,
    /// The share of the model's surface those faces are, 0 to 1 (the part of each that lies off
    /// is usually far smaller).
    pub share: f64,
}

/// Whether the scanned thing clears a solid, measured on the solid's exact faces.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanDeviationClearance {
    /// No point of the scan lies in the solid's material by more than the tolerance.
    pub fits: bool,
    /// The least gap between the scan and the solid where the scan is outside it (mm), and the
    /// scan point there. 0 where they touch. None when no point of the scan is outside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap_at: Option<[f64; 3]>,
    /// The share of the scan's points in the solid's material by more than the tolerance (0–1),
    /// how deep the deepest is (mm) and where. Deeper than Deviation measures (four times its
    /// `limit`) the depth is read off a sample of the points there: at least this deep.
    pub inside: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deepest: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deepest_at: Option<[f64; 3]>,
}

/// A patch of the scan beyond the tolerance on one side of the model.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanDeviationRegion {
    /// `below` (inside the model) or `above` (outside it).
    pub side: String,
    /// Its area on the scan (mm²), the volume between it and the model (mm³), and its largest
    /// distance from the model (mm) with the place.
    pub area: f64,
    pub volume: f64,
    pub deepest: f64,
    pub at: [f64; 3],
}

/// Parameters of `scan.remove_and_fill`: part of the scan taken off (a stamp, a boss, a sprue, a
/// sticker) and the holes that leaves closed. Kept as a Scan Clean step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanRemoveFillParams {
    /// The scan (mesh body). Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// The part to take off, a point on it with `grow` or `radius`: the face grown from the point
    /// as Select on Scan's Region grows it (degrees, 1 to 90; `true`: 30), or the scan within
    /// `radius` mm of it.
    #[serde(default)]
    pub point: Option<Point3>,
    #[serde(default)]
    pub grow: Option<Value>,
    #[serde(default)]
    pub radius: Option<f64>,
    /// A kept selection's triangles (Keep Selection).
    #[serde(default)]
    pub saved: Option<String>,
    /// What is selected on the scan. A selection is never taken unless asked.
    #[serde(default)]
    pub selected: Option<bool>,
    /// The area as the step keeps it: `{triangles: the scan's count, runs: [[first, count], …]}`.
    #[serde(default)]
    pub area: Option<Value>,
    /// Shape each patch to carry the surface round it across. Default: true.
    #[serde(default)]
    pub fair: Option<bool>,
    /// Write the scan back into its Insert Mesh feature instead of adding a step.
    #[serde(default)]
    pub in_place: Option<bool>,
    /// The step's name.
    #[serde(default)]
    pub name: Option<String>,
}

/// What `scan.remove_and_fill` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanRemoveFillResult {
    pub body: String,
    /// Triangles taken off.
    pub removed_triangles: usize,
    /// Holes the removal opened that were closed, and those that could not be.
    pub filled: usize,
    pub failed: usize,
    /// Triangles the patches added.
    pub added_triangles: usize,
    /// Places where the removal reached the scan's own edge: a bite out of the rim, left open.
    pub open_to_edge: usize,
    /// The scan's triangles after.
    pub triangles: usize,
    /// The Scan Clean step (or Insert Mesh feature, `in_place`) that keeps it.
    pub feature: u64,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Why a scan is off its model, as shares of the scan's area that add up to 1. Each scan point is
/// read against the model face nearest it and against the best plane, cylinder, cone, sphere or
/// torus of that face's own kind, placed and sized freely on the scan there.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ScanForm {
    /// Within the tolerance of the model.
    pub within: f64,
    /// Beyond the tolerance of the model, within it of the best shape of the face's kind: the
    /// model's face is in the wrong place or of the wrong size (`faces` says which and by how much).
    pub model_off: f64,
    /// Beyond the tolerance of the model, yet on the model face's own surface carried past its
    /// edge: the face ends short there (a hole, a cut or a neighbour the part does not have).
    pub extent_off: f64,
    /// Beyond the tolerance of even that best shape, by no more than `far`: the part itself is off
    /// the shape there (out of round, bowed), or the model's face is of the wrong kind.
    pub shape_off: f64,
    /// Farther than `far` from that best shape: a feature the model lacks, or another shape.
    pub shape_far_off: f64,
    /// Beyond the tolerance of that best shape in a small patch with a step round it, on a face
    /// that otherwise fits: lettering, a mark, a seam (`details` says where). A feature the model
    /// lacks; it is judged like any other.
    #[serde(default)]
    pub detail: f64,
    /// Beyond the tolerance on a model face with too little of the scan on it to settle a shape
    /// of its kind: nothing is read from it either way.
    #[serde(default)]
    pub weak: f64,
    /// Beyond the tolerance on a model face no shape is read for: a spline, a swept or revolved
    /// face.
    pub unread: f64,
    /// Too far from the model to measure.
    pub unmatched: f64,
    /// How many of the model's faces the scan read a shape for, and how many of them weakly.
    #[serde(default)]
    pub read_faces: usize,
    #[serde(default)]
    pub weak_faces: usize,
    /// The weak faces by kind, the largest share of the scan first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weak_kinds: Vec<ScanFormWeakKind>,
    /// How many patches of detail, and the largest by area (five at most).
    #[serde(default)]
    pub detail_patches: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<ScanFormDetail>,
    /// The model's faces in the wrong place or of the wrong size, the largest area first (five
    /// at most).
    pub faces: Vec<ScanFormFace>,
    /// The other way round: the model's surface by how the scan bears it out, and which features
    /// made what the scan does not bear out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ScanModelSide>,
    /// Where the part itself stands turned from a model that keeps the design's intent: a model
    /// plane parallel to another of the model's, which the scan reads surely as the same plane
    /// turned by 0.02 to 0.5 degrees, moving it by no more than three tolerances (a casting a
    /// tenth of a degree out of square). Reported on its own; nothing of the model changes. A
    /// plane off by its depth, or turned more, stays the model's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub part_deviation: Vec<ScanPartDeviation>,
    /// `within` with the part's deviation set aside: each scan point on a turned face measured
    /// from the face turned as the part is, its depth and all else as the model has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within_aside: Option<f64>,
}

/// One model face the part stands turned from (`ScanForm::part_deviation`).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ScanPartDeviation {
    /// The model's face.
    pub face: u32,
    /// What the part does there: `tilt`, the face turned.
    pub kind: String,
    /// How far it is turned, in degrees.
    pub degrees: f64,
    /// The most the turn moves the face where the scan is, in mm.
    pub span: f64,
    /// The scan's area on the face, mm².
    pub area: f64,
}

/// The model's surface by how the scan bears it out, as shares of its area that add up to 1, and
/// the features and faces that hold what is beyond the tolerance.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ScanModelSide {
    /// The scan within the tolerance of it.
    pub within: f64,
    /// The scan near but off: beyond the tolerance, no farther than `far`. A face in the wrong
    /// place or of the wrong size, a round of another radius, a wall that should lean.
    pub near_off: f64,
    /// The scan farther than `far` but within reach: material of another shape than the part's.
    pub far_off: f64,
    /// No scan within reach: material the part does not have.
    pub no_scan: f64,
    /// Past the scan's open rim: the scan cannot say (left out of the verdict's `model_within`).
    pub unchecked: f64,
    /// The features whose faces hold the most of the model beyond the tolerance, the most first
    /// (eight at most), each with what it holds as shares of the model's whole surface.
    pub features: Vec<ScanModelSideFeature>,
    /// The faces that hold the most, the most first (five at most), in mm².
    pub faces: Vec<ScanModelSideFace>,
    /// `within` with the part's deviation set aside (`ScanForm::part_deviation`): the model's
    /// places on a turned face moved onto it turned as the part is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within_aside: Option<f64>,
}

/// What one feature's faces hold of the model's surface beyond the tolerance of the scan.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ScanModelSideFeature {
    /// The feature's name; `(unnamed faces)` for faces no feature's name is read from.
    pub feature: String,
    /// How many of its faces have any area beyond the tolerance.
    pub faces: usize,
    /// Shares of the model's whole surface.
    pub near_off: f64,
    pub far_off: f64,
    pub no_scan: f64,
}

/// One face of the model with area beyond the tolerance of the scan.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ScanModelSideFace {
    /// The face's index in the model.
    pub face: u32,
    /// plane | cylinder | cone | sphere | torus | other.
    pub kind: String,
    /// The feature that made it, where its name says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// Its area (mm²) near but off, far off and with no scan near.
    pub near_off: f64,
    pub far_off: f64,
    pub no_scan: f64,
    /// Its place farthest from the scan, and how far (mm).
    pub at: [f64; 3],
    pub off: f64,
}

/// A model face in the wrong place or of the wrong size.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ScanFormFace {
    /// The face's index in the model.
    pub face: u32,
    /// plane | cylinder | cone | sphere | torus.
    pub kind: String,
    /// The scan's area on it (mm²) beyond the tolerance of the model that the best shape holds.
    pub area: f64,
    /// The farthest such scan point from the model, and how far (mm, outside the model positive).
    pub at: [f64; 3],
    pub off: f64,
    /// A cylinder's or sphere's radius (mm): the best shape's, and the model's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_radius: Option<f64>,
    /// A cone's half angle (degrees): the best shape's, and the model's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub half_angle: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_half_angle: Option<f64>,
    /// The angle (degrees) between the best shape's axis, or a plane's normal, and the model's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<f64>,
    /// The scan wholly on the face: its area (mm²), how many independent readings that is, its
    /// root-mean-square distance from the best shape (mm: the part's form and the scan's noise),
    /// the noise alone (mm: what neighbouring points differ by), and how far the least settled
    /// freedom of the best shape may be off (mm of the surface's movement, one standard
    /// deviation).
    #[serde(default)]
    pub scan_area: f64,
    #[serde(default)]
    pub readings: f64,
    #[serde(default)]
    pub rms: f64,
    #[serde(default)]
    pub noise: f64,
    #[serde(default)]
    pub unsure: f64,
}

/// The model's weak faces of one kind.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ScanFormWeakKind {
    /// plane | cylinder | cone | sphere | torus.
    pub kind: String,
    /// How many faces, and how many of them for too few readings (the rest: a freedom of the
    /// shape too unsure).
    pub faces: usize,
    pub few: usize,
    /// The share of the scan beyond the tolerance on them.
    pub share: f64,
    /// The median unsureness (mm) of those with readings enough.
    pub unsure: f64,
}

/// A patch of the scan raised above or sunk below a model face that otherwise fits.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ScanFormDetail {
    /// The face's index in the model.
    pub face: u32,
    /// The scan's area in the patch (mm²).
    pub area: f64,
    /// Its top (the bottom of a sunk one), and how far that is from the face's best shape (mm,
    /// outside positive).
    pub at: [f64; 3],
    pub height: f64,
}

/// What `scan.deviation` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanDeviationResult {
    /// Whether the map is shown now.
    pub shown: bool,
    /// The scan and the model measured (when shown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Over the points within reach, in mm: root mean square, mean, and the largest above (outside
    /// the model) and below (inside it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_above: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_below: Option<f64>,
    /// The share of the points within reach that are within the tolerance, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<f64>,
    /// The share of all the scan's points within the tolerance, those too far from the model to
    /// count (`unmatched`) taken as not within, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within_all: Option<f64>,
    /// The other way round, the model against the scan: the share of the model's surface with the
    /// scan within the tolerance of it (`model_within`), the share with any scan within reach
    /// (`model_covered`), the largest distance where there is (`model_max`, mm) and the place on
    /// the model farthest from the scan (`model_farthest_at`). Material the scan does not have (a
    /// hole filled in, a boss made up) shows only here. `model_unchecked` is the share of the
    /// model's surface past the scan's open rim (a hole in the scan, a side the scanner did not
    /// see): the scan cannot say whether it is right, so `model_within` is a share of the rest;
    /// absent when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_within: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_covered: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_unchecked: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_farthest_at: Option<[f64; 3]>,
    /// How far apart counts as far off, mm: three tolerances, at most the limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub far: Option<f64>,
    /// The shares far off: of all the scan's points from the model (`far_off`, those too far to
    /// measure among them) and of the model's surface from the scan (`model_far_off`). A feature
    /// missing, made up or of another shape is a small share of the whole, and far off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub far_off: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_far_off: Option<f64>,
    /// Whether the fit passes, both ways: at least `needs` of all the scan's points are within the
    /// tolerance of the model (`within_all`) and at least `needs` of the model's surface the scan
    /// can check has the scan within the tolerance of it (`model_within`), no more than 0.1 % of
    /// either is far off (`far_off`, `model_far_off`) and no region a feature wide lies beyond the
    /// tolerance. The fit alone: `scan.verdict` also reads the plan's regions and the timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passes: Option<bool>,
    /// The share that must be within the tolerance, each way, to pass: the plan's target for the
    /// scan (`scan.plan`), 0.90 with no plan. The same share `scan.verdict` asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<f64>,
    /// Where the tolerance comes from: given (to this call) | kept (set for the scan) |
    /// from_noise (three times the scan's noise) | default (0.1 mm).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance_source: Option<String>,
    /// Why it does not pass, in words; absent when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why_not: Option<String>,
    /// Set when the design is rolled back: the model measured is the one as of the history
    /// marker, the features after it not built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolled_back: Option<String>,
    /// How many scan points were measured, and how many were too far from the model to count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unmatched: Option<usize>,
    /// The tolerance and the limit used, in mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
    /// Where the largest distance above and the largest below are (labelled in the view).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_above_at: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_below_at: Option<[f64; 3]>,
    /// What lies beyond the tolerance, as area on the scan (mm²) and volume between the scan and
    /// the model (mm³; each scan point's distance times the area it stands for): `below` inside
    /// the model (material missing: wear, a dent), `above` outside it. Neither needs to be closed.
    /// For these, and for `regions`, a point's distance is to the model face it faces, so a dent
    /// beside a wall or a step is not measured against the wall (`max_below` and the colours are
    /// still to the nearest of the model).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_below: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_above: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_below: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_above: Option<f64>,
    /// The patches beyond the tolerance (joined along the scan's edges, one side of the model
    /// each), the largest volumes first, at most 8, and how many there are in all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<ScanDeviationRegion>,
    /// Against a solid body: whether the scanned thing clears it (a tool in its foam pocket, a
    /// part in its nest), and by how much. The scan's points are sorted by the model's mesh and
    /// the nearest and the deepest of them measured on the solid's exact faces; points too far
    /// off to be measured are still asked whether they are in its material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance: Option<ScanDeviationClearance>,
    /// Set when some of the model's faces could not be meshed within a quarter of the tolerance
    /// (a face folded or wavy enough to stop the mesher at its cap of points).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_mesh_off: Option<ScanDeviationMeshOff>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regions_found: Option<usize>,
    /// The colour steps on each side of within, 0 for a smooth scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bands: Option<u32>,
    /// With `selected`: the part of the scan selected, read on this measurement: `{scan, triangles,
    /// area, low, high, shapes?: [{kind, share, radius?, ...}], deviation?: {body, tolerance, within,
    /// rms, max_above, max_below, unmatched}}`; absent when nothing is selected on the scan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<serde_json::Map<String, serde_json::Value>>")]
    pub region: Option<serde_json::Value>,
    /// With `form`: why the scan is off the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<ScanForm>,
    /// The labelled places, each with its distance.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<ScanDeviationPin>,
    /// The share of the scan's area that is surface its scanner never saw (measured all the same),
    /// when any is, and what that means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unseen: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Label a place on the scan with its distance from the model while Scan Deviation's map is shown,
/// or take labels off. A view, not a change to the design: no undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanDeviationPinParams {
    /// The place, read at the scan point nearest it.
    #[serde(default)]
    pub at: Option<Point3>,
    /// Takes off the label at this index (0 is the first added).
    #[serde(default)]
    pub remove: Option<usize>,
    /// True takes off every label.
    #[serde(default)]
    pub clear: Option<bool>,
}

/// What `scan.deviation_pin` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanDeviationPinResult {
    /// The label added (with `at`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<ScanDeviationPin>,
    /// above, below or within: where the added place lies against the model and the tolerance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    /// Every label now shown.
    pub pins: Vec<ScanDeviationPin>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Fit a smooth surface to the part of a scan round a point on it and keep it as a surface body
/// (an imported B-spline surface, one undo step). An area that wraps round is refused.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanFitSurfaceParams {
    /// The mesh body. Default: the body of the point picked on a scan, else the selected mesh body,
    /// else the design's only mesh body.
    #[serde(default)]
    pub body: Option<String>,
    /// A point on the scan, in mm, the middle of the area to fit. Default: what is selected on
    /// the scan (fitted as it is), else the point picked on it.
    #[serde(default)]
    pub point: Option<Point3>,
    /// The region chosen by hand instead of grown from the point: the scan's triangle numbers.
    #[serde(default)]
    pub triangles: Option<Vec<u64>>,
    /// The region chosen by hand: a kept selection (Keep Selection).
    #[serde(default)]
    pub saved: Option<String>,
    /// How far from the point the area reaches, a length above 0. Default: a tenth of the scan's
    /// size.
    #[serde(default)]
    pub radius: Option<LengthExpr>,
    /// Control points each way, 4 to 30. Default: 8, or with `tolerance` as many as bring the
    /// surface within half of it (from 6, stopping where more no longer help). More follow finer
    /// shape.
    #[serde(default)]
    pub controls: Option<u32>,
    /// How smooth against how close, 0 to 1. Default: 0.1.
    #[serde(default)]
    pub smoothing: Option<f64>,
    /// How close the surface must come to the scan, a length above 0: with no `controls`, the
    /// control points are chosen to come within half of it. Default: none (8 control points).
    #[serde(default)]
    pub tolerance: Option<LengthExpr>,
    /// Trim the surface to the area's outline (seen square to the way the area faces), keeping
    /// the piece under the point. Default: false (the surface spans the area's bounding rectangle).
    #[serde(default)]
    pub trim: Option<bool>,
    /// The whole face round the point, with no radius: the area grows until the surface turns away
    /// (about 70° from the way it faces at the point). Default: false (the area within `radius`).
    #[serde(default)]
    pub whole_face: Option<bool>,
}

/// What `scan.fit_surface` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFitSurfaceResult {
    /// The scan.
    pub body: String,
    /// The surface body made.
    pub surface: String,
    /// The scan's points' distance from the surface: root mean square and largest, in mm.
    pub rms: f64,
    pub max: f64,
    /// How many scan points it was fitted to, and its control points each way.
    pub points: usize,
    pub controls: usize,
    /// Where the surface is wrong (Surface Check on it): folds (it doubles back), pinches (it
    /// narrows to nothing) and crossings (it passes through itself). A region too intricate for one
    /// surface, with deep crevices or curling over itself, folds.
    pub folds: usize,
    pub pinches: usize,
    pub crossings: usize,
    /// Said when the surface folds, pinches or crosses itself (what to do instead), or when it was
    /// asked to be trimmed and is kept untrimmed (the kernel refused every outline tried).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// The feature that keeps it, as a feature command replies.
    #[schemars(with = "FeatureResult")]
    pub feature: Value,
    /// With `trim`: the Trim that cut it to the area's outline, as `surface.trim` replies.
    /// With `trim_in_uv`: how it was trimmed in its own (u, v), `{route: "uv", smooth, corners,
    /// holes, holes_filled, loops_cut, largest_cut_mm, gap_mm, area_mm2}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trimmed: Option<Value>,
    /// With `trim`: the outline it was trimmed along (absent when it is kept untrimmed). Any but
    /// the first try is not the area's outline as read, and `warning` says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_outline: Option<ScanTrimOutline>,
    /// With `trim`: each outline the kernel refused before that, in order, with its reason.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trim_refusals: Vec<ScanTrimRefusal>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// The outline a fitted surface was trimmed along: which of the tries, and how it was drawn.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ScanTrimOutline {
    /// Which try took, from 1: the first is the area's outline as read.
    pub attempt: usize,
    /// How many times looser than asked the outline was thinned (1: as asked).
    pub looser: f64,
    /// Inlets narrower than this share of the outline's size were filled first (0: none): there
    /// the surface runs over a gap in the area.
    pub inlets_filled: f64,
}

/// One outline the kernel would not trim a fitted surface along.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ScanTrimRefusal {
    /// Which try, from 1, how many times looser than asked it was thinned and the share under
    /// which its inlets were filled, as [`ScanTrimOutline`] gives them.
    pub attempt: usize,
    pub looser: f64,
    pub inlets_filled: f64,
    /// Why it was refused: the kernel's own words, or why the outline could not be drawn.
    pub why: String,
}

/// One control point of a surface moved: its place in the net and where it goes (one of `to` or
/// `along`).
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanControlMove {
    /// The control point, `[u, v]`: its column along u and row along v, from 0.
    pub point: [u32; 2],
    /// Where it goes, in mm.
    #[serde(default)]
    pub to: Option<Point3>,
    /// How far it goes along the way the surface faces there (negative the other way).
    #[serde(default)]
    pub along: Option<LengthExpr>,
}

/// Edit a surface Fit Surface made by its control points: move some, and fit those round them, or
/// all the others, to the scan again with the moved ones held. One undo step; the surface keeps
/// its name.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanEditSurfaceParams {
    /// The surface body. Default: the selected one, else the design's only one.
    #[serde(default)]
    pub surface: Option<String>,
    /// Edit the source Scan Surface feature as it was before later operations, by feature id.
    #[serde(default)]
    pub feature: Option<u64>,
    /// The whole control net, u fastest (as many points as the surface has).
    #[serde(default)]
    pub points: Option<Vec<Point3>>,
    /// Control points moved.
    #[serde(default)]
    pub moves: Option<Vec<ScanControlMove>>,
    /// Control points kept where they are when refitting, besides those moved.
    #[serde(default)]
    pub hold: Option<Vec<[u32; 2]>>,
    /// Which control points are fitted to the scan again: `none`, `around` (the ring of two round
    /// each point moved or held) or `all` (every point not moved or held). Default: none.
    #[serde(default)]
    pub refit: Option<String>,
    /// The scan to refit to. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub scan: Option<String>,
    /// A whole new net, its shape changed (more or fewer points, other knots): given alone.
    #[serde(default)]
    pub net: Option<ScanNet>,
    /// How far a scan point may be from the surface to count as under it. Default: a tenth of the
    /// control net's size, at least 1 mm.
    #[serde(default)]
    pub reach: Option<LengthExpr>,
    /// A soft selection: the points within this distance of a point moved or slid go with it, less
    /// the further they are (none from the distance out), and are held when refitting. Default: 0,
    /// only the points named move.
    #[serde(default)]
    pub falloff: Option<LengthExpr>,
    /// Points slid along the surface instead of moved through space: the net slides over the
    /// surface, which keeps its shape as far as its points allow. Not with `moves` or `points`.
    #[serde(default)]
    pub slide: Option<ScanSlide>,
    /// Points on the surface moved (the surface runs through where each goes), as points on a
    /// surface are dragged; on a Free Form of several faces, the way to edit it besides `faces`.
    #[serde(default)]
    pub dots: Option<Vec<ScanDotMove>>,
    /// With `dots`: `hold` (the default: the surface still runs through every other point on it)
    /// or `follow` (the points round a dot moved go with it, smoothly).
    #[serde(default)]
    pub neighbours: Option<String>,
    /// Every face of the surface as it now is (a Free Form's network, faces added), given alone.
    /// Faces that share no side with the rest are kept as surfaces of their own (`pieces`).
    #[serde(default)]
    pub faces: Option<Vec<ScanNet>>,
    /// Shared edges to cut when keeping `faces` (or the current faces). Each edge may be named by
    /// a nearby point or its ends; by default the cut follows through regular corners to the
    /// boundary. The separated pieces become separate surface bodies.
    #[serde(default)]
    pub split_edges: Option<Vec<ScanEdgePick>>,
    /// Shared edges of a Free Form of several faces made sharp: the faces are no longer held
    /// tangent across each, and the points near it are fitted to the scan again, so they take the
    /// scan's edge there. The design keeps a crease where the faces still meet smoothly. Given alone, or with
    /// `uncrease`.
    #[serde(default)]
    pub crease: Option<Vec<ScanEdgePick>>,
    /// Creased edges made smooth again: the faces held tangent across each, the points near it
    /// fitted to the scan again. Given alone, or with `crease`.
    #[serde(default)]
    pub uncrease: Option<Vec<ScanEdgePick>>,
    /// A smoothing brush dabbed at places on the surface: the points on it within the radius of
    /// each are evened out, more toward its middle, and kept on the scan. Given alone.
    #[serde(default)]
    pub brush: Option<ScanBrush>,
    /// The Free Form smoothed as a whole (Edit Surface's Smooth): `true` or {strength, passes,
    /// snap}. Given alone.
    #[serde(default)]
    pub smooth: Option<Value>,
    /// A face of a Free Form of several faces taken away (with Symmetry its mirror image too); the
    /// last face, and one between others, stay. Given alone.
    #[serde(default)]
    pub delete_face: Option<ScanFacePick>,
    /// A corner on the Free Form's edge dropped onto another: the two are one point, and two open
    /// sides whose ends then meet are sewn into one shared edge (held tangent where the faces go on
    /// from each other). Given alone.
    #[serde(default)]
    pub weld: Option<ScanWeld>,
    /// Points on the surface turned, scaled or lined up together. Given alone.
    #[serde(default)]
    pub arrange: Option<ScanArrange>,
    /// Symmetry turned off keeping one half: the faces on the far side of the plane taken away.
    /// Given alone.
    #[serde(default)]
    pub keep_half: Option<ScanKeepHalf>,
    /// With `faces`: the shared edges creased or held smooth by hand among them, kept in the design
    /// (Edit Surface's OK sends them). Default: the edges the design keeps.
    #[serde(default)]
    pub kept_edges: Option<ScanKeptEdges>,
    /// The plane the Free Form is kept a mirror image in (`YZ`, `XZ`, `XY`, a construction plane's
    /// name such as Find Symmetry's `Symmetry Plane`, `{point, normal}`, or `none`), with an edit
    /// of a Free Form of several faces: each dot's twin moves to the mirror image of where it goes,
    /// a dot on the plane stays on it, and the Free Form is kept an exact mirror image; the design
    /// keeps the plane. Default: the plane the design keeps for the Free Form (Mirror Free Form).
    /// A plane the Free Form is not a mirror image in is refused (`scan.mirror_free_form` mirrors
    /// a half).
    #[serde(default)]
    pub symmetry: Option<Value>,
}

/// Mirror a Free Form modelled on one side of a plane: its edges within the gap are put onto the
/// plane, and its mirror image is added, joined to it there, so it is one Free Form that Edit
/// Surface's Symmetry keeps a mirror image. One that is a mirror image already is left as it
/// is. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanMirrorFreeFormParams {
    /// The Free Form. Default: the selected one, else the one made last.
    #[serde(default)]
    pub surface: Option<String>,
    /// The plane: `YZ`, `XZ`, `XY`, a construction plane's name (Find Symmetry's `Symmetry
    /// Plane`), or `{point, normal}`.
    pub plane: Value,
    /// How far from the plane an edge may be to be put onto it. Default: a tenth of the net's
    /// size, at least 1 mm.
    #[serde(default)]
    pub gap: Option<LengthExpr>,
}

/// What `scan.mirror_free_form` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanMirrorFreeFormResult {
    /// The Free Form, and how many faces it has now.
    pub surface: String,
    pub faces: usize,
    /// `mirrored` (a half mirrored: `added` faces, `onto` points put onto the plane) or `already`
    /// (a mirror image as it was; nothing changed).
    pub how: String,
    pub added: usize,
    pub onto: usize,
    /// How many pairs of points the Free Form has, and how many points lie on the plane.
    pub pairs: usize,
    pub on_plane: usize,
    /// How far from tangent the faces meet at worst where they are held tangent, in degrees.
    pub kink: f64,
    /// The Import feature that keeps the Free Form.
    pub feature: u64,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// A smoothing brush dabbed on a surface.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanBrush {
    /// Where it is dabbed, in order (1 to 10000 places).
    pub points: Vec<Point3>,
    /// How far round each place it reaches: the points on the surface within it are smoothed,
    /// less the further out they are.
    pub radius: LengthExpr,
    /// How hard, 0 to 1 (default 0.5).
    #[serde(default)]
    pub strength: Option<f64>,
    /// How many times each dab is applied, 1 to 100 (default 4); at most 2000 in all.
    #[serde(default)]
    pub passes: Option<u32>,
    /// Whether the points are kept on the scan (default true); off, the surface is faired.
    #[serde(default)]
    pub snap: Option<bool>,
}

/// Points on a surface moved as a group: one of `turn`, `scale` or `line_up`.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanArrange {
    /// The points, two or more: for each place, the point on the surface nearest it.
    pub points: Vec<Point3>,
    /// What they turn about or scale from. Default: the middle of them.
    #[serde(default)]
    pub centre: Option<Point3>,
    /// Turned by this angle, the way a right hand's fingers curl round `about`.
    #[serde(default)]
    pub turn: Option<AngleExpr>,
    /// With `turn`: `x`, `y`, `z`, a direction `[x, y, z]`, or `normal` (the default), the way the
    /// surface faces over the points.
    #[serde(default)]
    pub about: Option<Value>,
    /// Each this many times as far from the centre as it was (above 0, at most 1000).
    #[serde(default)]
    pub scale: Option<f64>,
    /// `x`, `y` or `z`: all given the centre's X, Y or Z (`z` makes them level).
    #[serde(default)]
    pub line_up: Option<String>,
}

/// A shared edge of a Free Form: by a point near it, or by its two ends. For a crease, one point of it.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanEdgePick {
    /// The shared edge nearest this place (within the reach).
    #[serde(default)]
    pub at: Option<Point3>,
    /// Or: the edge whose ends are these (either way round).
    #[serde(default)]
    pub edge: Option<[Point3; 2]>,
    /// Or, with `crease` and `uncrease`: the point on a smooth shared edge nearest this place,
    /// creased there alone. The faces may meet at an angle by it, which fades to none along the edge.
    #[serde(default)]
    pub point: Option<Point3>,
    /// The edge and the edges it runs on into, through the corners where four faces meet as a
    /// grid's do, to the Free Form's edge or a corner of other than four faces (a double-click in
    /// Edit Surface). Default: false for creasing, true for `split_edges`.
    #[serde(default)]
    pub chain: Option<bool>,
}

/// Smooth a Free Form as a whole: every point but its own corners and the corners where faces meet
/// unevenly straightens its rows and columns.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanSmooth {
    /// How hard, above 0 and at most 1 (default 0.5).
    #[serde(default)]
    pub strength: Option<f64>,
    /// How many times, 1 to 20 (default 1).
    #[serde(default)]
    pub passes: Option<u32>,
    /// Whether the surface is kept on the scan (default true); off, it is faired.
    #[serde(default)]
    pub snap: Option<bool>,
}

/// A face of a Free Form, by a place near it.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanFacePick {
    /// The face that comes nearest this place (within the reach).
    pub at: Point3,
}

/// A corner on a Free Form's edge dropped onto another.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanWeld {
    /// The corner on the Free Form's edge nearest this place (within the reach) moves.
    pub at: Point3,
    /// Onto the other corner on its edge nearest this place (within the reach).
    pub onto: Point3,
}

/// Keep one half of a Free Form that is a mirror image of itself.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanKeepHalf {
    /// A place on the side of the plane whose half stays.
    pub side: Point3,
    /// The plane (`YZ`, `XZ`, `XY`, a construction plane's name, or `{point, normal}`). Default:
    /// the plane the design keeps for the Free Form.
    #[serde(default)]
    pub plane: Option<Value>,
}

/// The shared edges of a Free Form held otherwise than the angle its faces meet at says, each by
/// its two ends.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanKeptEdges {
    /// Creases though the faces meet smoothly.
    #[serde(default)]
    pub creases: Option<Vec<[Point3; 2]>>,
    /// Held tangent though the faces meet at an angle.
    #[serde(default)]
    pub smooths: Option<Vec<[Point3; 2]>>,
}

/// A point on a surface moved: the surface at a control point's place on it (one for each control
/// point, spread evenly over its face) taken to a place.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanDotMove {
    /// The point on the surface nearest this place moves (the way to name one on a Free Form of
    /// several faces, whose faces the body may list in another order after an edit).
    #[serde(default)]
    pub at: Option<Point3>,
    /// Or: the face, from 0 (default 0), and the control point whose place on it moves, `[u, v]`.
    #[serde(default)]
    pub face: Option<u32>,
    #[serde(default)]
    pub point: Option<[u32; 2]>,
    /// Where it goes, in mm.
    #[serde(default)]
    pub to: Option<Point3>,
    /// How far it goes along the way the surface faces there (negative the other way).
    #[serde(default)]
    pub along: Option<LengthExpr>,
}

/// Add a face to a Free Form on one of its open edges, out to two far corners: the new face shares
/// the edge, meets the face it grows from tangentially, and is fitted to the scan. One undo step;
/// the Free Form stays one surface body of several faces.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanAddFaceParams {
    /// The Free Form. Default: the selected one, else the one made last.
    #[serde(default)]
    pub surface: Option<String>,
    /// Two points at (or near) the ends of the open edge to build on, in mm.
    pub edge: Vec<Point3>,
    /// The new face's far corners, in mm, in either order.
    pub far: Vec<Point3>,
    /// The new face's points across, from the edge out: 4 to 12. Default: 4.
    #[serde(default)]
    pub rows: Option<u32>,
    /// The scan met no farther than this from a place. Default: no limit.
    #[serde(default)]
    pub reach: Option<LengthExpr>,
    /// The scan. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// The plane the Free Form is kept a mirror image in (`YZ`, `XZ`, `XY`, a construction plane's
    /// name, `{point, normal}`, or `none`): the face's mirror image is added too. Default: the
    /// plane the design keeps for the Free Form (Mirror Free Form, Edit Surface's Symmetry), if any.
    #[serde(default)]
    pub symmetry: Option<Value>,
}

/// What `scan.add_face` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanAddFaceResult {
    /// The Free Form, and how many faces it has now.
    pub surface: String,
    pub faces: usize,
    /// The new face (its place among the faces, from 0) and its points each way.
    pub face: usize,
    /// With Symmetry: the face added as its mirror image (its place among the faces).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twin: Option<usize>,
    pub controls: [usize; 2],
    /// The scan, and how far its points under the new face are from it (root mean square and
    /// largest, mm).
    pub body: String,
    pub rms: f64,
    pub max: f64,
    /// How far from tangent the faces meet at worst where they are held tangent, in degrees.
    pub kink: f64,
    /// Corners where other than four faces meet (inside) or more than three (on the edge).
    pub irregular: usize,
    /// The sides the new face shares that are left creases: where the scan turns sharply, it is not
    /// held tangent to the face there.
    pub sharp: usize,
    /// The Import feature that keeps the surface.
    pub feature: u64,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// `scan.join_edges` (Join Edges): two open edges of a Free Form joined, by a new face between them
/// or by the first put on the second. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanJoinEdgesParams {
    /// The Free Form. Default: the selected one, else the one made last.
    #[serde(default)]
    pub surface: Option<String>,
    /// Two points in mm, one on (or near) each of the two open edges.
    pub edges: Vec<Point3>,
    /// `face` (default): a new face between the two, tangent to the faces it joins where they go on
    /// from each other. `together`: the first edge is put on the second, which stays, with no new
    /// face.
    #[serde(default)]
    pub how: Option<String>,
    /// With `face`: the scan met no farther than this from the way across. Default: a quarter of
    /// how far apart the edges are. Where there is no scan the face spans smoothly.
    #[serde(default)]
    pub reach: Option<LengthExpr>,
    /// The scan. Default: the selected mesh body, else the design's only one; none is needed.
    #[serde(default)]
    pub body: Option<String>,
    /// The plane the Free Form is kept a mirror image in (`YZ`, `XZ`, `XY`, a construction plane's
    /// name, `{point, normal}`, or `none`): the edges' mirror images are joined too. Default: the
    /// plane the design keeps for the Free Form, if any.
    #[serde(default)]
    pub symmetry: Option<Value>,
}

/// What `scan.join_edges` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanJoinEdgesResult {
    /// The Free Form, and how many faces it has now.
    pub surface: String,
    pub faces: usize,
    /// With `face`: the new face (its place among the faces, from 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<usize>,
    /// With Symmetry: how many mirror images of it were added too (0 when it is its own).
    pub twins: usize,
    /// With `together`: how many pairs of edges became one.
    pub sewn: usize,
    /// How far apart the two edges were, mm.
    pub gap: f64,
    /// With `face`: the scan, and how far the new face is from it where there is scan under it (root
    /// mean square and largest, mm).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// How far from tangent the faces meet at worst where they are held tangent, in degrees.
    pub kink: f64,
    /// Corners where other than four faces meet (inside) or more than three (on the edge).
    pub irregular: usize,
    /// The Import feature that keeps the surface.
    pub feature: u64,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// `scan.pull_edges` (Pull Edges): a face pulled out of each of several open edges of a Free Form
/// at once, those out of edges that meet sharing a side: onto the scan, or straight on the way the
/// surface runs, off the scan. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanPullEdgesParams {
    /// The Free Form. Default: the selected one, else the one made last.
    #[serde(default)]
    pub surface: Option<String>,
    /// A point on (or near) each open edge to pull, in mm. At least one.
    pub edges: Vec<Point3>,
    /// Which way and how far the edges go, `[x, y, z]` in mm: the faces are then fitted to the
    /// scan. This or `straight`.
    #[serde(default)]
    pub by: Option<Point3>,
    /// How far the faces go straight on from the surface, leaving the scan alone (to reach past it
    /// for a trim). This or `by`.
    #[serde(default)]
    pub straight: Option<LengthExpr>,
    /// With `by`: the scan met no farther than this from a place. Default: no limit.
    #[serde(default)]
    pub reach: Option<LengthExpr>,
    /// With `by`: the scan. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// The plane the Free Form is kept a mirror image in (`YZ`, `XZ`, `XY`, a construction plane's
    /// name, `{point, normal}`, or `none`): the faces' mirror images are added too. Default: the
    /// plane the design keeps for the Free Form, if any.
    #[serde(default)]
    pub symmetry: Option<Value>,
}

/// What `scan.pull_edges` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanPullEdgesResult {
    /// The Free Form, and how many faces it has now.
    pub surface: String,
    pub faces: usize,
    /// The new faces (their places among the faces, from 0), without their mirror images.
    pub added: Vec<usize>,
    /// With Symmetry: how many mirror images were added too.
    pub twins: usize,
    /// With `by`: the scan, and how far the new faces are from it (root mean square and largest,
    /// mm), on the side of a thin wall they follow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// How far from tangent the faces meet at worst where they are held tangent, in degrees.
    pub kink: f64,
    /// Corners where other than four faces meet (inside) or more than three (on the edge).
    pub irregular: usize,
    /// The Import feature that keeps the surface.
    pub feature: u64,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Control points slid along a surface.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanSlide {
    /// The control points, each `[u, v]`.
    pub points: Vec<[u32; 2]>,
    /// How far along u and along v, about, on the surface (negative the other way). At least one.
    #[serde(default)]
    pub u: Option<LengthExpr>,
    #[serde(default)]
    pub v: Option<LengthExpr>,
}

/// Make a Free Form: a cubic net over four corners clicked round its first face, fitted to the scan
/// under it, kept as a surface body of its own. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanFreeFormParams {
    /// The four corners, in order round the face, in mm. Give these or `curves`.
    #[serde(default)]
    pub corners: Vec<Point3>,
    /// Instead of corners, the face's four sides: four curves, each a list of points in mm (a
    /// Curve on Scan curve's points), in any order and direction, meeting end to end. The face's
    /// edges follow them and its inside is fitted to the scan.
    #[serde(default)]
    pub curves: Option<Vec<Vec<Point3>>>,
    /// off (flat over the corners), follow (fitted to the scan, the default), overall (fitted, the
    /// places far off it left out, so it spans openings, dents and ribs) or flat (exactly flat: in
    /// the one plane fitted to the scan under it, the places far off it left out). With `plane`,
    /// flat is the default.
    #[serde(default)]
    pub fit: Option<String>,
    /// A plane to lay the face flat on instead of fitting one to the scan: `YZ`, `XZ`, `XY`, a
    /// construction plane's name, or `{point, normal}`. The corners are put onto it; no scan is
    /// needed.
    #[serde(default)]
    pub plane: Option<Value>,
    /// The net's points each way, 4 to 12. Default: 4. Follow (with stiffness 0) adds points, two at
    /// a time up to 12, until the face is within half the scan's tolerance.
    #[serde(default)]
    pub count: Option<u32>,
    /// How much the net keeps from bending to the scan, 0 to 1. Default: 0.
    #[serde(default)]
    pub stiffness: Option<f64>,
    /// The snap distance: the scan is met no farther than this from the face.
    #[serde(default)]
    pub reach: Option<LengthExpr>,
    /// The scan. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
}

/// What `scan.free_form` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFreeFormResult {
    /// The scan fitted to (absent when not fitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// The surface body made, and its points each way.
    pub surface: String,
    pub controls: [usize; 2],
    /// The places fitted to, those met on the scan, and those kept.
    pub places: usize,
    pub met: usize,
    pub kept: usize,
    /// How far the scan under the face is from it, root mean square and largest, in mm (what Edit
    /// Surface shows for it; with no scan under it, the places' own distance).
    pub rms: f64,
    pub max: f64,
    /// When the face, following the scan, still lies farther off it than the scan's tolerance in
    /// places (it bows over a round too tight for one face): how far, and what to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// The feature that keeps it, as a feature command replies.
    #[schemars(with = "FeatureResult")]
    pub feature: Value,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Wrap a Free Form on a tube-like part of the scan: a cylinder fitted to the part round a point
/// on it, a net of rectangles laid on the cylinder over the part's reach and fitted to the scan,
/// kept as a surface body of its own. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanWrapSurfaceParams {
    /// A point on the part, in mm. Default: the point picked on the scan.
    #[serde(default)]
    pub point: Option<Point3>,
    /// How far round the point the part reaches. Default: a fifth of the scan's size.
    #[serde(default)]
    pub reach: Option<LengthExpr>,
    /// The part chosen by hand instead of the reach round the point: the scan's triangle numbers.
    #[serde(default)]
    pub triangles: Option<Vec<u64>>,
    /// The part chosen by hand: a kept selection (Keep Selection).
    #[serde(default)]
    pub saved: Option<String>,
    /// The part grown from the point: `true`, as far as the scan lies on the cylinder fitted there
    /// (as Fit Shape grows one); an angle (degrees, 1 to 90), the face there as far as the scan
    /// faces within it of the way it faces at the point, as Select on Scan's Region grows it. Not
    /// with `reach`.
    #[serde(default)]
    pub grow: Option<Value>,
    /// The cylinder's axis: fitted (to the part, the default), x, y or z (the world's, its line and
    /// radius fitted across the part).
    #[serde(default)]
    pub axis: Option<String>,
    /// How many points the net has the shorter way: low (4), medium (8, the default) or fine (14).
    #[serde(default)]
    pub details: Option<String>,
    /// How far round the cylinder the net goes, about the middle of the part. Default: the part's
    /// own reach.
    #[serde(default)]
    pub arc: Option<AngleExpr>,
    /// How much the net keeps from bending to the scan, 0 to 1. Default: 0.
    #[serde(default)]
    pub stiffness: Option<f64>,
    /// The scan. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
}

/// What `scan.wrap_surface` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanWrapSurfaceResult {
    /// The scan wrapped on.
    pub body: String,
    /// The stiffness used: the one given, else the least that keeps the net from folding.
    pub stiffness: f64,
    /// The surface body made, and its points each way.
    pub surface: String,
    pub controls: [usize; 2],
    /// The cylinder the net was laid on: a point of its axis, the axis, the radius (mm).
    pub point: [f64; 3],
    pub axis: [f64; 3],
    pub radius: f64,
    /// How far the part is from the cylinder on average, in mm.
    pub off: f64,
    /// The places fitted to, and those met on the scan.
    pub places: usize,
    pub met: usize,
    /// How far the scan under the net is from it, root mean square and largest, in mm (what Edit
    /// Surface shows for it; with no scan under it, the places' own distance).
    pub rms: f64,
    pub max: f64,
    /// For a net that goes the whole way round the part: how far apart its two ends are, in mm (it is
    /// open there; Merge Surfaces with only this surface closes a seam within its gap).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seam: Option<f64>,
    /// Where the surface is wrong (Surface Check on it): folds (it doubles back), pinches (it
    /// narrows to nothing) and crossings (it passes through itself). A net following rims and ribs
    /// it is too coarse for folds there.
    pub folds: usize,
    pub pinches: usize,
    pub crossings: usize,
    /// Said when the surface folds, pinches or crosses itself (what to do instead), or when it was
    /// asked to be trimmed and is kept untrimmed (the kernel refused every outline tried).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// The feature that keeps it, as a feature command replies.
    #[schemars(with = "FeatureResult")]
    pub feature: Value,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Merge Free Forms whose sides run along each other: the sides within the gap made one curve (the
/// nets' knots matched, the corners and points put half way between), then the surfaces sewn into
/// one body. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanMergeSurfacesParams {
    /// The surface bodies. Default: the selected ones, else every surface Fit Surface, New Free
    /// Form or Wrap Surface made.
    #[serde(default)]
    pub surfaces: Option<Vec<String>>,
    /// How far apart two sides may be, on average, to be made one. Default: a tenth of the
    /// shortest side.
    #[serde(default)]
    pub gap: Option<LengthExpr>,
    /// Sew the surfaces into one body (a solid when they close). Default: true.
    #[serde(default)]
    pub stitch: Option<bool>,
}

/// What `scan.merge_surfaces` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanMergeSurfacesResult {
    /// The surfaces merged.
    pub surfaces: Vec<String>,
    /// How many pairs of sides were made one, and the widest gap closed, in mm.
    pub seams: usize,
    pub gap: f64,
    /// The one Free Form they are now (the first surface), and how many faces it has: edited
    /// with Edit Surface. Absent when they were made to meet but left as bodies of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces: Option<usize>,
    /// The Remove feature that takes the other surfaces out of the timeline from here on, as a
    /// feature command replies; absent when one surface was closed on its own seam.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<FeatureResult>")]
    pub feature: Option<Value>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Slice a surface by a plane, keeping one side, and with `cap` close each loop of the cut with a
/// flat face sewn in (a solid when nothing else is open). One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanSliceSurfaceParams {
    /// The plane: XY, XZ, YZ, a construction plane's name, or {origin, normal}.
    pub plane: Value,
    /// The side kept: front (where the plane's normal points, the default), back, or a point
    /// [x, y, z] on it.
    #[serde(default)]
    pub keep: Option<Value>,
    /// Close each loop of the cut with a flat face sewn in. Default: true; refused when the plane
    /// does not cut right round the surface.
    #[serde(default)]
    pub cap: Option<bool>,
    /// The surface body. Default: the selected one, else the surface made last.
    #[serde(default)]
    pub surface: Option<String>,
}

/// What `scan.slice_surface` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanSliceSurfaceResult {
    /// The surface sliced.
    pub body: String,
    /// How many loops of the cut were capped, and whether the body is now a solid.
    pub caps: usize,
    pub solid: bool,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Close the openings of a surface body with patches sewn in, so it becomes a solid; or only list
/// them. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanCloseSurfaceParams {
    /// The surface body. Default: the selected one, else the surface made last.
    #[serde(default)]
    pub surface: Option<String>,
    /// Close the openings (default: true); false only lists them and changes nothing.
    #[serde(default)]
    pub close: Option<bool>,
    /// How a patch meets the faces round its opening: g0 (default) or g1 (tangent).
    #[serde(default)]
    pub continuity: Option<String>,
}

/// One loop of free edges: an opening of a surface.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanOpenLoop {
    /// How many edges it has.
    pub edges: usize,
    /// The middle of its edges, and the diagonal of the box round them (mm).
    pub at: [f64; 3],
    pub size: f64,
}

/// What `scan.close_surface` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanCloseSurfaceResult {
    /// The surface body.
    pub body: String,
    /// The openings it had before.
    pub loops: Vec<ScanOpenLoop>,
    /// How many were closed, how many are open now, and whether the body is a solid.
    pub caps: usize,
    pub open: usize,
    pub solid: bool,
    /// The solid's volume (mm3), only when it is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// A whole control net: its points each way, its knots each way, and its points (u fastest).
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanNet {
    pub count: [u32; 2],
    pub knots: [Vec<f64>; 2],
    pub points: Vec<Point3>,
    /// The degree each way. Default: 3 and 3.
    #[serde(default)]
    pub degree: Option<[u32; 2]>,
}

/// A line of a net's points: a row (one `v` index, all along u) or a column (one `u` index).
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanNetLine {
    #[serde(default)]
    pub row: Option<u32>,
    #[serde(default)]
    pub column: Option<u32>,
}

/// Change a surface's net as a whole (SurfaceCraft's net tools): `refine` doubles its points (in
/// u, v or both), `split` puts a line between `line` and its neighbour, `duplicate` copies `line`
/// beside itself (to drag the copy out), `remove` takes it away, `crease` makes it sharp (the
/// surface runs along it) and `uncrease` smooth again, `extend` copies a side `distance` out along
/// the surface's tangent. Refine and split leave the surface as it was. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanEditNetParams {
    /// The surface body. Default: the selected one, else the one made last.
    #[serde(default)]
    pub surface: Option<String>,
    /// refine, split, duplicate, remove, crease, uncrease or extend.
    pub op: String,
    /// The line the change is at (all but refine).
    #[serde(default)]
    pub line: Option<ScanNetLine>,
    /// split, in place of `line`: a point in mm on (or near) an edge of a face. The new row runs
    /// from there right across the net, through every face in its way.
    #[serde(default)]
    pub at: Option<Point3>,
    /// duplicate: the copy after the line (default) or before it.
    #[serde(default)]
    pub after: Option<bool>,
    /// extend: how far out. Default: 10 mm.
    #[serde(default)]
    pub distance: Option<LengthExpr>,
    /// refine: in u, v or both (default).
    #[serde(default)]
    pub r#in: Option<String>,
}

/// What `scan.edit_net` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanEditNetResult {
    pub surface: String,
    /// The net's points each way now.
    pub controls: [usize; 2],
    /// The line made (split, duplicate, extend) or changed (crease, uncrease).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Value>,
    /// The lines that are creases.
    pub creases: Vec<Value>,
    pub feature: u64,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// What `scan.edit_surface` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanEditSurfaceResult {
    /// The surface body.
    pub surface: String,
    /// Its control points along u and v.
    pub controls: [usize; 2],
    /// How many control points were moved (or slid), how many a falloff carried with them, and how
    /// many were fitted to the scan again.
    pub moved: usize,
    pub carried: usize,
    pub refitted: usize,
    /// The scan measured against, the scan points under the surface, and their distance from it
    /// (root mean square and largest, mm); absent with no scan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// How many faces the surface has (more than one for a Free Form's network), and how many of
    /// the edges they share are creases (the faces meet at an angle there, not held tangent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creases: Option<usize>,
    /// `weld`: how many pairs of open sides were sewn into shared edges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sewn: Option<usize>,
    /// `faces` in several pieces: the surface bodies the pieces besides the first were kept as.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<String>,
    /// The Import feature that keeps the surface.
    pub feature: u64,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Draw a curve on a scan through points clicked along it: the smooth line through them laid on
/// the scan, kept as a 3D sketch spline through the fewest points within the tolerance. One undo
/// step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanCurveParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// The points clicked along the scan, in order, in mm (2 or more; 3 or more closed).
    pub points: Vec<Point3>,
    /// Close the curve back to its first point. Default: false.
    #[serde(default)]
    pub closed: Option<bool>,
    /// How far the curve may stray from the line laid on the scan. Default: the scan's typical
    /// triangle side, at most 0.1% of its size.
    #[serde(default)]
    pub tolerance: Option<LengthExpr>,
    /// The 3D sketch to draw it in, by id or name. Default: the 3D sketch being edited, else the
    /// design's `Scan Curves`, made the first time.
    #[serde(default)]
    pub sketch: Option<Value>,
}

/// What `scan.curve_on_scan` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanCurveResult {
    /// The scan.
    pub body: String,
    /// The 3D curve made, and the sketch it is in (id or name).
    pub curve: String,
    pub sketch: Value,
    pub closed: bool,
    /// The points clicked (on the scan) and the fit points kept.
    pub points: usize,
    pub fit_points: usize,
    /// The length of the line on the scan, in mm.
    pub length: f64,
    /// The farthest the curve strays from the line on the scan, and from the scan itself, in mm.
    pub max: f64,
    pub off_scan: f64,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Measure a line on the scan: dots on it, and between each two the way across the scan the cut
/// of a plane through both takes (the plane holds `view`, the direction looked from, else the way
/// the scan faces at the two dots). Changes nothing.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanMeasureLineParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// The dots, in order, on the scan, in mm (2 to 1000).
    pub points: Vec<Point3>,
    /// The direction the line is looked at from (the view it was drawn in). Default: the way the
    /// scan faces at each stretch's two dots.
    #[serde(default)]
    pub view: Option<Point3>,
    /// Give the way each stretch takes, as points. Default: false.
    #[serde(default)]
    pub path: Option<bool>,
}

/// One stretch of a measured line.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanLineStretch {
    /// Along the surface, mm.
    pub length: f64,
    /// It follows the scan; false: draped across a hole or between pieces.
    pub followed: bool,
    /// The way it takes, with `path: true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<Vec<[f64; 3]>>,
}

/// The circle a measured line goes round, when it is an arc.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanLineRound {
    pub radius: f64,
    pub centre: [f64; 3],
    /// How far round, degrees.
    pub turned: f64,
    /// The most the line is off the circle, mm.
    pub within: f64,
}

/// What `scan.measure_line` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanMeasureLineResult {
    pub body: String,
    /// The dots, on the scan.
    pub dots: Vec<[f64; 3]>,
    /// Along the surface from the first dot to the last, mm.
    pub length: f64,
    /// Straight from dot to dot, and how much less that reads.
    pub straight: f64,
    pub under_read: f64,
    /// The most and the root mean square the surface is off the straight lines between the dots.
    pub worst_gap: f64,
    pub rms_gap: f64,
    /// From the first dot to the last, straight, and its parts along x, y and z.
    pub ends: f64,
    pub delta: [f64; 3],
    pub stretches: Vec<ScanLineStretch>,
    /// Stretches that could not follow the surface (draped across a hole or between pieces).
    pub not_followed: usize,
    /// The circle the line goes round, when it is an arc (within 1.5% of its radius, flat, round 30° or more).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<ScanLineRound>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// What of a scan the scanner never saw: the surface filled, mirrored or made from points away
/// from anything scanned. Changes nothing.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanUnseenParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
}

/// One joined patch of unseen surface.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanUnseenPatch {
    pub centre: [f64; 3],
    /// mm².
    pub area: f64,
    pub triangles: usize,
}

/// What `scan.unseen` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanUnseenResult {
    pub body: String,
    /// Where the scan's surface came from: as_scanned (nothing changed it), cleaned (read against
    /// the scan before its Scan Clean steps), mirror_fill (all of it), mesh_from_points (read
    /// against its cloud's points), or changed (reshaped by a later feature: not read).
    pub source: String,
    /// The unseen triangles, their area (mm²) and its share of the scan's.
    pub triangles: usize,
    pub area: f64,
    pub share: f64,
    /// The largest joined patches, largest first (at most 20).
    pub patches: Vec<ScanUnseenPatch>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Shapes fitted to their regions of a scan and to relations between them at once. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanTogetherParams {
    /// The scan. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// The shapes, 2 to 20, each `{kind: plane|cylinder|sphere|cone|torus, point?, grow?, radius?,
    /// saved?, triangles?, selected?}`, its region chosen as that kind's Fit tool chooses it.
    pub shapes: Vec<Value>,
    /// The relations to hold, each `{kind: parallel|perpendicular|coaxial|equal_radius|distance|
    /// angle|radius|tangent|mirror, a: shape number from 0, b?: shape number or x|y|z|xy|yz|zx|
    /// origin, value?: length for distance and radius, angle for angle, about?: a mirror's plane,
    /// a shape number or xy|yz|zx}`. Default: the relations the shapes nearly
    /// hold already (within 3°, radii within 3 %, axes within 5 % of the radius).
    #[serde(default)]
    pub relations: Option<Vec<Value>>,
    /// How far from a shape a point may lie and be part of its region. Default: from the scan.
    #[serde(default)]
    pub tolerance: Option<LengthExpr>,
    /// Keep each shape as a construction plane, axis or point. Default: true.
    #[serde(default)]
    pub keep: Option<bool>,
}

/// A shape fitted together with the others.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanTogetherShape {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<ScanFittedPlane>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cylinder: Option<ScanFittedCylinder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sphere: Option<ScanFittedSphere>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cone: Option<ScanFittedCone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torus: Option<ScanFittedTorus>,
    /// Its region's points' distance from it held (root mean square, largest) and fitted alone.
    pub rms: f64,
    pub max: f64,
    pub free_rms: f64,
    pub free_max: f64,
    /// The construction feature that keeps it, unless `keep` was false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<FeatureResult>")]
    pub feature: Option<Value>,
}

/// A relation held.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanTogetherRelation {
    pub kind: String,
    pub a: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<Value>,
    /// A mirror's plane: a shape number, or xy, yz or zx.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<Value>,
    /// The distance or radius (mm) or angle (degrees) held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// How far it is from holding (mm, or the sine of the angle off for directions): 0 holds.
    pub off: f64,
}

/// What `scan.fit_together` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanTogetherResult {
    pub body: String,
    pub shapes: Vec<ScanTogetherShape>,
    pub relations: Vec<ScanTogetherRelation>,
    /// The relations were the suggested ones (none were given).
    pub suggested: bool,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Write an inspection report of a scan: one HTML file, pictures inside it. Changes nothing.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanReportParams {
    /// The scan. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Where to write it: an .html file.
    pub path: String,
    /// Its title. Default: the scan's name.
    #[serde(default)]
    pub title: Option<String>,
    /// Draw pictures of the design from three sides into it. Default: true.
    #[serde(default)]
    pub pictures: Option<bool>,
}

/// What `scan.report` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanReportResult {
    pub path: String,
    pub body: String,
    pub bytes: usize,
    /// The report's sections, in order.
    pub sections: Vec<String>,
    /// How many pictures it holds, and why none when it holds none.
    pub pictures: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_pictures: Option<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Take the floating pieces off a scan: the pieces (triangles joined through their corners) far
/// smaller than the largest. A Scan Clean step in the timeline keeps the settings; one undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanFloatingParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Write the cleaned scan back into its Insert Mesh feature, as before, instead of adding a
    /// step to the timeline that keeps the settings. Default: false.
    #[serde(default)]
    pub in_place: Option<bool>,
    /// A piece with fewer triangles than this share of the largest piece's floats (and never one
    /// of fewer than two). 0 to 0.5; default 0.02.
    #[serde(default)]
    pub below: Option<f64>,
    /// Points [x, y, z] on pieces to keep whatever their size.
    #[serde(default)]
    pub keep: Option<Vec<[f64; 3]>>,
    /// Points [x, y, z] on pieces to take off whatever their size.
    #[serde(default)]
    pub remove: Option<Vec<[f64; 3]>>,
}

/// What `scan.remove_floating` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFloatingResult {
    /// The scan.
    pub body: String,
    /// The pieces found, and those taken off with their triangles.
    pub pieces: usize,
    pub removed: usize,
    pub removed_triangles: usize,
    /// The triangles the scan has left.
    pub triangles: usize,
    /// The Scan Clean step that keeps the settings (with `in_place`, the Insert Mesh feature the
    /// scan was written back into). None when there was nothing to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<u64>,
    /// `false` when the scan needed nothing of this step: it is as it was, no step was added, and
    /// `note` says why. Left out when the step was done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Close the holes in a scan with smooth patches (Liepa 2003): each hole's ring triangulated,
/// refined to the size of the scan's triangles round it, and faired to carry the surface across.
/// Each piece's outer rim is not a hole. A Scan Clean step in the timeline keeps the settings; one
/// undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanHolesParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Write the cleaned scan back into its Insert Mesh feature, as before, instead of adding a
    /// step to the timeline that keeps the settings. Default: false.
    #[serde(default)]
    pub in_place: Option<bool>,
    /// The largest hole to close, in edges round it. 3 to 5000; default 300.
    #[serde(default)]
    pub max_edges: Option<u32>,
    /// Shape each patch to carry the surface's curve across. Default: true; false leaves it flat.
    #[serde(default)]
    pub fair: Option<bool>,
    /// Points [x, y, z] by the holes to close: exactly the rings nearest them are closed, whatever
    /// their size, an outer rim among them capped; `max_edges` is then not used.
    #[serde(default)]
    pub at: Option<Vec<[f64; 3]>>,
}

/// What `scan.fill_holes` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanHolesResult {
    /// The scan.
    pub body: String,
    /// The holes found; those closed, those within the limit that could not be, and those larger.
    pub holes: usize,
    pub filled: usize,
    pub failed: usize,
    /// Each hole within the limit that could not be closed: where, how many edges, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<ScanHoleLeft>,
    pub larger: usize,
    /// The triangles the patches added.
    pub added_triangles: usize,
    /// Open edges in no simple ring (a pinch, a dead end), left alone.
    pub unfillable_edges: usize,
    /// The Scan Clean step that keeps the settings (with `in_place`, the Insert Mesh feature the
    /// scan was written back into). None when there was nothing to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<u64>,
    /// `false` when the scan needed nothing of this step: it is as it was, no step was added, and
    /// `note` says why. Left out when the step was done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// A hole Fill Holes could not close.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanHoleLeft {
    /// The middle of its ring, and how many edges it has.
    pub at: [f64; 3],
    pub edges: usize,
    /// Why no patch closes it.
    pub why: String,
}

/// Reduce a scan's triangles: edges collapsed cheapest first, where a collapse costs how far it
/// moves the surface (quadric errors), never folding it. A Scan Clean step in the timeline keeps
/// the settings; one undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanReduceParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Write the cleaned scan back into its Insert Mesh feature, as before, instead of adding a
    /// step to the timeline that keeps the settings. Default: false.
    #[serde(default)]
    pub in_place: Option<bool>,
    /// The share of the triangles to keep, above 0 and at most 1. Default: 0.5 (unless `triangles`
    /// or `max_error` is given).
    #[serde(default)]
    pub ratio: Option<f64>,
    /// How many triangles to keep. Instead of `ratio`.
    #[serde(default)]
    pub triangles: Option<u64>,
    /// The most a collapse may move the surface, root mean square: it stops first if this is
    /// reached.
    #[serde(default)]
    pub max_error: Option<LengthExpr>,
    /// A tolerance: the reduced surface stays this near the scan as it was, measured as a
    /// distance both ways (the reply's `farthest` is what was measured). `ratio` or `triangles`
    /// is then the fewest it may go down to; with neither it goes as far as the tolerance lets
    /// it. Slower than a share alone: every collapse is checked against the scan.
    #[serde(default)]
    pub within: Option<LengthExpr>,
    /// Keep the scan's open edges where they are. Default: true.
    #[serde(default)]
    pub keep_rim: Option<bool>,
    /// Only part of the scan (`ratio` then a share of its triangles, `triangles` still the whole
    /// scan's count), a point on it with `grow` or `radius`: the face grown from the point
    /// as Select on Scan's Region grows it (degrees, 1 to 90; `true`: 30). Default: the whole scan.
    #[serde(default)]
    pub point: Option<Point3>,
    #[serde(default)]
    pub grow: Option<Value>,
    /// Only the scan within this round `point`, in mm.
    #[serde(default)]
    pub radius: Option<f64>,
    /// Only a kept selection's triangles (Keep Selection).
    #[serde(default)]
    pub saved: Option<String>,
    /// Only what is selected on the scan. A selection is never taken unless asked.
    #[serde(default)]
    pub selected: Option<bool>,
    /// The area as the step keeps it: `{triangles: the scan's count, runs: [[first, count], …]}`.
    #[serde(default)]
    pub area: Option<Value>,
}

/// What `scan.reduce` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanReduceResult {
    /// The scan.
    pub body: String,
    /// Its triangles before and after.
    pub before: usize,
    pub triangles: usize,
    pub collapses: usize,
    /// What ended it: `target` (the count asked for), `error` (`max_error`) or `no_more_collapses`.
    pub stopped: String,
    /// The largest error of any collapse made, root mean square, in mm.
    pub largest_error: f64,
    /// With `within`: the tolerance in mm, the farthest a point of the scan as it was lies from
    /// the reduced surface (mm), and the share of its points within the tolerance (0 to 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub farthest: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_within: Option<f64>,
    /// The Scan Clean step that keeps the settings (with `in_place`, the Insert Mesh feature the
    /// scan was written back into). None when there was nothing to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<u64>,
    /// `false` when the scan needed nothing of this step: it is as it was, no step was added, and
    /// `note` says why. Left out when the step was done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Clean a scan in one go: Repair Mesh, Remove Floating Pieces, Fill Holes and, when asked,
/// Reduce Scan, each with its usual settings and each kept as its own Scan Clean step, so any one
/// can be edited or taken out later. A step with nothing to do is left out and says why.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanCleanUpParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Repair the triangles first. Default: true.
    #[serde(default)]
    pub repair: Option<bool>,
    /// Take off the floating pieces (under 2 % of the largest). Default: true.
    #[serde(default)]
    pub floating: Option<bool>,
    /// Close the holes of up to 300 edges. Default: true.
    #[serde(default)]
    pub holes: Option<bool>,
    /// Then reduce to this share of the triangles (above 0, below 1). Default: not reduced.
    #[serde(default)]
    pub reduce: Option<f64>,
    /// Write each tool's result back into the scan's Insert Mesh feature instead of adding steps.
    #[serde(default)]
    pub in_place: Option<bool>,
}

/// One step of `scan.clean_up`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanCleanUpStep {
    /// The tool's command.
    pub command: String,
    /// Whether it changed the scan (a step was kept).
    pub done: bool,
    /// What it did, or why it was left out.
    pub note: String,
    /// The Scan Clean step kept, when done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<u64>,
}

/// What `scan.clean_up` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanCleanUpResult {
    /// The scan.
    pub body: String,
    /// Each tool, in the order run.
    pub steps: Vec<ScanCleanUpStep>,
    /// The triangles the scan has at the end.
    pub triangles: usize,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Repair a scan's triangles: copies of a triangle taken off, an edge three or more faces meet
/// along left with the two that continue each other best, slivers flipped away. A Scan Clean
/// step in the timeline keeps the settings; one undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanRepairParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Write the cleaned scan back into its Insert Mesh feature, as before, instead of adding a
    /// step to the timeline that keeps the settings. Default: false.
    #[serde(default)]
    pub in_place: Option<bool>,
    /// Take off faces that pass through others they share no edge with, and the ring round them,
    /// and close the holes left with smooth patches. Default: true.
    #[serde(default)]
    pub crossings: Option<bool>,
}

/// Tidy a scan's open edges: triangles hanging on by a side or a corner taken off, rows of
/// triangles taken off the rim (a scanner reads worst where a pass ends), and the rim evened out
/// within a distance. A Scan Clean step in the timeline keeps the settings; one undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanTidyRimParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Write the cleaned scan back into its Insert Mesh feature, as before, instead of adding a
    /// step to the timeline that keeps the settings. Default: false.
    #[serde(default)]
    pub in_place: Option<bool>,
    /// Take off triangles with two or three open sides (up to three times over, as one gone can
    /// leave another; a corner of the scan that is one triangle goes too). Default: true.
    #[serde(default)]
    pub ears: Option<bool>,
    /// How many rows of triangles to take off the rim, 0 to 20. Default: 0.
    #[serde(default)]
    pub rows: Option<u32>,
    /// Even the rim out: each rim point slides along the surface towards the line its neighbours
    /// make, ending no farther than this from the scan as it was. Default: not evened.
    #[serde(default)]
    pub even: Option<LengthExpr>,
    /// The edges of holes too (rows and evening out), not only each piece's outer rim: a drilled
    /// hole's edge is what the hole tools read. Default: false.
    #[serde(default)]
    pub holes: Option<bool>,
}

/// What `scan.tidy_rim` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanTidyRimResult {
    /// The scan.
    pub body: String,
    /// Triangles taken off as hanging on the edge, and with the rows.
    pub ears: usize,
    pub trimmed: usize,
    /// Rim points moved evening it out, and the farthest any now lies from the scan as it was (mm).
    pub moved: usize,
    pub farthest: f64,
    /// The triangles the scan has now.
    pub triangles: usize,
    /// The Scan Clean step that keeps the settings (with `in_place`, the Insert Mesh feature the
    /// scan was written back into). None when there was nothing to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<u64>,
    /// `false` when the scan needed nothing of this step: it is as it was, no step was added, and
    /// `note` says why. Left out when the step was done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// What `scan.repair` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanRepairResult {
    /// The scan.
    pub body: String,
    /// Points joined to another a hair away (a file's two copies of one point), closing the
    /// cracks between them.
    pub joined: usize,
    /// Copies taken off, faces taken off edges of three or more, slivers put right.
    pub duplicates: usize,
    pub non_manifold: usize,
    pub slivers: usize,
    /// Pairs of faces found passing through each other, the faces taken off for them (with the
    /// ring round them) and the holes that left closed again.
    pub crossings: usize,
    pub crossing_faces: usize,
    pub refilled: usize,
    /// The triangles the scan has now.
    pub triangles: usize,
    /// The Scan Clean step that keeps the settings (with `in_place`, the Insert Mesh feature the
    /// scan was written back into). None when there was nothing to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<u64>,
    /// `false` when the scan needed nothing of this step: it is as it was, no step was added, and
    /// `note` says why. Left out when the step was done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Sketch where a plane cuts a scan: lines, arcs and circles each fitted to the cut's points (the
/// scan's noise averaged, not traced), end to end, smooth joins held tangent. In the sketch being
/// edited, or a new sketch on `plane`. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanSectionParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// The plane, as `sketch.create` takes it, when no sketch is being edited. Default: XY.
    #[serde(default)]
    pub plane: Option<Value>,
    /// How far along its normal to move the plane, as `sketch.create` takes it.
    #[serde(default)]
    pub offset: Option<LengthExpr>,
    /// How far a piece may stray from the cut's points. Default: three times the cut's noise, at
    /// least 0.1 mm and at most 1 % of the cut's size.
    #[serde(default)]
    pub tolerance: Option<LengthExpr>,
    /// Whether a new sketch is finished dimensioned from its origin (each dimension a
    /// parameter, nothing left free). Default: true. A sketch being edited is left as it is.
    #[serde(default)]
    pub dimensions: Option<bool>,
    /// Draw the scan's outline seen along the plane's normal instead of a cut: everything the
    /// scan covers of the plane, whatever its height (a tool's shape for a foam pocket, a part's
    /// footprint), one closed outline round each piece and each hole through it. `offset` only
    /// places the sketch. No point of the scan lies more than the tolerance outside it (`outside`
    /// in the reply). Default: false.
    #[serde(default)]
    pub outline: Option<bool>,
    /// A turned part's axis, `{origin: [x, y, z], dir: [x, y, z]}` (as `scan.reconstruct`'s
    /// `turned` or `partly_turned` gives it, or a `scan.bases` base of kind `end`): the new sketch
    /// is on a plane through it, its X along the axis from `origin`, and only one side of the
    /// cut is drawn, closed along the axis where it comes down to it: a half profile ready for
    /// `solid.revolve {"sketch": …, "axis": "x"}`. Not with `plane`, `offset` or a sketch being
    /// edited.
    #[serde(default)]
    pub axis: Option<ScanSectionAxis>,
    /// With `axis`: which side of it is drawn, `positive` (default) or `negative` along the
    /// sketch's Y.
    #[serde(default)]
    pub side: Option<String>,
    /// With `axis`: how far, in degrees, the plane is turned about the axis from the one nearest
    /// level (to cut clear of a handle, a spoke or a keyway). Default: 0.
    #[serde(default)]
    pub angle: Option<f64>,
    /// With `axis`, a spoked wheel's half profile spliced: angles in degrees, as `angle`, of
    /// planes through the axis that pass between the spokes. The hub and the web are drawn from
    /// the cut at `angle` (through a spoke), the barrel from the cuts at these angles (where half
    /// of them or more have it), joined at the barrel's inner skin: one closed outline. Refused
    /// when no cut between the spokes shows a barrel apart from the hub.
    #[serde(default)]
    pub between: Option<Vec<f64>>,
    /// With `between`, one part of the spliced half profile: `whole` (default); `hub`, the cut at
    /// `angle` no farther from the axis than `within`, its outer end square across; `barrel`, the
    /// barrel alone as the cuts between the spokes have it. A wheel whose spokes are lofted is
    /// turned as its hub and its barrel apart.
    #[serde(default)]
    pub part: Option<String>,
    /// With `part: hub`: how far from the axis the hub is kept, in mm.
    #[serde(default)]
    pub within: Option<f64>,
    /// Which loops of the cut are drawn: `all` (default); `main`, the largest closed loop and
    /// the loops right inside it (its holes), so what is seen through a hole (an impeller in a
    /// pump's opening) and loops apart from it (bosses elsewhere) are left out; or points
    /// `[[x, y, z], ...]`, each the smallest closed loop round it and the loops right inside it.
    #[serde(default)]
    pub loops: Option<Value>,
}

/// The axis `scan.section_sketch` cuts a half profile about.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanSectionAxis {
    /// A point on the axis, in mm.
    pub origin: Point3,
    /// Its direction.
    pub dir: Direction3,
}

/// What `scan.section_sketch` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanSectionResult {
    /// The scan, and the sketch drawn in.
    pub body: String,
    pub sketch: u64,
    /// The outlines of the cut drawn, and the lines, arcs and circles they are.
    pub outlines: usize,
    pub lines: usize,
    pub arcs: usize,
    pub circles: usize,
    /// Joins held tangent.
    pub tangents: usize,
    /// The tolerance used, in mm.
    pub tolerance: f64,
    /// Degrees of freedom the new sketch was left with once dimensioned (0: fully defined), or
    /// as drawn when it could not be dimensioned (see `warning`); absent when `dimensions` was
    /// false or the sketch was one already being edited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dof: Option<usize>,
    /// Set when the new sketch could not be dimensioned: why, and the solve status it was left in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// With `outline`: how far (mm) the farthest point of the scan lies outside the outline drawn
    /// (0: all of it is inside), read on a sample of its points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside: Option<f64>,
    /// With `axis`: how many of the outlines are closed along the axis (profiles to revolve) and
    /// how many are left open (the cut stops short of the axis there: close them by hand).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_on_axis: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_open: Option<usize>,
    /// With `loops`: how many loops of the cut were left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_out: Option<usize>,
    /// A turned part's half profile: what fitting each outline again to the whole part folded
    /// about the axis did (how many of the points beside it it holds, and held before), or
    /// `as cut` with why the outline stands as the cut gave it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refit: Vec<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Sections along a curve: the scan cut by planes square to a curve of a 3D sketch at even steps
/// along it (end to end of an open curve, round a closed one), each kept as a sketch on its plane
/// of lines, arcs and circles fitted to the cut, as Section to Sketch draws. The planes turn with
/// the curve and never about it, so the sections loft in order without twisting. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanSectionsAlongParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// The 3D sketch the curve is in, by id or name. Default: the design's last `Scan Curves`.
    #[serde(default)]
    pub sketch: Option<Value>,
    /// The curves the sections follow, end to end in order. Default: the sketch's last curve.
    #[serde(default)]
    pub curves: Option<Vec<String>>,
    /// How many sections, 1–60. Default: 8.
    #[serde(default)]
    pub count: Option<u32>,
    /// Keep every loop each plane cuts. Default: false, the loop round the curve with the loops
    /// inside it (a pipe's bore), or the loop nearest it.
    #[serde(default)]
    pub every: Option<bool>,
    /// How far a piece may stray from the cut's points. Default: three times the cut's noise, at
    /// least 0.1 mm and at most 1 % of the cut's size.
    #[serde(default)]
    pub tolerance: Option<LengthExpr>,
}

/// What `scan.sections_along_curve` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanSectionsAlongResult {
    /// The scan, and the sketches made, one a section, in order along the curve.
    pub body: String,
    pub sketches: Vec<u64>,
    /// The planes that cut nothing kept near the curve.
    pub missed: usize,
    /// The outlines drawn, and the lines, arcs and circles they are.
    pub outlines: usize,
    pub lines: usize,
    pub arcs: usize,
    pub circles: usize,
    /// Joins held tangent.
    pub tangents: usize,
    /// How long the curve is, and the tolerance used, in mm.
    pub length: f64,
    pub tolerance: f64,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// A way a scan could stand.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanBase {
    /// `flat` (a broad flat face), `resting` (a pose it rests in on several places), `axis` (lying
    /// along its own axes) or `grown` (a face grown from a point).
    pub kind: String,
    /// The way the part faces where it would touch the ground (unit, outward).
    pub normal: [f64; 3],
    /// A point of the ground plane, under the middle of where the part touches it, in mm.
    pub anchor: [f64; 3],
    /// A face's area, or the area of the outline it rests on, in mm²; 0 for an axis.
    pub area: f64,
    /// A face's share of the scan's surface, 0 to 1; 0 for a pose.
    pub share: f64,
    /// How far it must be tilted to tip over, in degrees; 0 when it would not stand or this is
    /// not known.
    pub tip_degrees: f64,
    /// A grown face's distance from its plane, root mean square, in mm; 0 otherwise.
    pub rms: f64,
}

/// What `scan.bases` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanBasesResult {
    /// The mesh body.
    pub body: String,
    /// The bases, steadiest first, at most 8, no two within 15° of each other.
    pub bases: Vec<ScanBase>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// What the placing commands return.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanPlaceResult {
    /// The mesh body.
    pub body: String,
    /// Whether the scan moved: false when it was already in place (to a thousandth of a mm).
    pub moved: bool,
    /// The base it stands on (`scan.stand_on_base` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<ScanBase>,
    /// Which of `scan.bases`'s bases it is, and how many there are, when it was chosen by number
    /// or by pressing again (not for a face grown from a point).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_count: Option<usize>,
    /// The mirror plane it was squared to, before the move (`scan.square_to_symmetry` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror: Option<ScanMirror>,
    /// Whether Square to Symmetry used a level turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_kept: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_degrees: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The Move feature that moved it, as `solid.move` replies, when it moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<FeatureResult>")]
    pub feature: Option<Value>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
