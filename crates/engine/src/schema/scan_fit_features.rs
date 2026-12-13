//! Contract and result for `scan.fit_features` (`cmd/scan_fit_features.rs`): a built model's
//! feature values set again against the scan.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Set the values of the features that made a model from a scan (depths, drafts, radii) again,
/// each to where the scan says, a change kept only where the scan and the model agree better
/// both ways. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanFitFeaturesParams {
    /// The scan. Default: the selected or only one.
    #[serde(default)]
    pub scan: Option<String>,
    /// The model built from it. Default: the only solid body.
    #[serde(default)]
    pub body: Option<String>,
    /// The most values tried in all: the budget that makes the search the same on every machine.
    /// Default: 20.
    #[serde(default)]
    pub tries: Option<u32>,
    /// A cap on the seconds spent trying values, past the tries (it stops between tries).
    /// Default: 120.
    #[serde(default)]
    pub seconds: Option<f64>,
    /// The most features tried, those that hold the most of the model off the scan first.
    /// Default: 12.
    #[serde(default)]
    pub features: Option<usize>,
}

/// How much of the scan and of the model agree within the scan's tolerance (shares of each).
#[derive(Clone, Copy, Debug, Serialize, JsonSchema)]
pub struct ScanFitShares {
    pub scan: f64,
    pub model: f64,
}

/// One feature value changed.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanFitChange {
    /// The feature, and the parameter that holds the value.
    pub feature: String,
    pub parameter: String,
    /// The value before and after (in the parameter's own unit: mm, or degrees).
    pub from: f64,
    pub to: f64,
}

/// What `scan.fit_features` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFitFeaturesResult {
    pub scan: String,
    pub body: String,
    /// Both ways before and after.
    pub before: ScanFitShares,
    pub after: ScanFitShares,
    /// The values changed, in the order they were.
    pub changed: Vec<ScanFitChange>,
    /// How many values were tried, and the seconds spent.
    pub tried: usize,
    pub seconds: f64,
    /// What it did, in words.
    pub note: String,
}
