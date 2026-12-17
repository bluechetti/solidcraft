//! Contracts and result types for `scan.plan`, `scan.plan_region` and `scan.verdict` in
//! `cmd/scan_plan.rs`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::types::LengthExpr;

/// Set what a scan is being turned into: how the part was made, the share of the scan (and of the
/// model) that must be within the tolerance of the other, and the tolerance itself (as
/// `scan.tolerance` sets it). Kept in the design for that scan; one undo step. With nothing given it
/// changes nothing and says what the scan has.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanPlanParams {
    /// The scan (mesh body). Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub scan: Option<String>,
    /// The same as `scan`, the name every other scan command gives the scan.
    #[serde(default)]
    pub body: Option<String>,
    /// How the part was made: machined | moulded_or_die_cast | sand_cast_forged_or_printed | sheet |
    /// worn | freeform | unknown. It sets the target when none is given (0.90 machined, sheet and
    /// unknown; 0.85 castings, prints and worn parts; 0.75 freeform).
    #[serde(default)]
    pub process: Option<String>,
    /// The share from 0.5 to 1 that must be within the tolerance both ways.
    #[serde(default)]
    pub target: Option<f64>,
    /// The scan's tolerance, a length above 0 (the same as `scan.tolerance`).
    #[serde(default)]
    pub tolerance: Option<LengthExpr>,
    /// What the model is for: replacement (a part that must fit: mating sizes to design values) |
    /// copy (the part as scanned) | none (not said).
    #[serde(default)]
    pub purpose: Option<String>,
    /// The kind of model wanted, which Scan to CAD builds when it is not told: editable (features
    /// to edit, whatever they hold of the scan) | exact (the closest copy: a wrap, unless the
    /// features hold as much) | best (not said: the features where they hold the scan as the
    /// plan asks, else whichever holds more).
    #[serde(default)]
    pub want: Option<String>,
    /// True takes the plan away (the tolerance stays). Alone.
    #[serde(default)]
    pub reset: Option<bool>,
}

/// A region of a plan as replies show it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanPlanRegionView {
    pub name: String,
    pub at: [f64; 3],
    /// open | built | skipped | inferred.
    pub state: String,
    /// The feature that built it (built).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// Why (skipped, inferred).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What the user marked it as: focus | hold | ignore | keep (don't touch).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// The size held there, mm (hold).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<f64>,
    /// Where the held size is (hold): one point on a round face, or one on each of two opposite faces.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hold_at: Vec<[f64; 3]>,
    /// The kept scan selection that is its extent (`scan.select {"saved": name}` selects it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
}

/// What `scan.plan` and `scan.plan_region` return.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanPlanResult {
    pub scan: String,
    /// Whether the scan has a plan.
    pub planned: bool,
    pub process: String,
    /// The target share (the plan's, else the process's).
    pub target: f64,
    /// The scan's tolerance in mm.
    pub tolerance: f64,
    /// Where it comes from: kept | from_noise | default (see `scan.tolerance`).
    pub tolerance_source: String,
    pub regions: Vec<ScanPlanRegionView>,
    /// What the model is for (replacement or copy), when said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    /// The kind of model wanted (editable or exact), when said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub want: Option<String>,
    /// Whether this call changed the design.
    pub changed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Add a region to a scan's plan, or change one: built by a feature, skipped or inferred with a
/// reason, open again, or removed. A scan with no plan gets one (process unknown). One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanPlanRegionParams {
    #[serde(default)]
    pub scan: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    /// The region's name.
    pub name: String,
    /// A point [x, y, z] on the scan inside the region: needed to add one.
    #[serde(default)]
    pub at: Option<[f64; 3]>,
    /// open (the default for a new region) | built (with `feature`) | skipped (with `reason`) |
    /// inferred (with `reason`) | removed.
    #[serde(default)]
    pub state: Option<String>,
    /// The feature that built it, by name or id (built).
    #[serde(default)]
    pub feature: Option<String>,
    /// True: the part of the scan selected now is the region's extent, kept in the design as a
    /// selection (`at` then defaults to a point in it).
    #[serde(default)]
    pub selected: Option<bool>,
    /// What the user marked it as: focus (work here first) | hold (a size there, `hold` mm) |
    /// ignore (left out of the verdict: worn, damaged, a fixture) | keep (don't touch: an agent
    /// may not change the scan there or the feature that built it) | none.
    #[serde(default)]
    pub role: Option<String>,
    /// The size held there, mm (role hold).
    #[serde(default)]
    pub hold: Option<f64>,
    /// Where the held size is: one point on a round face (its diameter) or two, one on each of two
    /// opposite faces. Default with `selected`: read off the selection's shapes.
    #[serde(default)]
    pub hold_at: Option<Vec<[f64; 3]>>,
    /// Why it was skipped, or what it was inferred from.
    #[serde(default)]
    pub reason: Option<String>,
}

/// Whether the model of a scan is done: Scan Deviation read both ways at the scan's tolerance
/// against the plan's target (or the default), the plan's regions and the timeline. Changes nothing
/// (the map shown stays as it was).
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanVerdictParams {
    #[serde(default)]
    pub scan: Option<String>,
    /// The same as `scan`.
    #[serde(default)]
    pub body: Option<String>,
    /// The model (a solid or surface body). Default: as Scan Deviation picks it.
    #[serde(default)]
    pub model: Option<String>,
    /// Model bodies measured together. Use instead of `model`.
    #[serde(default)]
    pub models: Option<Vec<String>>,
    /// Judge once at this tolerance (a length above 0) in place of the scan's. The scan's own is
    /// not changed; the reply's `tolerance_source` is then `given` and `scan_tolerance` the scan's.
    #[serde(default)]
    pub tolerance: Option<LengthExpr>,
    /// False leaves `form` (why the scan is off the model) out of the reply. Default: true.
    #[serde(default)]
    pub form: Option<bool>,
}

/// One reason the model is not done (or a note: no_plan, unseen).
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanVerdictIssue {
    /// out_of_tolerance | not_on_the_scan | region_open | feature_failed | rolled_back | no_plan | unseen | unchecked |
    /// face_off (a note: a face of the model in the wrong place or of the wrong size, see `form`).
    pub code: String,
    pub detail: String,
}

/// A place beyond the tolerance a feature wide.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanVerdictPlace {
    pub at: [f64; 3],
    /// How far beyond, at its deepest (mm).
    pub depth: f64,
    /// Its area (mm²).
    pub area: f64,
    /// extra (the model has material the scan does not) | missing.
    pub kind: String,
}

/// A step to take next.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanVerdictStep {
    pub command: String,
    pub why: String,
    pub params: serde_json::Value,
}

/// What `scan.verdict` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanVerdictResult {
    /// met | not_done.
    pub verdict: String,
    pub scan: String,
    pub model: String,
    /// The body names when comparing several bodies as one model.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    pub planned: bool,
    pub target: f64,
    /// The tolerance judged at, in mm.
    pub tolerance: f64,
    /// Where it comes from: kept (set for the scan) | from_noise (three times the scan's noise) |
    /// default (0.1 mm) | given (to this call).
    pub tolerance_source: String,
    /// The scan's own tolerance in mm, when another was given to judge at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan_tolerance: Option<f64>,
    /// The share of the scan's surface within the tolerance of the model.
    pub scan_within: f64,
    /// The share of the model's surface with the scan within the tolerance of it.
    pub model_within: f64,
    /// The share of the model's surface past the scan's open rim, left out of `model_within`:
    /// the scan cannot check it. Absent when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_unchecked: Option<f64>,
    /// Why the scan is off the model: the model's faces misplaced or missized, against what no
    /// face of that kind holds. A reading: it does not change `verdict`. Absent against a mesh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<super::scan::ScanForm>,
    /// `scan_within` and `model_within` with the part's own deviation set aside
    /// (`form.part_deviation`), when it has one: the verdict is met by these with the deviation
    /// listed (`part_deviation` among the issues) where only the scan and the model being off
    /// each other kept it from the target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan_within_aside: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_within_aside: Option<f64>,
    pub issues: Vec<ScanVerdictIssue>,
    pub places: Vec<ScanVerdictPlace>,
    pub next: Vec<ScanVerdictStep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::input_schema_for;
    use crate::schema::tests::assert_keys;

    #[test]
    fn scan_plan_commands_take_these_keys() {
        assert_keys(input_schema_for::<ScanPlanParams>(), &["body", "process", "purpose", "reset", "scan", "target", "tolerance", "want"]);
        assert_keys(
            input_schema_for::<ScanPlanRegionParams>(),
            &["at", "body", "feature", "hold", "hold_at", "name", "reason", "role", "scan", "selected", "state"],
        );
        assert_keys(input_schema_for::<ScanVerdictParams>(), &["body", "form", "model", "models", "scan", "tolerance"]);
    }
}

/// Known Size: a size the user measured on the part (callipers across two faces, or a bore's
/// diameter) against the scan's. It says how far the scan is off; with `apply`, it scales the scan
/// to agree, when it is a scanner's scale error (within 5 %), not a wrong pick or unit; with a second size (`check`) that
/// the scaled scan agrees with, by any factor up to 1000.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanKnownSizeParams {
    #[serde(default)]
    pub scan: Option<String>,
    /// The same as `scan`.
    #[serde(default)]
    pub body: Option<String>,
    /// Two points on the scan, one on each of two parallel faces: the size is between them.
    #[serde(default)]
    pub between: Option<Vec<[f64; 3]>>,
    /// A point on a round face (a bore or a boss): the size is its diameter.
    #[serde(default)]
    pub diameter: Option<[f64; 3]>,
    /// The size measured on the part, in mm.
    pub value: f64,
    /// Scale the scan so it measures `value` there. Default: false (only say how far off it is).
    #[serde(default)]
    pub apply: Option<bool>,
    /// A second size measured on the part, read the same way as the first. It checks the scale the first gives: the scan,
    /// scaled so, must measure it (within `check_within`). With it the scan may be scaled by far more than 5 % (a scan
    /// with no true scale, as a phone gives), and `apply` is refused when the two sizes disagree.
    #[serde(default)]
    pub check: Option<ScanKnownSizeCheckParams>,
    /// How far the check may be off once the scan is scaled, as a share of it. Default 0.02; at most 0.1.
    #[serde(default)]
    pub check_within: Option<f64>,
}

/// The second size of Known Size: `between` or `diameter` as for the first, and the size measured on the part.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanKnownSizeCheckParams {
    /// Two points on the scan, one on each of two parallel faces.
    #[serde(default)]
    pub between: Option<Vec<[f64; 3]>>,
    /// A point on a round face: the size is its diameter.
    #[serde(default)]
    pub diameter: Option<[f64; 3]>,
    /// The size measured on the part, in mm.
    pub value: f64,
}

/// How the check size read, once the scan is scaled by what the first size gives.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanKnownSizeCheck {
    /// between or diameter.
    pub kind: String,
    /// The size on the scan as it is now, and the size given, in mm.
    pub measured: f64,
    pub value: f64,
    /// What the scan would measure there once scaled by `factor`, in mm.
    pub predicted: f64,
    /// How far `predicted` is from `value`, as a share (above 0: the scan would be large).
    pub off: f64,
    /// Whether it is within `check_within`.
    pub agrees: bool,
}

/// What Known Size read.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanKnownSizeResult {
    pub scan: String,
    /// between or diameter.
    pub kind: String,
    /// The size on the scan and the size given, in mm.
    pub measured: f64,
    pub value: f64,
    /// What the scan would be scaled by to agree (value / measured), and how far off it is as a
    /// share (measured / value - 1: above 0 the scan is large).
    pub factor: f64,
    pub off: f64,
    /// Whether the scan was scaled.
    pub applied: bool,
    /// The second size, when one was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<ScanKnownSizeCheck>,
    pub note: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
