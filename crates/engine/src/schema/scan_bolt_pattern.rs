//! Contracts and result types for `scan.bolt_pattern` (`cmd/scan_bolt_pattern.rs`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::types::Point3;

/// Read a scan's bolt pattern: the holes of one size on a circle, that circle's diameter and
/// middle, and the bore at its middle. Changes nothing.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanBoltPatternParams {
    /// The scan. Default: the selected or only one.
    #[serde(default)]
    pub body: Option<String>,
    /// A point on the flat face the holes are in (a wheel's mounting face, a flange's gasket
    /// face): the holes are looked for along that face's normal, and how flat the face is, is
    /// read too. Not with `direction`.
    #[serde(default)]
    pub point: Option<Point3>,
    /// The way the holes run: `X`, `Y`, `Z`, or [x, y, z]. Default, with no `point` either: each
    /// of X, Y and Z is tried and the one with the most holes on a circle taken, so the scan must
    /// stand square to them (Align to Own Axes, Stand on Base).
    #[serde(default)]
    pub direction: Option<Value>,
    /// How close each hole's cut must lie to a circle, a length. Default: the scan's tolerance.
    #[serde(default)]
    pub tolerance: Option<Value>,
}

/// A round hole through the scan.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanBoltHole {
    /// Where its axis crosses the plane the pattern is measured on, and its axis.
    pub middle: [f64; 3],
    pub axis: [f64; 3],
    pub diameter: f64,
    /// How far the scan's cut lies from that circle: root mean square, mm.
    pub rms: f64,
}

/// The face a point was given on.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanBoltFace {
    /// Its normal, and how far the scan there lies from a plane: root mean square and most, mm.
    pub normal: [f64; 3],
    pub rms: f64,
    pub max: f64,
}

/// What `scan.bolt_pattern` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanBoltPatternResult {
    pub body: String,
    /// The way the holes were looked for along.
    pub direction: [f64; 3],
    /// How many holes the pattern has, the diameter of the circle through their middles (the
    /// pitch circle diameter) and that circle's middle.
    pub count: usize,
    pub pcd: f64,
    pub middle: [f64; 3],
    /// The holes' diameter: the mean, and the smallest and largest.
    pub hole_diameter: f64,
    pub hole_diameter_least: f64,
    pub hole_diameter_most: f64,
    /// The farthest a hole's middle lies from the circle (mm; 0 for three holes, which any
    /// circle passes through) and the farthest the angle between neighbours is from even
    /// spacing (degrees).
    pub off_circle: f64,
    pub off_even: f64,
    /// The pattern's holes, in order round the circle.
    pub holes: Vec<ScanBoltHole>,
    /// The bore: the largest round hole about the circle's middle, and how far its middle is
    /// from the circle's (mm).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bore: Option<ScanBoltHole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bore_off: Option<f64>,
    /// The other round holes seen, largest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<ScanBoltHole>,
    /// With `point`: the face there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<ScanBoltFace>,
    /// The tolerance each hole was read within.
    pub tolerance: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
