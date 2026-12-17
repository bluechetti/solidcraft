//! Contracts and result types for the commands in `cmd/scan_align_passes.rs`: aligning several passes at
//! once, by points picked in pairs, and a scan onto a model.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::features::FeatureResult;
use super::types::{Direction3, Point3};

/// Align a scan one of five ways: by its own shape (`own_axes`, as `scan.quick_align`), onto
/// another scan (`to_scan`, as `scan.register`), several passes together (`all`, as
/// `scan.align_all`), by points picked in pairs (`by_points`, as `scan.align_pairs`) or onto a
/// model (`to_model`, as `scan.align_to_model`). The other parameters are that command's.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScanAlignParams {
    /// How: own_axes, to_scan, all, by_points or to_model.
    pub method: ScanAlignMethod,
    /// The chosen command's own parameters.
    #[serde(flatten)]
    pub rest: serde_json::Map<String, serde_json::Value>,
}

/// The ways `scan.align_scans` aligns a scan.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScanAlignMethod {
    OwnAxes,
    ToScan,
    All,
    ByPoints,
    ToModel,
}

/// Lay several passes of one part together at once: each placed onto those before it from
/// wherever it lies, then every overlapping pair fitted and the errors shared out. Each pass moved
/// is kept as a Move of it, all in one undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanAlignAllParams {
    /// The passes, in the order they were made. Default: the selected scans, else every scan.
    #[serde(default)]
    pub bodies: Option<Vec<String>>,
    /// Passes that stay where they are. Default: the first.
    #[serde(default)]
    pub hold: Option<Vec<String>>,
    /// Place a pass that does not yet lie on the others from wherever it lies. Default: true.
    #[serde(default)]
    pub search: Option<bool>,
    /// The least share of a pass two passes must have in common to be fitted to each other, 0.02
    /// to 0.9. Default: 0.1.
    #[serde(default)]
    pub overlap: Option<f64>,
}

/// What `scan.align_all` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanAlignAllResult {
    /// Each pass and what was done to it.
    pub passes: Vec<ScanAlignPass>,
    /// Each pair of passes fitted (or not) to each other.
    pub links: Vec<ScanAlignLink>,
    /// The rounds the shared-out solution took.
    pub rounds: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// A pass aligned with the others.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanAlignPass {
    pub body: String,
    /// Held where it was, placed (joined to a held pass by fits), and moved.
    pub held: bool,
    pub placed: bool,
    pub moved: bool,
    /// For a pass placed from wherever it lay, where the winning start came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searched: Option<String>,
    /// Its Move feature, as `solid.move` replies, when it moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<FeatureResult>")]
    pub feature: Option<Value>,
}

/// A pair of passes and what fitting them together found.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanAlignLink {
    pub a: String,
    pub b: String,
    /// The share of one lying on the other before and after, and their typical gap after (mm).
    pub overlap_before: f64,
    pub overlap_after: f64,
    pub rms_after: f64,
    /// Whether it took part, and why not (or what to know) otherwise.
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// How far the pair's own fit is from where the solution lays them (mm and degrees).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disagreement: Option<[f64; 2]>,
}

/// Lay a scan by points picked in pairs: each point on it onto its partner on what it is laid on
/// (another scan, a model, or anywhere), then, with `refine`, fitted onto that surface. One undo
/// step, kept as a Move of the scan.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanAlignPairsParams {
    /// The scan to move. Default: the selected or only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Points on the scan, in order.
    pub from: Vec<Point3>,
    /// Their partners, in the same order (three pairs or more).
    pub onto: Vec<Point3>,
    /// What the partners are on: another scan or a model body, to fit onto after the points.
    #[serde(default)]
    pub to: Option<String>,
    /// Fit onto `to` after the points. Default: true when `to` is given.
    #[serde(default)]
    pub refine: Option<bool>,
}

/// What `scan.align_pairs` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanAlignPairsResult {
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// How far each point lies from its partner after the points' move, in order, their root
    /// mean square, and the pair that fits worst (from 0).
    pub residuals: Vec<f64>,
    pub rms: f64,
    pub worst: usize,
    /// With refine: how far the scan lies from `to` after the fit, and the share matched (none
    /// when the surfaces were too sparse to fit, and the points' move stands).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refined_rms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched: Option<f64>,
    pub moved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<FeatureResult>")]
    pub feature: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Lay a scan onto a model (a solid or surface body, the CAD it was made from or is checked
/// against): fitted onto its surface as Align to Scan fits one pass onto another. One undo step,
/// kept as a Move of the scan; the model is not moved.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanAlignModelParams {
    /// The scan to move. Default: the selected or only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Explicit scans to place together, instead of `body` and its registered set.
    #[serde(default)]
    pub bodies: Option<Vec<String>>,
    /// With one named or selected scan, place only that scan and its derived geometry.
    #[serde(default)]
    pub alone: Option<bool>,
    /// The model. Default: the selected solid or surface body, else the only one.
    #[serde(default)]
    pub model: Option<String>,
    /// Search the ways the scan could lie on the model as well as from where it lies. Default:
    /// true.
    #[serde(default)]
    pub search: Option<bool>,
    /// The share of the scan, 0 to 0.6, the fit may leave out because the model has nothing near
    /// it (fixtures, the table). Default: 0.2.
    #[serde(default)]
    pub ignored: Option<f64>,
}

/// What `scan.align_to_model` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanAlignModelResult {
    pub body: String,
    pub model: String,
    pub moved: bool,
    /// How far the scan lay from the model before and after (trimmed root mean square, mm), and
    /// the share of it lying on the model after.
    pub rms_before: f64,
    pub rms_after: f64,
    pub matched: f64,
    /// The root mean square of the distances of the share that lies on the model (`matched`), mm.
    pub rms_matched: f64,
    pub start: String,
    pub converged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rival: Option<String>,
    /// What to know besides the numbers, when there is something: the scan was left where it was
    /// because fitting it moved it further off, only a small share of it lies on the other, or the
    /// fit was still settling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<FeatureResult>")]
    pub feature: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::{ScanAlignAllParams, ScanAlignDatumParams, ScanAlignModelParams, ScanAlignPairsParams, ScanDatumPlaneParams};
    use crate::schema::input_schema_for;
    use crate::schema::tests::assert_keys;

    #[test]
    fn schemas_and_the_key_check_agree() {
        assert_keys(input_schema_for::<ScanAlignAllParams>(), &["bodies", "hold", "overlap", "search"]);
        assert_keys(input_schema_for::<ScanAlignPairsParams>(), &["body", "from", "onto", "refine", "to"]);
        assert_keys(input_schema_for::<ScanAlignModelParams>(), &["alone", "bodies", "body", "ignored", "model", "search"]);
        assert_keys(input_schema_for::<ScanAlignDatumParams>(), &["alone", "bodies", "body", "inside", "planes", "tolerance"]);
        assert_keys(input_schema_for::<ScanDatumPlaneParams>(), &["body", "normal", "point"]);
    }
}

/// Combine several passes of one part into one scan: the others are laid on `body` as Align All
/// Scans lays them (`body` held where it is), then fused into it as Remesh fuses passes, one even
/// surface from all of them. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanCombineParams {
    /// The scan the others are fused into, and held where it is. Default: the first of the
    /// selected scans, else the first scan.
    #[serde(default)]
    pub body: Option<String>,
    /// The other passes. Default: the other selected scans, else every other scan.
    #[serde(default)]
    pub with: Option<Vec<String>>,
    /// Lay the passes on `body` first. Default: true; false when they already lie together.
    #[serde(default)]
    pub align: Option<bool>,
    /// Place a pass that does not yet lie on the others from wherever it lies. Default: true.
    #[serde(default)]
    pub search: Option<bool>,
    /// The least share of a pass two passes must have in common to be fitted to each other, 0.02
    /// to 0.9. Default: 0.1.
    #[serde(default)]
    pub overlap: Option<f64>,
    /// The new mesh's edge length. Default: the scan's typical edge.
    #[serde(default)]
    pub cell: Option<Value>,
    /// Keep sharp edges and corners sharp. Default: false.
    #[serde(default)]
    pub sharp: Option<bool>,
}

/// What `scan.combine` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanCombineResult {
    /// The scan the passes were fused into, and the passes.
    pub body: String,
    pub with: Vec<String>,
    /// What Align All Scans did; absent when `align` was false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<ScanAlignAllResult>")]
    pub aligned: Option<Value>,
    /// What Remesh did: the new mesh and how well it keeps to the passes.
    #[schemars(with = "super::scan_mesh::ScanRemeshResult")]
    pub fused: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// One datum plane of `scan.align_datum`: a point on it, and either a direction (an exact plane,
/// such as a construction plane's) or none, when the plane is fitted to the face of the scan the
/// point is on.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanDatumPlaneParams {
    /// Scan pass to fit at the picked point. It must belong to the placement set.
    #[serde(default)]
    pub body: Option<String>,
    /// A point on the plane; without `normal`, a point on the face of the scan to fit it to.
    pub point: Point3,
    /// The plane's direction, either way. Default: the plane fitted to the face at `point`.
    #[serde(default)]
    pub normal: Option<Direction3>,
}

/// Lay a scan in the frame of three datum planes: the first plane (the one the part rests on)
/// becomes Z = 0, the second, turned square to the first, X = 0, and the third Y = 0, so the part
/// stands in the frame's positive corner when the planes are the faces of a box it sits in. One
/// undo step, kept as a Move of the scan.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanAlignDatumParams {
    /// The scan to move. Default: the selected or only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Explicit scans to place together, instead of `body` and its registered set.
    #[serde(default)]
    pub bodies: Option<Vec<String>>,
    /// With one named or selected scan, place only that scan and its derived geometry.
    #[serde(default)]
    pub alone: Option<bool>,
    /// The three planes, primary first.
    pub planes: Vec<ScanDatumPlaneParams>,
    /// A point on the part's side of all three planes. Default: the middle of the scan's box.
    #[serde(default)]
    pub inside: Option<Point3>,
    /// How far from a fitted plane a point of the scan may lie to belong to its face, a length.
    /// Default: by the scan's size.
    #[serde(default)]
    pub tolerance: Option<Value>,
}

/// A datum plane as used, in the scan's own coordinates before the move.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanDatumPlane {
    /// A point on the plane.
    pub point: [f64; 3],
    /// Its direction, toward the part.
    pub normal: [f64; 3],
    /// Fitted to the scan (true) or given exactly.
    pub fitted: bool,
    /// For a fitted plane: the triangles and area (mm²) of the face it was fitted to, and how far
    /// that face lies from the plane, root mean square and worst (mm).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triangles: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

/// What `scan.align_datum` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanAlignDatumResult {
    pub body: String,
    /// The three planes as used, in the scan's coordinates before the move.
    pub planes: Vec<ScanDatumPlane>,
    /// The corner the planes met in (before the move), now the origin.
    pub origin: [f64; 3],
    /// The frame's X, Y and Z axes (before the move), now the world's.
    pub axes: [[f64; 3]; 3],
    /// The angles between the planes: first and second, first and third, second and third (degrees).
    pub angles: [f64; 3],
    /// How far the worst of them is from a right angle (degrees). The frame follows the first
    /// plane exactly, the second to within this, and the third only for where the origin is.
    pub off_square: f64,
    /// Whether the part lies on the positive Y side of the third plane. False when the planes in
    /// this order make a left-handed corner: the part then lies at negative Y.
    pub third_inside: bool,
    pub moved: bool,
    /// Its Move feature, as `solid.move` replies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<FeatureResult>")]
    pub feature: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
