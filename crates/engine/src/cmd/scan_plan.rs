//! A scan's plan (`scan.plan`, `scan.plan_region`) and the verdict on its model (`scan.verdict`):
//! whether the model is done, computed from the design (Scan Deviation both ways at the scan's
//! tolerance against the plan's target, the plan's regions, the timeline), never from what was
//! clicked, so neither a person nor an agent hands over part of a part as finished.

use cad_geom::det::DetMath as _;
use serde_json::{Value, json};
use solidcraft_doc::scan_plan::{MAX_REGIONS, MAX_SCANS, MAX_TEXT, Process, Purpose, Region, RegionState, Role, ScanPlan, Want, valid_target};
use solidcraft_geom::Vec3Geom as _;
use solidcraft_scan::verdict::{Place, Reading, judge};

use super::{CommandSpec, mesh_name, tolerance};
use crate::params::{bad, bool_, str_};
use crate::schema::scan_plan::{
    ScanKnownSizeCheck, ScanKnownSizeParams, ScanKnownSizeResult, ScanPlanParams, ScanPlanRegionParams, ScanPlanRegionView, ScanPlanResult,
    ScanVerdictIssue, ScanVerdictParams, ScanVerdictPlace, ScanVerdictResult, ScanVerdictStep,
};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session};

const PLAN: TypedContract<ScanPlanParams> = TypedContract::new();
const REGION: TypedContract<ScanPlanRegionParams> = TypedContract::new();
const VERDICT: TypedContract<ScanVerdictParams> = TypedContract::new();
const KNOWN_SIZE: TypedContract<ScanKnownSizeParams> = TypedContract::new();
/// The most a scan is scaled to a known size: a scanner's scale error, not a wrong pick or unit.
const MOST_SCALE: f64 = 0.05;
/// The most a scan is scaled when a second size agrees with the scale: a scan with no true scale (a phone's), or one in
/// the wrong unit, either way up. A factor beyond it is a wrong pick or reading.
const MOST_CHECKED_SCALE: f64 = 1000.0;
/// How far the second size may be off once the scan is scaled, and the most it may be given as.
const CHECK_WITHIN: f64 = 0.02;
const CHECK_WITHIN_MOST: f64 = 0.1;

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("scan.plan", "Scan Plan", crate::checked!("scan.plan", plan))
        .icon("curvature_map")
        .contract(&PLAN)
        .output(output_schema_for::<ScanPlanResult>)
        .params("scan? (or body?): mesh body (default: the selected or only one); process?: machined|moulded_or_die_cast|sand_cast_forged_or_printed|sheet|worn|freeform|unknown (sets the target when none is given: 0.90 machined, sheet, unknown; 0.85 castings, prints, worn; 0.75 freeform); target?: 0.5…1, the share of the scan and of the model that must be within the tolerance of the other; want?: editable|exact|best, the kind of model scan.to_cad builds when it is not told (editable: features, whatever they hold; exact: the closest copy, a wrap unless the features hold as much; best: features where they hold the scan as the plan asks, else whichever holds more); tolerance?: length (as scan.tolerance); reset?: true takes the plan away (the tolerance stays): what the scan is being turned into, kept in the design and read by scan.verdict; one undo step when it changes → scan, planned, process, target, tolerance, regions, changed"),
    CommandSpec::new("scan.plan_region", "Plan Region", crate::checked!("scan.plan_region", plan_region))
        .icon("curvature_map")
        .contract(&REGION)
        .output(output_schema_for::<ScanPlanResult>)
        .params("scan? (or body?): mesh body; name: the region's name; at?: [x,y,z] a point on the scan inside it (needed to add one); state?: open|built|skipped|inferred|removed (default open for a new one); feature?: the feature that built it (built); reason?: why it was skipped, or what it was inferred from (skipped, inferred): a region of the part in the scan's plan, which scan.verdict wants built, skipped or inferred before it says met; a scan with no plan gets one; one undo step → as scan.plan"),
    CommandSpec::new("scan.known_size", "Known Size", crate::checked!("scan.known_size", known_size))
        .icon("measure")
        .contract(&KNOWN_SIZE)
        .output(output_schema_for::<ScanKnownSizeResult>)
        .params("scan? (or body?): mesh body; between?: [[x,y,z], [x,y,z]] two points on the scan, one on each of two parallel faces; diameter?: [x,y,z] a point on a round face; value: mm, the size measured on the part (callipers); apply?: bool (default false): the scan's size there (planes or a cylinder fitted at the points, nothing kept) against the size measured, how far off the scan is, and with `apply` the scan scaled about its middle to agree, refused when it is more than 5 % off (a wrong pick, or the wrong unit: mesh.units); one undo step when applied check?: {between?|diameter?, value}, a second size measured on the part, read the same way: the scan scaled by the first size must measure it (within check_within?, a share, default 0.02, at most 0.1), and with it `apply` scales by any factor from 0.001 to 1000 (a scan with no true scale, a phone's), refused when the two disagree; without it only within 5 % → check?{kind, measured, value, predicted, off, agrees}, scan, kind, measured, value, factor, off, applied, note"),
    CommandSpec::new("scan.verdict", "Model vs Scan Check", crate::checked!("scan.verdict", verdict))
        .icon("curvature_map")
        .contract(&VERDICT)
        .output(output_schema_for::<ScanVerdictResult>)
        .params("scan? (or body?): mesh body; model?: one model body; models?: model bodies measured together (else use the selected model or scan.deviation default); tolerance?: length (judge this once at another tolerance; the scan's own is not changed, and `scan_tolerance` says what it is); form?: bool (default true: false leaves `form` out): whether the model of the scan is done, met only when the scan and the model are each within the tolerance of the other over the plan's target share (else the default, 0.90), every region of the plan is built, skipped or inferred, no feature failed and the design is not rolled back; changes nothing → verdict: met|not_done, scan, model, planned, target, tolerance, tolerance_source (kept|from_noise|default|given), scan_within, model_within, scan_within_aside?, model_within_aside? (with the part's own deviation set aside, `form.part_deviation`: a face of the design turned a little, surely read; met by these, the deviation listed as the issue part_deviation, where only the two shares fell short), form? (why the scan is off the model, as scan.deviation's `form`: the model's faces misplaced or missized against what no face of that kind holds; a reading that does not change the verdict, with the note `face_off` when half a hundredth of the scan or more is on such faces, and `detail_unbuilt` when a fifth of a hundredth or more is lettering or marks the model lacks), issues [{code, detail}] (model_mesh_off among them does not fail the verdict: it says how far the measurement itself is out; nor does region_stale: a region whose kept extent no longer fits the scan, so an ignored one is judged with the rest until it is marked again), places [{at, depth, area, kind: extra|missing}] (the worst three), next [{command, why, params}]"),
];

fn to_value<T: serde::Serialize>(v: T) -> Result<Value> {
    serde_json::to_value(v).map_err(|e| EngineError::Other(e.to_string()))
}

/// The scan named by `scan` or `body` (the same thing), else the selected or only one.
fn scan_of(s: &Session, p: &Value, cmd: &str) -> Result<String> {
    let named = match (str_(p, "scan"), str_(p, "body")) {
        (Some(a), Some(b)) if a != b => return Err(bad(cmd, format!("`scan` (`{a}`) and `body` (`{b}`) name different scans: give one"))),
        (a, b) => a.or(b),
    };
    mesh_name(s, &json!({ "body": named }), cmd)
}

fn process_name(p: Process) -> &'static str {
    match p {
        Process::Machined => "machined",
        Process::MouldedOrDieCast => "moulded_or_die_cast",
        Process::SandCastForgedOrPrinted => "sand_cast_forged_or_printed",
        Process::Sheet => "sheet",
        Process::Worn => "worn",
        Process::Freeform => "freeform",
        Process::Unknown => "unknown",
    }
}

fn process_of(name: &str) -> Option<Process> {
    [
        Process::Machined,
        Process::MouldedOrDieCast,
        Process::SandCastForgedOrPrinted,
        Process::Sheet,
        Process::Worn,
        Process::Freeform,
        Process::Unknown,
    ]
    .into_iter()
    .find(|p| process_name(*p) == name.trim())
}

fn view(r: &Region) -> ScanPlanRegionView {
    let (state, feature, reason) = match &r.state {
        RegionState::Open => ("open", None, None),
        RegionState::Built { feature } => ("built", Some(feature.clone()), None),
        RegionState::Skipped { reason } => ("skipped", None, Some(reason.clone())),
        RegionState::Inferred { reason } => ("inferred", None, Some(reason.clone())),
    };
    ScanPlanRegionView {
        name: r.name.clone(),
        at: r.at,
        state: state.into(),
        feature,
        reason,
        role: r.role.map(|x| role_name(x).to_owned()),
        hold: r.hold,
        hold_at: r.hold_at.clone(),
        selection: r.selection.clone(),
    }
}

fn role_name(r: Role) -> &'static str {
    match r {
        Role::Focus => "focus",
        Role::Hold => "hold",
        Role::Ignore => "ignore",
        Role::Keep => "keep",
    }
}

fn purpose_name(p: Purpose) -> &'static str {
    match p {
        Purpose::Replacement => "replacement",
        Purpose::Copy => "copy",
    }
}

pub(crate) fn want_name(w: Want) -> &'static str {
    match w {
        Want::Editable => "editable",
        Want::Exact => "exact",
    }
}

/// The kind of model asked for in `p.want`: `Some(None)` for "best" (none said), `None` when the
/// key is not given.
pub(crate) fn want_given(p: &Value, cmd: &str) -> Result<Option<Option<Want>>> {
    Ok(match str_(p, "want").map(str::trim) {
        None => None,
        Some("editable") => Some(Some(Want::Editable)),
        Some("exact") => Some(Some(Want::Exact)),
        Some("best" | "none") => Some(None),
        Some(_) => return Err(bad(cmd, "`want` is editable, exact or best")),
    })
}

fn plan_reply(s: &Session, scan: String, changed: bool) -> Result<Value> {
    let kept = s.doc.scan_plans.get(&scan);
    let plan = kept.cloned().unwrap_or_default();
    to_value(ScanPlanResult {
        planned: kept.is_some(),
        process: process_name(plan.process).into(),
        target: plan.target(),
        tolerance: tolerance::of(s, &scan),
        tolerance_source: tolerance::resolved(s, &scan).source.name().into(),
        regions: plan.regions.iter().map(view).collect(),
        purpose: plan.purpose.map(|x| purpose_name(x).to_owned()),
        want: plan.want.map(|x| want_name(x).to_owned()),
        scan,
        changed,
        param_warnings: Vec::new(),
    })
}

/// Room for one more scan's plan.
fn room(s: &Session, scan: &str, cmd: &str) -> Result<()> {
    if scan.chars().count() > MAX_TEXT || (!s.doc.scan_plans.contains_key(scan) && s.doc.scan_plans.len() >= MAX_SCANS) {
        return Err(bad(cmd, "the design keeps as many scan plans as it can"));
    }
    Ok(())
}

fn plan(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.plan";
    let scan = scan_of(s, p, cmd)?;
    let reset = bool_(p, "reset") == Some(true);
    let process =
        match str_(p, "process") {
            Some(name) => Some(process_of(name).ok_or_else(|| {
                bad(cmd, "`process` is machined, moulded_or_die_cast, sand_cast_forged_or_printed, sheet, worn, freeform or unknown")
            })?),
            None => None,
        };
    let target = match p.get("target").filter(|v| !v.is_null()) {
        Some(v) => Some(v.as_f64().filter(|t| valid_target(*t)).ok_or_else(|| bad(cmd, "`target` is a share from 0.5 to 1"))?),
        None => None,
    };
    // Some(None): "none", the purpose taken away.
    let purpose = match str_(p, "purpose").map(str::trim) {
        None => None,
        Some("replacement") => Some(Some(Purpose::Replacement)),
        Some("copy") => Some(Some(Purpose::Copy)),
        Some("none") => Some(None),
        Some(_) => return Err(bad(cmd, "`purpose` is replacement, copy or none")),
    };
    let want = want_given(p, cmd)?;
    let given_tolerance = crate::params::expr(p, "tolerance");
    if reset && (process.is_some() || target.is_some() || given_tolerance.is_some() || purpose.is_some() || want.is_some()) {
        return Err(bad(cmd, "`reset` is given alone"));
    }
    let mut changed = false;
    // The tolerance as `scan.tolerance` sets it: one number every Scan-tab tool reads.
    if let Some(e) = given_tolerance {
        use solidcraft_doc::scan_tolerance;
        let mm = s.doc.eval(&e, solidcraft_doc::expr::Kind::Length).map_err(|e| bad(cmd, format!("tolerance: {e}")))?;
        if !scan_tolerance::valid(mm) {
            return Err(bad(cmd, "`tolerance` must be a length above 0"));
        }
        if !s.doc.scan_tolerances.contains_key(&scan) && s.doc.scan_tolerances.len() >= scan_tolerance::MAX_SCANS {
            return Err(bad(cmd, "the design keeps as many scan tolerances as it can"));
        }
        if s.doc.scan_tolerances.get(&scan) != Some(&mm) {
            s.doc_mut().scan_tolerances.insert(scan.clone(), mm);
            changed = true;
        }
    }
    if reset {
        if s.doc.scan_plans.contains_key(&scan) {
            s.doc_mut().scan_plans.remove(&scan);
            changed = true;
        }
    } else if process.is_some() || target.is_some() || purpose.is_some() || want.is_some() {
        room(s, &scan, cmd)?;
        let mut next = s.doc.scan_plans.get(&scan).cloned().unwrap_or_default();
        let was = s.doc.scan_plans.get(&scan).cloned();
        if let Some(process) = process {
            next.process = process;
        }
        if target.is_some() {
            next.target = target;
        }
        if let Some(purpose) = purpose {
            next.purpose = purpose;
        }
        if let Some(want) = want {
            next.want = want;
        }
        if was.as_ref() != Some(&next) {
            s.doc_mut().scan_plans.insert(scan.clone(), next);
            changed = true;
        }
    }
    plan_reply(s, scan, changed)
}

fn plan_region(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.plan_region";
    let scan = scan_of(s, p, cmd)?;
    let name = str_(p, "name").map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| bad(cmd, "needs the region's `name`"))?.to_owned();
    let text = |key: &str| str_(p, key).map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    let (feature, reason) = (text("feature"), text("reason"));
    for t in [Some(&name), feature.as_ref(), reason.as_ref()].into_iter().flatten() {
        if t.chars().count() > MAX_TEXT {
            return Err(bad(cmd, format!("a name or reason is kept to {MAX_TEXT} characters")));
        }
    }
    let at = match p.get("at").filter(|v| !v.is_null()) {
        Some(v) => Some(crate::params::vec3(v).filter(|q| q.is_finite()).ok_or_else(|| bad(cmd, "`at` is a point [x, y, z] of numbers"))?),
        None => None,
    };
    // Some(None): "none", the role taken away.
    let role = match str_(p, "role").map(str::trim) {
        None => None,
        Some("focus") => Some(Some(Role::Focus)),
        Some("hold") => Some(Some(Role::Hold)),
        Some("ignore") => Some(Some(Role::Ignore)),
        Some("keep") => Some(Some(Role::Keep)),
        Some("none") => Some(None),
        Some(_) => return Err(bad(cmd, "`role` is focus, hold, ignore, keep or none")),
    };
    let hold = match p.get("hold").filter(|v| !v.is_null()) {
        Some(v) => Some(v.as_f64().filter(|h| h.is_finite() && *h > 0.0).ok_or_else(|| bad(cmd, "`hold` is the size held there, in mm, above 0"))?),
        None => None,
    };
    let role = match (role, hold) {
        (None, Some(_)) => Some(Some(Role::Hold)),
        (Some(Some(Role::Hold)), None) => return Err(bad(cmd, "a region that holds a size gives it: `hold`, in mm")),
        (r, _) => r,
    };
    // The part of the scan selected now as the region's extent: kept in the design as a selection.
    let (selection, at) = if bool_(p, "selected") == Some(true) {
        let picked = s
            .scan_selection
            .clone()
            .filter(|k| k.scan == scan && k.count > 0 && k.current(s))
            .ok_or_else(|| bad(cmd, format!("nothing is selected on `{scan}`: select the region first (scan.select)")))?;
        let kept_name: String = format!("Region {name}").chars().take(200).collect();
        super::super::find_command("scan.keep_selection")
            .ok_or_else(|| EngineError::UnknownCommand("scan.keep_selection".into()))?
            .run_nested(s, &json!({"name": kept_name}))?;
        // A point in it: the middle of its first triangle, unless `at` was given.
        let first = super::shown_mesh(s, &scan).and_then(|m| {
            let t = picked.selected.iter().position(|on| *on)?;
            let [a, b, c] = *m.triangles.get(t)?;
            let q = |i: u32| m.positions.get(i as usize).copied();
            let (a, b, c) = (q(a)?, q(b)?, q(c)?);
            Some((a + b + c) / 3.0)
        });
        (Some(kept_name), at.or(first))
    } else {
        (None, at)
    };
    // A held size on the selection: where it is, from the shapes Find All reads there.
    let placed_hold = if role == Some(Some(Role::Hold)) && bool_(p, "selected") == Some(true) && p.get("hold_at").is_none() {
        hold_place(s, &scan)?
    } else {
        Vec::new()
    };
    let mut plan = s.doc.scan_plans.get(&scan).cloned().unwrap_or_default();
    let found = plan.regions.iter().position(|r| r.name == name);
    let state = match str_(p, "state").map(str::trim) {
        None => None,
        Some("open") => Some(RegionState::Open),
        Some("built") => {
            let f = feature.clone().ok_or_else(|| bad(cmd, "a built region names its `feature`"))?;
            let known = s.doc.find_feature(&f).ok_or_else(|| bad(cmd, format!("no feature `{f}`")))?;
            Some(RegionState::Built { feature: known.name.clone() })
        }
        Some("skipped") => Some(RegionState::Skipped { reason: reason.clone().ok_or_else(|| bad(cmd, "a skipped region says why in `reason`"))? }),
        Some("inferred") => {
            Some(RegionState::Inferred { reason: reason.clone().ok_or_else(|| bad(cmd, "an inferred region says what from in `reason`"))? })
        }
        Some("removed") => {
            let k = found.ok_or_else(|| bad(cmd, format!("the plan has no region `{name}`")))?;
            plan.regions.remove(k);
            room(s, &scan, cmd)?;
            s.doc_mut().scan_plans.insert(scan.clone(), plan);
            return plan_reply(s, scan, true);
        }
        Some(_) => return Err(bad(cmd, "`state` is open, built, skipped, inferred or removed")),
    };
    // Ignore says why for itself: the region is skipped, the user's reason or the role's.
    let state = match (state, role) {
        (None, Some(Some(Role::Ignore))) => Some(RegionState::Skipped {
            reason: reason.clone().unwrap_or_else(|| "marked by the user to ignore (worn, damaged or not part of it)".into()),
        }),
        (state, _) => state,
    };
    let before = plan.clone();
    let k = match found {
        Some(k) => {
            if let Some(at) = at {
                plan.regions[k].at = [at.x, at.y, at.z];
            }
            if let Some(state) = state {
                plan.regions[k].state = state;
            }
            k
        }
        None => {
            let at = at.ok_or_else(|| bad(cmd, format!("a new region `{name}` needs `at`, a point on the scan inside it (or `selected: true`)")))?;
            if plan.regions.len() >= MAX_REGIONS {
                return Err(bad(cmd, format!("a plan holds at most {MAX_REGIONS} regions")));
            }
            plan.regions.push(Region::new(name, [at.x, at.y, at.z], state.unwrap_or_default()));
            plan.regions.len() - 1
        }
    };
    let region = &mut plan.regions[k];
    if let Some(role) = role {
        region.role = role;
        if role != Some(Role::Hold) {
            region.hold = None;
        }
    }
    if hold.is_some() {
        region.hold = hold;
    }
    if selection.is_some() {
        region.selection = selection;
    }
    // Where a held size is: given (`hold_at`), else read off the selection's shapes.
    if let Some(points) = p.get("hold_at").filter(|v| !v.is_null()) {
        let points: Vec<[f64; 3]> = points
            .as_array()
            .filter(|a| (1..=2).contains(&a.len()))
            .and_then(|a| a.iter().map(|v| crate::params::vec3(v).filter(|q| q.is_finite()).map(|q| [q.x, q.y, q.z])).collect::<Option<Vec<_>>>())
            .ok_or_else(|| bad(cmd, "`hold_at` is one point on a round face (its diameter) or two, one on each of two opposite faces"))?;
        region.hold_at = points;
    } else if region.role == Some(Role::Hold) && bool_(p, "selected") == Some(true) {
        region.hold_at = placed_hold.clone();
    }
    let changed = !s.doc.scan_plans.contains_key(&scan) || plan != before;
    if changed {
        room(s, &scan, cmd)?;
        s.doc_mut().scan_plans.insert(scan.clone(), plan);
    }
    plan_reply(s, scan, changed)
}

/// The share of a scan, and of its model, that must be within the tolerance of the other: the
/// plan's target, else the default plan's. Scan Deviation's `passes` and Model vs Scan Check both ask it.
pub fn target_of(s: &Session, scan: &str) -> f64 {
    s.doc.scan_plans.get(scan).map_or_else(|| ScanPlan::default().target(), ScanPlan::target)
}

/// The verdict `scan.verdict` last gave, with the design it was read on: the agent chat shows it
/// as a card when a message's work read one (one card, no second reading of the scan).
#[derive(Debug)]
pub struct KeptVerdict {
    pub doc: std::sync::Arc<solidcraft_doc::Document>,
    pub reply: Value,
}

impl KeptVerdict {
    /// Whether it was read on the design as it is now: the same design, or an equal one (a
    /// command that ends leaves the design in a new copy even when nothing in it changed).
    pub fn current(&self, s: &Session) -> bool {
        std::sync::Arc::ptr_eq(&self.doc, &s.doc) || *self.doc == *s.doc
    }
}

/// The share of the scan on misplaced or missized faces of the model from which the verdict says
/// so (`face_off`): half a hundredth, above what noise at a face's edges reads.
const FACE_OFF_SHARE: f64 = 0.005;

/// The share of the scan in patches of detail from which the verdict says so (`detail_unbuilt`):
/// a fifth of a hundredth, a word or a mark on a hand-sized part.
const DETAIL_SHARE: f64 = 0.002;

pub(crate) fn verdict(s: &mut Session, p: &Value) -> Result<Value> {
    let reply = read_verdict(s, p)?;
    // A verdict read once at another tolerance is not the design's: the card keeps the scan's own.
    if crate::params::expr(p, "tolerance").is_none() {
        s.scan_verdict = Some(std::sync::Arc::new(KeptVerdict { doc: s.doc.clone(), reply: reply.clone() }));
    }
    Ok(reply)
}

/// Models named by the user's body, face or edge selection, apart from the scan itself.
pub fn selected_models(s: &Session, scan: &str) -> Vec<String> {
    let mut names: Vec<String> = s
        .selection
        .iter()
        .filter_map(|pick| match pick {
            crate::Sel::Body { name } | crate::Sel::Face { body: name, .. } | crate::Sel::Edge { body: name, .. } if name != scan => {
                Some(name.clone())
            }
            _ => None,
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

fn read_verdict(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.verdict";
    let scan = scan_of(s, p, cmd)?;
    let model = str_(p, "model").filter(|m| !m.trim().is_empty());
    let mut models = match p.get("models").filter(|v| !v.is_null()) {
        Some(_) if model.is_some() => return Err(bad(cmd, "give `model` or `models`, not both")),
        Some(list) => list
            .as_array()
            .and_then(|list| list.iter().map(|name| name.as_str().filter(|n| !n.trim().is_empty()).map(str::to_owned)).collect::<Option<Vec<_>>>())
            .filter(|list| !list.is_empty())
            .ok_or_else(|| bad(cmd, "`models` must name at least one model body"))?,
        None if model.is_none() => selected_models(s, &scan),
        None => Vec::new(),
    };
    models.sort_unstable();
    models.dedup();
    if models.iter().any(|name| *name == scan) {
        return Err(bad(cmd, "the scan cannot also be a model body"));
    }
    let multiple = models.len() > 1;
    let form_requested = bool_(p, "form") != Some(false);
    // Judged once at another tolerance when one is given; the scan's own stays as it is.
    let given = match crate::params::expr(p, "tolerance") {
        None => None,
        Some(e) => {
            let mm = s.doc.eval(&e, solidcraft_doc::expr::Kind::Length).map_err(|e| bad(cmd, format!("tolerance: {e}")))?;
            if !solidcraft_doc::scan_tolerance::valid(mm) {
                return Err(bad(cmd, "`tolerance` must be a length above 0"));
            }
            Some(mm)
        }
    };
    // Scan Deviation's reading, the map shown left as it was.
    let shown = s.scan_deviation.take();
    let judged = given.map_or_else(|| tolerance::resolved(s, &scan), tolerance::Resolved::given);
    let mut ask = json!({"scan": scan, "body": model, "form": form_requested});
    if let Some(mm) = given {
        ask["tolerance"] = json!(format!("{mm} mm"));
    }
    let read = super::deviation_for_verdict(s, &ask, &models);
    let measured = s.scan_deviation.take();
    s.scan_deviation = shown;
    let read = read.map_err(|e| bad(cmd, format!("{e}")))?;
    let num = |k: &str| read.get(k).and_then(Value::as_f64);
    let model = read.get("body").and_then(Value::as_str).unwrap_or_default().to_owned();
    let plan = s.doc.scan_plans.get(&scan).cloned();
    let target = plan.as_ref().map_or_else(|| ScanPlan::default().target(), ScanPlan::target);
    let places = read
        .get("regions")
        .and_then(Value::as_array)
        .map(|rs| {
            rs.iter()
                .filter_map(|r| {
                    let at = r.get("at").and_then(crate::params::vec3)?;
                    Some(Place {
                        at,
                        depth: r.get("deepest").and_then(Value::as_f64)?.abs(),
                        area: r.get("area").and_then(Value::as_f64)?,
                        extra: r.get("side").and_then(Value::as_str) == Some("below"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let failed: Vec<String> =
        s.doc.features.iter().filter(|f| s.model.result(f.id).is_some_and(|r| r.error.is_some())).map(|f| f.name.clone()).collect();
    let reading = Reading {
        target,
        planned: plan.is_some(),
        scan_within: within_kept(s, &scan, plan.as_ref(), measured.as_deref(), &read).unwrap_or_else(|| num("within_all").unwrap_or(0.0)),
        model_within: num("model_within").unwrap_or(0.0),
        model_unchecked: num("model_unchecked"),
        unseen: num("unseen"),
        // A region the user keeps as it is (don't touch) is not the model's to build.
        open_regions: plan
            .iter()
            .flat_map(|p| &p.regions)
            .filter(|r| r.state == RegionState::Open && r.role != Some(Role::Keep))
            .map(|r| r.name.clone())
            .collect(),
        failed,
        rolled_back: crate::cmd::file::rolled_back_note(s),
        places,
        // A feature's size as Deviation reads it: a square this many of the scan's triangles' edges wide.
        feature_area: super::shown_mesh(s, &scan)
            .map(|m| {
                (super::FEATURE_EDGES * solidcraft_scan::remesh::typical_edge(&solidcraft_scan::Scan::new(&m.positions, &m.triangles))).det_powi(2)
            })
            .filter(|a| a.is_finite())
            .unwrap_or(0.0),
        // A region the plan skips or infers holds the places within its reach: a tenth of the scan's size.
        accounted: {
            let reach = super::shown_mesh(s, &scan).map(|m| 0.1 * solidcraft_scan::Scan::new(&m.positions, &m.triangles).extent()).unwrap_or(0.0);
            plan.iter()
                .flat_map(|p| &p.regions)
                .filter(|r| matches!(r.state, RegionState::Skipped { .. } | RegionState::Inferred { .. }))
                .map(|r| (cad_values::Vec3::new(r.at[0], r.at[1], r.at[2]), reach))
                .collect()
        },
        tolerance: judged.mm,
        size: super::shown_mesh(s, &scan).map(|m| solidcraft_scan::Scan::new(&m.positions, &m.triangles).extent()).unwrap_or(0.0),
    };
    let mut v = judge(&reading);
    if multiple && form_requested {
        v.issues.push(solidcraft_scan::verdict::Issue {
            code: "multi_body_form",
            detail: "These bodies were measured together. Face-by-face form analysis is available for one body at a time.".into(),
        });
    }
    // Sizes the user holds: measured on the model's exact faces where each is.
    if let Some(plan) = plan.as_ref() {
        for issue in held_sizes(s, plan, &model, &models)? {
            v.met = false;
            v.issues.push(issue);
        }
    }
    // Regions whose extent was kept of the scan before its triangles changed: said, and judged
    // with the rest (an ignored one is not left out).
    if let Some(plan) = plan.as_ref() {
        v.issues.extend(stale_regions(s, &scan, plan));
    }
    // The part's own deviation, told apart from the model's faults (`form.part_deviation`): the
    // two shares again with it set aside. Where the plain shares fall short only by the scan and
    // the model being off each other, and the shares with the deviation aside meet the target,
    // the verdict is met with the deviation listed; nothing of the model changes.
    let read_form: Option<crate::schema::scan::ScanForm> = read.get("form").cloned().and_then(|f| serde_json::from_value(f).ok());
    let aside = read_form.as_ref().filter(|f| !f.part_deviation.is_empty()).and_then(|f| {
        let model_side = f.model.as_ref()?;
        Some((
            (reading.scan_within + f.within_aside? - f.within).clamp(0.0, 1.0),
            (reading.model_within + model_side.within_aside? - model_side.within).clamp(0.0, 1.0),
            f,
        ))
    });
    let (scan_within_aside, model_within_aside) = aside.map_or((None, None), |(a, b, _)| (Some(a), Some(b)));
    if let Some((scan_aside, model_aside, f)) = aside {
        let turned: f64 = f.part_deviation.iter().map(|d| d.area).sum();
        let (least, most) = f.part_deviation.iter().fold((f64::INFINITY, 0.0f64), |(l, m), d| (l.min(d.degrees), m.max(d.degrees)));
        let said = format!(
            "the part stands turned from the model on {} face(s) turning as one ({:.0} mm² of the scan, {:.2}° to {:.2}°, each surely read and parallel in the model to another of its faces): with that set aside {:.1} % of the scan and {:.1} % of the model are within the tolerance ({:.1} % and {:.1} % as built); the model keeps the design's intent",
            f.part_deviation.len(),
            turned,
            least,
            most,
            100.0 * scan_aside,
            100.0 * model_aside,
            100.0 * reading.scan_within,
            100.0 * reading.model_within
        );
        let only_apart = v.issues.iter().all(|i| matches!(i.code, "out_of_tolerance" | "not_on_the_scan" | "no_plan" | "unseen" | "unchecked"));
        if !v.met && only_apart && scan_aside >= target && model_aside >= target {
            v.met = true;
            v.issues.retain(|i| !matches!(i.code, "out_of_tolerance" | "not_on_the_scan"));
        }
        v.issues.push(solidcraft_scan::verdict::Issue { code: "part_deviation", detail: said });
    }
    // Faces of the model its mesh lies off: said, the verdict as measured.
    if let Some(off) = read.get("model_mesh_off") {
        let n = |k: &str| off.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        v.issues.push(solidcraft_scan::verdict::Issue {
            code: "model_mesh_off",
            detail: format!(
                "{} of the model's faces could not be meshed closely: some of their triangles lie up to {:.2} mm off them, and distances read there are that far out (those faces are {:.1} % of the model's surface)",
                n("faces"),
                n("worst"),
                100.0 * n("share")
            ),
        });
    }
    // Why the scan is off: a face of the model misplaced or missized is said, the verdict as judged.
    let form: Option<crate::schema::scan::ScanForm> = read.get("form").cloned().and_then(|f| serde_json::from_value(f).ok());
    if let Some(detail) = form.as_ref().filter(|f| f.model_off >= FACE_OFF_SHARE).and_then(super::form::said) {
        v.issues.push(solidcraft_scan::verdict::Issue { code: "face_off", detail });
    }
    // Lettering and marks the model lacks are said apart, and judged with the rest.
    if let Some(detail) = form.as_ref().filter(|f| f.detail >= DETAIL_SHARE).and_then(super::form::detail_said) {
        v.issues.push(solidcraft_scan::verdict::Issue { code: "detail_unbuilt", detail });
    }
    let mut next = Vec::new();
    for issue in &v.issues {
        let step = match issue.code {
            "out_of_tolerance" => {
                let params = if multiple { json!({"body": scan, "models": models}) } else { json!({"body": scan}) };
                Some(("scan.reconstruct_rest", "read and build what the model does not hold yet", params))
            }
            "face_off" => Some((
                "parameters.list",
                "set the size or place of the feature that makes that face to what the scan has (`form.faces`), then read the verdict again",
                json!({"filter": "feature"}),
            )),
            "detail_unbuilt" => Some((
                "solid.emboss",
                "build the lettering or mark on that face (`form.details` says where), or mark its region ignored with the reason; it is judged until then",
                json!({}),
            )),
            "hold_off" | "hold_unmeasured" => Some((
                "parameters.list",
                "set the size the region holds on the feature that makes it (parameters.change, or timeline.edit), then read the verdict again",
                json!({"filter": "feature"}),
            )),
            "feature_off" if !multiple => Some((
                "scan.deviation",
                "see the places a feature wide beyond the tolerance (`regions`), and model them or mark their region skipped or inferred",
                json!({"scan": scan, "body": model}),
            )),
            "not_on_the_scan" if !multiple => Some((
                "scan.deviation",
                "see where the model has material the scan does not (`regions` of side below)",
                json!({"scan": scan, "body": model}),
            )),
            "region_open" => {
                Some(("scan.plan_region", "build each open region, or mark it skipped or inferred with a reason", json!({"body": scan})))
            }
            "rolled_back" => Some(("timeline.rollback", "build the features after the history marker", json!({"position": "end"}))),
            "no_plan" => Some(("scan.plan", "say how the part was made, so the target is the part's", json!({"body": scan}))),
            "coarse_tolerance" => Some((
                "scan.tolerance",
                "set the tolerance to the scanner's accuracy (a few times the scan's noise), then build and read the verdict again",
                json!({"body": scan}),
            )),
            _ => None,
        };
        if let Some((command, why, params)) = step
            && next.len() < 3
        {
            next.push(ScanVerdictStep { command: command.into(), why: why.into(), params });
        }
    }
    to_value(ScanVerdictResult {
        verdict: if v.met { "met" } else { "not_done" }.into(),
        planned: reading.planned,
        target,
        tolerance: judged.mm,
        tolerance_source: judged.source.name().into(),
        scan_tolerance: given.map(|_| tolerance::resolved(s, &scan).mm),
        scan_within: reading.scan_within,
        model_within: reading.model_within,
        model_unchecked: reading.model_unchecked,
        scan_within_aside,
        model_within_aside,
        form,
        issues: v.issues.into_iter().map(|i| ScanVerdictIssue { code: i.code.into(), detail: i.detail }).collect(),
        places: v
            .places
            .into_iter()
            .map(|q| ScanVerdictPlace {
                at: [q.at.x, q.at.y, q.at.z],
                depth: q.depth,
                area: q.area,
                kind: if q.extra { "extra" } else { "missing" }.into(),
            })
            .collect(),
        next,
        scan,
        model,
        models: if multiple { models } else { Vec::new() },
        param_warnings: Vec::new(),
    })
}

/// The scan's size at the points `p` gives (`between`, two points on two parallel faces, or `diameter`, a point on a round
/// face), in mm, and which it was. `what` names `p` in a refusal ("`check`: " for the second size).
fn measure_span(s: &mut Session, scan: &str, p: &Value, cmd: &str, what: &str) -> Result<(&'static str, f64)> {
    let fit = |s: &mut Session, id: &str, at: &Value| -> Result<Value> {
        super::super::find_command(id)
            .ok_or_else(|| EngineError::UnknownCommand(id.into()))?
            .run_nested(s, &json!({"body": scan, "point": at, "keep": false}))
    };
    let vec = |v: &Value| -> Option<[f64; 3]> {
        let a = v.as_array()?;
        Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
    };
    let (kind, measured) = match (p.get("between").filter(|v| !v.is_null()), p.get("diameter").filter(|v| !v.is_null())) {
        (Some(Value::Array(points)), None) if points.len() == 2 => {
            let (a, b) = (fit(s, "scan.fit_plane", &points[0])?, fit(s, "scan.fit_plane", &points[1])?);
            let plane = |r: &Value| Some((vec(r.pointer("/plane/point")?)?, vec(r.pointer("/plane/normal")?)?));
            let (Some((pa, na)), Some((pb, nb))) = (plane(&a), plane(&b)) else {
                return Err(bad(cmd, format!("{what}no face was fitted at one of the points")));
            };
            let dot = na[0] * nb[0] + na[1] * nb[1] + na[2] * nb[2];
            if dot.abs() < 2.0_f64.to_radians().det_cos() {
                return Err(bad(
                    cmd,
                    format!(
                        "{what}the two faces are {:.1}° from parallel: pick two faces that face apart, the size is between them",
                        dot.abs().clamp(-1.0, 1.0).det_acos().to_degrees()
                    ),
                ));
            }
            let d = (0..3).map(|k| (pb[k] - pa[k]) * na[k]).sum::<f64>().abs();
            ("between", d)
        }
        (None, Some(at)) => {
            let c = fit(s, "scan.fit_cylinder", at)?;
            (
                "diameter",
                c.pointer("/cylinder/diameter")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| bad(cmd, format!("{what}no round face was fitted at the point")))?,
            )
        }
        _ => {
            return Err(bad(
                cmd,
                format!("{what}give `between` (two points, on two parallel faces) or `diameter` (a point on a round face), not both"),
            ));
        }
    };
    if !(measured.is_finite() && measured > 1e-6) {
        return Err(bad(cmd, format!("{what}the size on the scan there is 0: the points are on the same face")));
    }
    Ok((kind, measured))
}

/// Known Size (`scan.known_size`): the scan's size at the points given against the size the user
/// measured, and with `apply` the scan scaled to agree. A calliper reading is the cheapest truth
/// there is: one fixes a scanner's scale and names the design value a tolerance snap cannot. A
/// second size (`check`) tests the scale the first gives, and lets a scan with no true scale (a
/// phone's) be scaled by far more than a scanner's error: it is refused where they disagree.
pub(crate) fn known_size(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.known_size";
    let scan = scan_of(s, p, cmd)?;
    let positive = |v: Option<&Value>, what: &str| -> Result<f64> {
        v.and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0)
            .ok_or_else(|| bad(cmd, format!("{what} is the size measured on the part, in mm, above 0")))
    };
    let value = positive(p.get("value"), "`value`")?;
    let within = match p.get("check_within").filter(|v| !v.is_null()) {
        Some(v) => v
            .as_f64()
            .filter(|w| *w > 0.0 && *w <= CHECK_WITHIN_MOST)
            .ok_or_else(|| bad(cmd, format!("`check_within` is a share above 0 and at most {CHECK_WITHIN_MOST}")))?,
        None => CHECK_WITHIN,
    };
    let (kind, measured) = measure_span(s, &scan, p, cmd, "")?;
    let factor = value / measured;
    let off = measured / value - 1.0;
    // The second size, read on the scan as it is: what the first's scale would make it, against what was measured.
    let check = match p.get("check").filter(|v| !v.is_null()) {
        Some(c) => {
            let given = positive(c.get("value"), "`check.value`")?;
            let (check_kind, check_measured) = measure_span(s, &scan, c, cmd, "`check`: ")?;
            let predicted = check_measured * factor;
            let check_off = predicted / given - 1.0;
            Some(ScanKnownSizeCheck {
                kind: check_kind.into(),
                measured: check_measured,
                value: given,
                predicted,
                off: check_off,
                agrees: check_off.abs() <= within,
            })
        }
        None => None,
    };
    let apply = bool_(p, "apply") == Some(true);
    let note = if apply {
        if let Some(c) = check.as_ref().filter(|c| !c.agrees) {
            return Err(bad(
                cmd,
                format!(
                    "the second size does not agree: scaled by {factor:.5} from the first, the scan would measure {:.3} mm there, {:.1} % off the {} mm given (more than {:.1} % allowed): a wrong pick or reading, or a scan whose scale is not the same everywhere; nothing was scaled",
                    c.predicted,
                    c.off.abs() * 100.0,
                    c.value,
                    within * 100.0
                ),
            ));
        }
        let allowed =
            if check.is_some() { (1.0 / MOST_CHECKED_SCALE..=MOST_CHECKED_SCALE).contains(&factor) } else { (factor - 1.0).abs() <= MOST_SCALE };
        if !allowed {
            return Err(bad(
                cmd,
                format!(
                    "the scan measures {measured:.3} mm there, {:.1} % off the {value} mm given: more than a scanner's scale error{}; check the points, or the scan's unit (mesh.units)",
                    off.abs() * 100.0,
                    if check.is_some() {
                        format!(" (and beyond a factor of {MOST_CHECKED_SCALE})")
                    } else {
                        "; to scale by more, give `check`, a second size measured on the part, which the scaled scan must agree with".to_owned()
                    }
                ),
            ));
        }
        let mesh = super::shown_mesh(s, &scan).ok_or_else(|| bad(cmd, format!("`{scan}` is not a scan")))?;
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for q in mesh.positions.iter() {
            for (k, v) in [q.x, q.y, q.z].into_iter().enumerate() {
                lo[k] = lo[k].min(v);
                hi[k] = hi[k].max(v);
            }
        }
        let middle: Vec<f64> = (0..3).map(|k| 0.5 * (lo[k] + hi[k])).collect();
        super::super::find_command("solid.scale")
            .ok_or_else(|| EngineError::UnknownCommand("solid.scale".into()))?
            .run_nested(s, &json!({"bodies": [scan], "factor": factor, "origin": middle}))
            .map_err(|e| bad(cmd, format!("the scan could not be scaled: {e}")))?;
        format!("the scan was scaled by {factor:.5} about its middle; read it again (scan.find_all, scan.to_cad) before building on it")
    } else if let Some(c) = &check {
        let word = if c.agrees { "agrees" } else { "does not agree" };
        format!(
            "scaled by {factor:.5} (the scan is {:.2} % {} here) the second size {word}: it would measure {:.3} mm against {} mm ({:+.2} %, {:.1} % allowed); `\"apply\": true` scales the scan{}",
            off.abs() * 100.0,
            if off > 0.0 { "large" } else { "small" },
            c.predicted,
            c.value,
            c.off * 100.0,
            within * 100.0,
            if c.agrees { "" } else { " only where they agree" }
        )
    } else if off.abs() <= 0.001 {
        format!("the scan agrees with the size measured ({:.2} %)", off * 100.0)
    } else {
        format!(
            "the scan is {:.2} % {} here; `\"apply\": true` scales it to agree (only within {:.0} %; give `check`, a second size measured on the part, to scale by more)",
            off.abs() * 100.0,
            if off > 0.0 { "large" } else { "small" },
            MOST_SCALE * 100.0
        )
    };
    to_value(ScanKnownSizeResult { scan, kind: kind.into(), measured, value, factor, off, applied: apply, check, note, param_warnings: Vec::new() })
}

/// Whether `kept` is the extent of a part of `scan` as it is now: kept of that scan when it had
/// the triangles it has.
fn fits(s: &Session, kept: &solidcraft_doc::scan_selection::ScanSelection, scan: &str) -> bool {
    kept.body == scan && s.model.state().body(scan).and_then(|b| b.body.triangle_mesh()).is_some_and(|(_, t)| t.len() == kept.of())
}

/// An issue for each region of `plan` whose extent (a kept selection) no longer fits `scan`: it
/// was kept before the scan's triangles changed and could not follow them
/// (`scan::select::carry_kept`), or the kept selection is gone.
fn stale_regions(s: &Session, scan: &str, plan: &ScanPlan) -> Vec<solidcraft_scan::verdict::Issue> {
    plan.regions
        .iter()
        .filter_map(|r| {
            let name = r.selection.as_deref()?;
            let kept = s.doc.scan_selections.iter().find(|k| k.name == name && k.body == scan);
            if kept.is_some_and(|k| fits(s, k, scan)) {
                return None;
            }
            let what = match r.role {
                Some(Role::Ignore) => "it is judged with the rest of the scan, not left out",
                Some(Role::Keep) => "what may not be touched there is no longer known",
                _ => "where it is on the scan is no longer known",
            };
            Some(solidcraft_scan::verdict::Issue {
                code: "region_stale",
                detail: match kept {
                    Some(_) => {
                        format!("region `{}` no longer fits the scan (its triangles changed since it was marked), so {what}: mark it again", r.name)
                    }
                    None => format!("region `{}` has lost its kept selection `{name}`, so {what}: mark it again", r.name),
                },
            })
        })
        .collect()
}

/// The share of the scan within the tolerance of the model, the regions the user marked to ignore
/// left out (worn, damaged, a fixture: not what the model is to hold); `None` when the plan
/// ignores no region with an extent, or the reading can't be had.
fn within_kept(s: &Session, scan: &str, plan: Option<&ScanPlan>, map: Option<&super::DeviationMap>, read: &Value) -> Option<f64> {
    let mesh = super::shown_mesh(s, scan)?;
    let mut ignored = vec![false; mesh.triangles.len()];
    let mut any = false;
    for name in plan?.regions.iter().filter(|r| r.role == Some(Role::Ignore)).filter_map(|r| r.selection.as_deref()) {
        let Some(kept) = s.doc.scan_selections.iter().find(|k| k.name == name && k.body == scan && k.triangles as usize == mesh.triangles.len())
        else {
            continue;
        };
        for (t, on) in kept.flags().into_iter().enumerate() {
            if on && let Some(flag) = ignored.get_mut(t) {
                *flag = true;
                any = true;
            }
        }
    }
    if !any {
        return None;
    }
    let map = map?;
    let tolerance = read.get("tolerance").and_then(Value::as_f64)?;
    let far = read.get("far").and_then(Value::as_f64)?;
    let kept: Vec<[u32; 3]> = mesh.triangles.iter().zip(&ignored).filter(|(_, off)| !**off).map(|(t, _)| *t).collect();
    Some(solidcraft_scan::deviation::shares(&mesh.positions, &kept, &map.values, tolerance, far).within_all)
}

/// Commands that rewrite a scan's mesh (or scale or move it): an agent may not run them on a scan
/// whose plan keeps a region as it is, unless they work only on a selection away from it.
const REWRITES_SCAN: &[&str] = &[
    "mesh.units",
    "scan.clean_up",
    "scan.delete_selection",
    "scan.denoise",
    "scan.fill_holes",
    "scan.known_size",
    "scan.reduce",
    "scan.remesh",
    "scan.remove_and_fill",
    "scan.remove_floating",
    "scan.remove_markers",
    "scan.repair",
    "scan.tidy_rim",
    "solid.scale",
];

/// Why an agent may not run `command` with `params`: it would change what the user marked
/// "don't touch" (a plan region with role keep): the scan under such a region (a command that
/// rewrites the scan, unless it works only on a selection apart from every kept region), or the
/// feature that built it (edited, deleted or suppressed). `None` when it may. The agent chat's
/// gate asks this of every request the agent sends, so the boundary is the app's, not the agent's.
pub fn kept_from_agent(s: &Session, command: &str, params: &Value) -> Option<String> {
    let kept: Vec<(&String, &Region)> = s
        .doc
        .scan_plans
        .iter()
        .flat_map(|(scan, plan)| plan.regions.iter().map(move |r| (scan, r)))
        .filter(|(_, r)| r.role == Some(Role::Keep))
        .collect();
    if kept.is_empty() {
        return None;
    }
    // A feature a kept region was built by: not edited, deleted or suppressed.
    if command.starts_with("timeline.") || command.starts_with("feature.") {
        let named: Vec<String> = ["feature", "features", "id", "ids", "name"]
            .iter()
            .filter_map(|k| params.get(*k))
            .flat_map(|v| match v {
                Value::Array(a) => a.clone(),
                v => vec![v.clone()],
            })
            .filter_map(|v| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|n| n.to_string())))
            .collect();
        for (scan, r) in &kept {
            if let RegionState::Built { feature } = &r.state {
                let id = s.doc.find_feature(feature).map(|f| f.id.to_string());
                if named.iter().any(|n| n == feature || Some(n) == id.as_ref()) {
                    return Some(format!(
                        "the user marked region `{}` of `{scan}` don't touch: `{feature}`, which built it, may not be changed; ask the user first",
                        r.name
                    ));
                }
            }
        }
        return None;
    }
    if !REWRITES_SCAN.contains(&command) {
        return None;
    }
    // Which scans the command changes: `bodies` (Scale), else the one it names or defaults to.
    let scans: Vec<String> = match params.get("bodies").and_then(Value::as_array) {
        Some(list) => list.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        None => scan_of(s, params, command).ok().into_iter().collect(),
    };
    // Known Size changes the scan only when applied.
    if command == "scan.known_size" && bool_(params, "apply") != Some(true) {
        return None;
    }
    for scan in scans {
        let regions: Vec<&Region> = kept.iter().filter(|(k, _)| **k == scan).map(|(_, r)| *r).collect();
        if regions.is_empty() {
            continue;
        }
        // On a selection apart from every kept region's extent: the kept part is not touched.
        if bool_(params, "selected") == Some(true)
            && let Some(picked) = s.scan_selection.as_ref().filter(|k| k.scan == scan && k.count > 0 && k.current(s))
        {
            let overlaps = regions.iter().any(|r| {
                // A kept region with no extent, or one kept of the scan before its triangles
                // were numbered anew: its place alone is known, so nothing is assumed apart.
                let Some(extent) = r
                    .selection
                    .as_deref()
                    .and_then(|n| s.doc.scan_selections.iter().find(|k| k.name == n && k.body == scan))
                    .filter(|k| k.of() == picked.selected.len())
                else {
                    return true;
                };
                extent.flags().iter().zip(picked.selected.iter()).any(|(a, b)| *a && *b)
            });
            if !overlaps {
                continue;
            }
        }
        let names: Vec<&str> = regions.iter().map(|r| r.name.as_str()).collect();
        return Some(format!(
            "the user marked {} of `{scan}` don't touch: `{command}` would change the scan there; work on a selection apart from it, or ask the user first",
            names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")
        ));
    }
    None
}

/// [`kept_from_agent`] of a control request: one command (`engine.execute`) or each step of a
/// batch (`engine.batch`), the first refused; command ids as the registry spells them.
pub fn kept_from_agent_request(s: &Session, method: &str, params: &Value) -> Option<String> {
    let step = |v: &Value| v.get("command").or_else(|| v.get("id")).and_then(Value::as_str).map(str::to_owned);
    let check = |id: String, p: &Value| {
        let id = crate::find_command(&id).map_or(id, |c| c.id.to_owned());
        kept_from_agent(s, &id, p)
    };
    match method {
        "engine.execute" | "command" => check(step(params)?, params.get("params").unwrap_or(&Value::Null)),
        "engine.batch" | "engine.script" => params
            .as_array()
            .or_else(|| params.get("commands").and_then(Value::as_array))?
            .iter()
            .take(10_000)
            .find_map(|v| check(step(v)?, v.get("params").unwrap_or(&Value::Null))),
        _ => None,
    }
}

/// Where a held size is on the part of `scan` selected now, from the shapes Find All reads there
/// (it reads the scan first when it has not): a round face (a cylinder, most of the selection) is
/// its diameter, one point; two opposite planes, one point on each. Empty when neither is plain.
fn hold_place(s: &mut Session, scan: &str) -> Result<Vec<[f64; 3]>> {
    let current = |s: &Session| s.scan_shapes.as_ref().is_some_and(|k| k.scan == scan && k.current(s));
    if !current(s) {
        // Read, not shown: the person asked to hold a size, not to see the scan coloured by its
        // shapes (which would hide the regions' own colours).
        let find_all = super::super::find_command("scan.find_all").ok_or_else(|| EngineError::UnknownCommand("scan.find_all".into()))?;
        find_all.run_nested(s, &json!({"body": scan}))?;
        find_all.run_nested(s, &json!({"body": scan, "show": false}))?;
    }
    let (Some(found), Some(picked), Some(mesh)) = (
        s.scan_shapes.clone().filter(|k| k.scan == scan),
        s.scan_selection.clone().filter(|k| k.scan == scan && k.count > 0),
        super::shown_mesh(s, scan),
    ) else {
        return Ok(Vec::new());
    };
    // The selected triangles by Find All region: (region, their area, their middles weighed by
    // area). By area, not by count: a face meshed coarser than its neighbour is no less of the part.
    let mut groups: std::collections::BTreeMap<u32, (f64, cad_values::Vec3)> = std::collections::BTreeMap::new();
    for (t, _) in picked.selected.iter().enumerate().filter(|(_, on)| **on) {
        let (Some(&r), Some(&[a, b, c])) = (found.regions.get(t), mesh.triangles.get(t)) else { continue };
        let q = |i: u32| mesh.positions.get(i as usize).copied();
        let (Some(a), Some(b), Some(c)) = (q(a), q(b), q(c)) else { continue };
        let area = 0.5 * (b - a).cross(c - a).len();
        let entry = groups.entry(r).or_insert((0.0, cad_values::Vec3::ZERO));
        entry.0 += area;
        entry.1 += (a + b + c) / 3.0 * area;
    }
    let mut groups: Vec<(u32, f64, cad_values::Vec3)> =
        groups.into_iter().filter(|(_, (area, _))| *area > 0.0).map(|(r, (area, sum))| (r, area, sum / area)).collect();
    groups.sort_by(|a, b| b.1.total_cmp(&a.1));
    let total: f64 = groups.iter().map(|g| g.1).sum();
    let shape = |r: u32| found.outcome.segments.get(r as usize).and_then(|seg| seg.shape);
    let at = |v: cad_values::Vec3| [v.x, v.y, v.z];
    if let Some(&(r, area, middle)) = groups.first()
        && matches!(shape(r), Some(solidcraft_scan::fit::Shape::Cylinder { .. }))
        && area * 2.0 >= total
    {
        // The point on the scan in the group nearest its middle: the middle of a bore is off it.
        let on = picked
            .selected
            .iter()
            .enumerate()
            .filter(|(t, on)| **on && found.regions.get(*t) == Some(&r))
            .filter_map(|(t, _)| mesh.triangles.get(t).and_then(|tri| mesh.positions.get(tri[0] as usize)).copied())
            .min_by(|a, b| (*a - middle).len().total_cmp(&(*b - middle).len()));
        return Ok(on.map(|q| vec![at(q)]).unwrap_or_default());
    }
    // Two planes facing apart, each a share of the selection.
    let planes: Vec<(cad_values::Vec3, cad_values::Vec3)> = groups
        .iter()
        .filter(|g| g.1 * 5.0 >= total)
        .filter_map(|g| match shape(g.0) {
            Some(solidcraft_scan::fit::Shape::Plane { normal, .. }) => Some((normal, g.2)),
            _ => None,
        })
        .collect();
    for (i, (na, a)) in planes.iter().enumerate() {
        for (nb, b) in planes.iter().skip(i + 1) {
            if na.dot(*nb) < -(5.0_f64.to_radians().det_cos()) {
                return Ok(vec![at(*a), at(*b)]);
            }
        }
    }
    Ok(Vec::new())
}

/// The sizes a plan's regions hold, each measured on `model`'s exact faces where it is (the
/// face nearest each point, solved): an issue for each the model does not hold within a hundredth
/// of a millimetre, or where no face of the right kind is near.
fn held_sizes(s: &Session, plan: &ScanPlan, model: &str, models: &[String]) -> Result<Vec<solidcraft_scan::verdict::Issue>> {
    let multiple = models.len() > 1;
    let state = if multiple { s.world_state()? } else { s.model.state() };
    let bodies: Vec<_> = if multiple { models.iter().filter_map(|name| state.body(name)).collect() } else { state.body(model).into_iter().collect() };
    let reach = 5.0;
    let face = |q: [f64; 3]| {
        let p = cad_values::Vec3::new(q[0], q[1], q[2]);
        let (_, body, f) =
            bodies.iter().filter_map(|body| body.body.nearest_face_within(p, reach).map(|(d, f)| (d, body, f))).min_by(|a, b| a.0.total_cmp(&b.0))?;
        solidcraft_kernel::face_surface(&body.body, f)
    };
    let mut issues = Vec::new();
    for r in plan.regions.iter().filter(|r| r.role == Some(Role::Hold)) {
        let Some(want) = r.hold else { continue };
        let measured = match r.hold_at.as_slice() {
            [] => continue,
            [q] => match face(*q) {
                Some(solidcraft_kernel::FaceSurface::Cylinder { radius, .. }) => Some(2.0 * radius),
                _ => None,
            },
            [a, b, ..] => match (face(*a), face(*b)) {
                (
                    Some(solidcraft_kernel::FaceSurface::Plane { normal: na, point: pa }),
                    Some(solidcraft_kernel::FaceSurface::Plane { normal: nb, point: pb }),
                ) if cad_values::Vec3::from(na).dot(cad_values::Vec3::from(nb)) < -(2.0_f64.to_radians().det_cos()) => {
                    Some((pb - pa).dot(cad_values::Vec3::from(na)).abs())
                }
                _ => None,
            },
        };
        match measured {
            Some(m) if (m - want).abs() <= HOLD_WITHIN => {}
            Some(m) => issues.push(solidcraft_scan::verdict::Issue {
                code: "hold_off",
                detail: format!("`{}` holds {want} mm; the model has {m:.3} mm there", r.name),
            }),
            None => issues.push(solidcraft_scan::verdict::Issue {
                code: "hold_unmeasured",
                detail: format!(
                    "`{}` holds {want} mm, but the model has no {} near it to measure",
                    r.name,
                    if r.hold_at.len() == 1 { "round face" } else { "two opposite faces" }
                ),
            }),
        }
    }
    Ok(issues)
}

/// How close a held size must be on the model, mm: it is a design value, not a scan's reading.
const HOLD_WITHIN: f64 = 0.01;
