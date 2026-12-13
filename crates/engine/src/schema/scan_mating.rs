//! Contracts and result types for `scan.mating` (`cmd/scan_mating.rs`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Read the faces a scanned part mates by: its large flat faces with round holes in them, each
/// hole sized off its own wall, holes drilled alike snapped to one size. Changes nothing.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanMatingParams {
    /// The scan. Default: the selected or only one.
    #[serde(default)]
    pub body: Option<String>,
    /// How close each hole's cuts must lie to a circle, a length. Default: Find All's tolerance.
    #[serde(default)]
    pub tolerance: Option<Value>,
}

/// A round hole in a mating face.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanMatingHole {
    /// Where its axis crosses the face's plane, and its axis (unit, into the part).
    pub middle: [f64; 3],
    pub axis: [f64; 3],
    /// Its size: the diameter of the holes of one size it is one of (their mean), and its own
    /// diameter as read off its wall, and the difference (own less size).
    pub diameter: f64,
    pub own_diameter: f64,
    pub deviation: f64,
    /// How far its wall's cuts lie from the circle read: root mean square, mm.
    pub rms: f64,
}

/// Holes of one size in a face.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanMatingSize {
    pub diameter: f64,
    pub count: usize,
    /// The farthest a hole of this size reads from it, mm (diameter).
    pub most_deviation: f64,
}

/// The holes of one size on one circle, where three or more are.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanMatingPattern {
    pub count: usize,
    /// The circle through their middles: its diameter and middle, and the farthest a hole lies
    /// from it (mm).
    pub pcd: f64,
    pub middle: [f64; 3],
    pub off_circle: f64,
}

/// A face the part mates by.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanMatingFace {
    /// Find All's number for it, a point on its plane and its normal (out of the part).
    pub shape: usize,
    pub point: [f64; 3],
    pub normal: [f64; 3],
    /// The scan's area on it (mm²) and how far it lies from the plane (root mean square, mm).
    pub area: f64,
    pub flatness: f64,
    /// How many round holes are in it, the holes (largest first) and their sizes (smallest
    /// first).
    pub hole_count: usize,
    pub holes: Vec<ScanMatingHole>,
    pub sizes: Vec<ScanMatingSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<ScanMatingPattern>,
}

/// What `scan.mating` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanMatingResult {
    pub body: String,
    /// The faces, largest first; empty when no large flat face has a round hole in it.
    pub faces: Vec<ScanMatingFace>,
    pub tolerance: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
