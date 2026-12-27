//! Cleaning a scan as a step of the timeline: a Scan Clean feature keeps one clean tool's settings
//! (Remove Floating Pieces, Fill Holes, Reduce Mesh, Repair Mesh, Denoise, Remesh, Remove Markers,
//! Remove and Fill, Tidy Rim, Complete by Mirroring, and Split Mesh on a scan already cleaned),
//! never the
//! triangles it makes. The scan itself is kept once, in the Mesh Import that brought it in; each
//! step reads the scan as the steps before it left it and makes it again, so the cleaned scan is
//! worked out when the design opens and again from a step that is edited, suppressed or deleted.
//!
//! A step whose tool finds nothing to do on the scan it now meets (no piece floats any more after
//! an earlier step changed) leaves the scan as it is with a warning, rather than failing.
//!
//! The command that adds a step has already worked out what the step makes, to say what it did:
//! [`clean`] keeps that last result, so the evaluation that follows takes it instead of working it
//! out a second time (a Denoise of ten million triangles takes half a minute).

use std::sync::{Arc, Mutex, Weak};

use cad_values::Vec3;
use serde::{Deserialize, Serialize};
use solidcraft_geom::Vec3Geom as _;
use solidcraft_kernel::Body;
use solidcraft_scan::Scan;

use crate::BodyName;

/// The most other scans a Remesh step fuses in.
pub const MAX_WITH: usize = 64;
/// The default share of the largest piece below which a piece floats.
pub const FLOATING_SHARE: f64 = 0.02;
/// The default largest hole Fill Holes closes, in edges round it.
pub const MAX_EDGES: u32 = 300;

/// One clean tool and its settings, as the step keeps them (lengths in mm).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, solidcraft_derive::Walk)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CleanStep {
    /// Remove Floating Pieces: pieces with fewer triangles than `below` of the largest one's,
    /// but always the pieces under the points `keep` stay and those under `remove` go (clicked).
    RemoveFloating {
        below: f64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keep: Vec<[f64; 3]>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        remove: Vec<[f64; 3]>,
    },
    /// Fill Holes: every hole of at most `max_edges` edges, shaped to the surface when `fair`; or,
    /// when `at` has points, exactly the rings nearest them (a rim among them, capped), whatever
    /// their size.
    FillHoles {
        max_edges: u32,
        fair: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        at: Vec<[f64; 3]>,
    },
    /// Reduce Mesh: to a share of the triangles, a count, or as far as an error allows; within
    /// `area` only when it has one (the share then of the area's triangles). With `within` (mm),
    /// the surface stays that near the scan as the step met it, measured as a distance both ways,
    /// and a share or count is then the fewest it may go down to (neither: as far as it can).
    Reduce {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        within: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ratio: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        triangles: Option<u64>,
        #[serde(default)]
        max_error: f64,
        keep_rim: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area: Option<StepArea>,
    },
    /// Repair Mesh: copied triangles, edges of three or more faces, slivers and, when
    /// `crossings`, faces passing through others.
    Repair { crossings: bool },
    /// Tidy Rim: triangles hanging on the scan's open edges by a side or a corner taken off
    /// (`ears`), `rows` rows of triangles taken off the rim, and the rim evened out with no point
    /// ending farther than `even` (mm; 0: not evened) from the scan as the step met it; the edges
    /// of holes too with `holes`, else each piece's outer rim only.
    TidyRim {
        ears: bool,
        #[serde(default)]
        rows: u32,
        #[serde(default)]
        even: f64,
        #[serde(default)]
        holes: bool,
    },
    /// Denoise: `strength` passes, or as many as the scan's own noise suggests; within `area`
    /// only when it has one.
    Denoise {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        strength: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area: Option<StepArea>,
    },
    /// Remove Markers: the reference spheres of `radius` at `centres` (found when the step was
    /// made) taken off, and the holes they leave closed, shaped to the surface when `fair`.
    RemoveMarkers { radius: f64, centres: Vec<[f64; 3]>, fair: bool },
    /// Remove and Fill: the triangles of `area` taken off (a stamp, a boss, a sticker) and the holes
    /// that leaves closed, shaped to the surface round them when `fair`; holes the scan had
    /// already stay open.
    RemoveAndFill { area: StepArea, fair: bool },
    /// Remesh: on a grid of `cell` (the scan's typical edge when none), fusing in the scans
    /// `with`; `sharp` keeps edges and corners sharp. Within `area` only when it has one: its
    /// triangles made again as even triangles of about `cell` on the scan as it was, everything
    /// outside it kept (no scans fused in). With `offset` (a length expression, which may name
    /// parameters: the step follows them), the surface made that far off the scan (positive the
    /// way its faces point; not with an area, not sharp). With `shell` (a length expression too),
    /// a hollow part that thick: that surface and, inside it, the one `shell` farther in, facing
    /// into the hollow, joined along the scan's open rims, so it is closed and can be printed.
    Remesh {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cell: Option<f64>,
        sharp: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[walk(length = "Offset")]
        offset: Option<crate::Expr>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[walk(length = "Shell")]
        shell: Option<crate::Expr>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        with: Vec<BodyName>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area: Option<StepArea>,
        /// The result as a body of its own with this name, the scan left as it is (an offset or
        /// a shell is a new part, not the scan cleaned). None: the scan is made again, as before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        into: Option<BodyName>,
    },
    /// Split Mesh on a scan an earlier step has already changed: the scan cut by `cutter` (in the
    /// scan's own frame) and the side `keep` kept (1 the cutter's positive side, -1 the other);
    /// with `envelope` (mm, 0: one cut) the slab between two cuts half of it either side goes
    /// too, and with `facing` only triangles facing that way are cut. A scan no step has changed
    /// is still cut in its Insert Mesh, as before. With Both (`keep` 1), `other` is the scan made
    /// at the time of the other side, and `slab` the envelope's slab's, each an Insert Mesh of its
    /// own: the step made again (redefined) writes them again from its new cut.
    Split {
        cutter: SplitCutter,
        keep: i8,
        #[serde(default)]
        envelope: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        facing: Option<[f64; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        other: Option<BodyName>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slab: Option<BodyName>,
    },
    /// Complete by Mirroring: the scan reflected in the plane through `point` square to the unit
    /// `normal` (in the scan's own frame), and the reflected triangles that land where the scan
    /// has nothing (farther than `reach` mm from it; when none, as the tool works it out) added
    /// to the scan.
    MirrorFill {
        point: [f64; 3],
        normal: [f64; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reach: Option<f64>,
    },
}

/// What cuts a scan in a Split step, as plain numbers in the scan's own frame (mm).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, solidcraft_derive::Walk)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SplitCutter {
    /// The plane through `point` square to the unit `normal`; its front is where `normal` points.
    Plane { point: [f64; 3], normal: [f64; 3] },
    /// A 3D curve on the scan through `points` (closing back to the first when `closed`), carried
    /// straight through space as Split Mesh carries one: square to its own plane, turned to face
    /// `facing`, an open one carried on `reach` past its ends; with `ribbon`, the cut ends that far
    /// from the curve.
    Curve {
        points: Vec<[f64; 3]>,
        closed: bool,
        facing: [f64; 3],
        reach: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ribbon: Option<f64>,
    },
}

/// The most points a Split step's curve keeps.
pub const MAX_CURVE_POINTS: usize = 10_000;

impl SplitCutter {
    /// Numbers that are numbers: a plane's normal and a curve's facing about a unit long, a
    /// curve of 2 to [`MAX_CURVE_POINTS`] points, a reach and a ribbon above 0.
    fn ok(&self) -> bool {
        match self {
            SplitCutter::Plane { point, normal } => finite(point) && unit_ish(normal),
            SplitCutter::Curve { points, closed, facing, reach, ribbon } => {
                (if *closed { 3 } else { 2 }..=MAX_CURVE_POINTS).contains(&points.len())
                    && points_ok(points)
                    && unit_ish(facing)
                    && reach.is_finite()
                    && *reach > 0.0
                    && ribbon.is_none_or(|r| r.is_finite() && r > 0.0)
            }
        }
    }

    /// The command's parameters that cut with this cutter again.
    fn params(&self) -> serde_json::Value {
        use serde_json::json;
        match self {
            SplitCutter::Plane { point, normal } => json!({ "plane": { "origin": point, "normal": normal } }),
            SplitCutter::Curve { points, closed, ribbon, .. } => {
                let mut p = json!({ "curve": { "points": points, "closed": closed } });
                if let Some(r) = ribbon {
                    p["offset"] = json!(r);
                }
                p
            }
        }
    }

    /// The cutter itself, as Split Mesh builds it.
    fn build(&self) -> Result<solidcraft_scan::split::Cutter, Refused> {
        use solidcraft_scan::split::Cutter;
        match self {
            SplitCutter::Plane { point, normal } => {
                let normal = vec3(normal).normalized().ok_or_else(|| Refused::Failed("the cutting plane has no direction".into()))?;
                Ok(Cutter::shape(solidcraft_scan::fit::Shape::Plane { point: vec3(point), normal }))
            }
            SplitCutter::Curve { points, closed, facing, reach, ribbon } => {
                let points: Vec<Vec3> = points.iter().map(vec3).collect();
                let made = Cutter::curve(&points, *closed, vec3(facing), *reach).map_err(|e| Refused::Failed(e.to_string()))?;
                Ok(match ribbon {
                    Some(r) => {
                        let mut path = points.clone();
                        if *closed && let Some(&first) = points.first() {
                            path.push(first);
                        }
                        made.ribbon(&path, *r)
                    }
                    None => made,
                })
            }
        }
    }
}

fn vec3(a: &[f64; 3]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}

fn finite(a: &[f64; 3]) -> bool {
    a.iter().all(|x| x.is_finite())
}

/// A direction kept as a unit one, give or take: finite, and between half and twice a unit long.
fn unit_ish(a: &[f64; 3]) -> bool {
    finite(a) && (0.5..=2.0).contains(&vec3(a).len())
}

/// The part of the scan a step works on: triangles of the scan as the step meets it (the steps
/// before it make the same scan every time, so the numbers stand), as runs of consecutive ones,
/// `[first, how many]`, in order, as a kept selection keeps them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, solidcraft_derive::Walk)]
pub struct StepArea {
    /// How many triangles the scan had.
    pub triangles: u32,
    pub runs: Vec<[u32; 2]>,
}

/// The most runs an area keeps.
pub const MAX_AREA_RUNS: usize = 1_000_000;

impl StepArea {
    /// The area of the triangles `chosen` marks (one flag a triangle of the scan).
    pub fn of(chosen: &[bool]) -> StepArea {
        let mut runs: Vec<[u32; 2]> = Vec::new();
        for (t, on) in chosen.iter().enumerate() {
            if !on {
                continue;
            }
            match runs.last_mut() {
                Some([first, count]) if (*first + *count) as usize == t => *count += 1,
                _ => runs.push([t as u32, 1]),
            }
        }
        StepArea { triangles: chosen.len() as u32, runs }
    }

    /// One flag a triangle of the scan it was chosen on.
    pub fn flags(&self) -> Vec<bool> {
        let mut out = vec![false; self.triangles as usize];
        for [first, count] in &self.runs {
            let (a, b) = (*first as usize, (*first as usize).saturating_add(*count as usize).min(out.len()));
            if let Some(span) = out.get_mut(a.min(b)..b) {
                span.fill(true);
            }
        }
        out
    }

    /// How many triangles it holds.
    pub fn count(&self) -> usize {
        self.runs.iter().map(|[_, n]| *n as usize).sum()
    }

    /// Runs in order, apart, within the scan, and not too many.
    fn ok(&self) -> bool {
        self.runs.len() <= MAX_AREA_RUNS
            && self.runs.iter().all(|[a, n]| *n > 0 && a.checked_add(*n).is_some_and(|end| end <= self.triangles))
            && self.runs.windows(2).all(|w| w[0][0] + w[0][1] < w[1][0])
    }
}

impl CleanStep {
    /// The command that makes and edits this step.
    pub fn command(&self) -> &'static str {
        match self {
            CleanStep::RemoveFloating { .. } => "scan.remove_floating",
            CleanStep::FillHoles { .. } => "scan.fill_holes",
            CleanStep::Reduce { .. } => "scan.reduce",
            CleanStep::Repair { .. } => "scan.repair",
            CleanStep::TidyRim { .. } => "scan.tidy_rim",
            CleanStep::Denoise { .. } => "scan.denoise",
            CleanStep::Remesh { .. } => "scan.remesh",
            CleanStep::RemoveMarkers { .. } => "scan.remove_markers",
            CleanStep::RemoveAndFill { .. } => "scan.remove_and_fill",
            CleanStep::Split { .. } => "scan.split",
            CleanStep::MirrorFill { .. } => "scan.complete_by_mirroring",
        }
    }

    /// The step's name in the timeline, before it is numbered.
    pub fn title(&self) -> &'static str {
        match self {
            CleanStep::RemoveFloating { .. } => "Remove Floating Pieces",
            CleanStep::FillHoles { .. } => "Fill Holes",
            CleanStep::Reduce { .. } => "Reduce Mesh",
            CleanStep::Repair { .. } => "Repair Mesh",
            CleanStep::TidyRim { .. } => "Tidy Rim",
            CleanStep::Denoise { .. } => "Denoise",
            CleanStep::Remesh { .. } => "Remesh",
            CleanStep::RemoveMarkers { .. } => "Remove Markers",
            CleanStep::RemoveAndFill { .. } => "Remove and Fill",
            CleanStep::Split { .. } => "Split Mesh",
            CleanStep::MirrorFill { .. } => "Mirror Fill",
        }
    }

    /// The prefix the step's feature is numbered after (`FillHoles1`).
    pub fn base_name(&self) -> &'static str {
        self.default_name_kind().prefix()
    }

    /// The default-name entry the step's feature is numbered after.
    pub const fn default_name_kind(&self) -> crate::DefaultFeatureKind {
        use crate::DefaultFeatureKind as K;
        match self {
            CleanStep::RemoveFloating { .. } => K::RemoveFloating,
            CleanStep::FillHoles { .. } => K::FillHoles,
            CleanStep::Reduce { .. } => K::ReduceMesh,
            CleanStep::Repair { .. } => K::RepairMesh,
            CleanStep::TidyRim { .. } => K::TidyRim,
            CleanStep::Denoise { .. } => K::Denoise,
            CleanStep::Remesh { .. } => K::Remesh,
            CleanStep::RemoveMarkers { .. } => K::RemoveMarkers,
            CleanStep::RemoveAndFill { .. } => K::RemoveAndFill,
            CleanStep::Split { .. } => K::SplitMesh,
            CleanStep::MirrorFill { .. } => K::MirrorFill,
        }
    }

    /// The command's parameters that make this step again (without the scan).
    pub fn params(&self) -> serde_json::Value {
        use serde_json::json;
        match self {
            CleanStep::RemoveFloating { below, keep, remove } => {
                let mut p = json!({ "below": below });
                if !keep.is_empty() {
                    p["keep"] = json!(keep);
                }
                if !remove.is_empty() {
                    p["remove"] = json!(remove);
                }
                p
            }
            CleanStep::FillHoles { max_edges, fair, at } => {
                let mut p = json!({ "max_edges": max_edges, "fair": fair });
                if !at.is_empty() {
                    p["at"] = json!(at);
                }
                p
            }
            CleanStep::Reduce { within, ratio, triangles, max_error, keep_rim, area } => {
                let mut p = json!({ "keep_rim": keep_rim });
                if let Some(w) = within {
                    p["within"] = json!(w);
                }
                if let Some(a) = area {
                    p["area"] = json!(a);
                }
                if let Some(r) = ratio {
                    p["ratio"] = json!(r);
                }
                if let Some(n) = triangles {
                    p["triangles"] = json!(n);
                }
                if *max_error > 0.0 {
                    p["max_error"] = json!(max_error);
                }
                p
            }
            CleanStep::Repair { crossings } => json!({ "crossings": crossings }),
            CleanStep::TidyRim { ears, rows, even, holes } => {
                let mut p = json!({ "ears": ears, "rows": rows, "holes": holes });
                if *even > 0.0 {
                    p["even"] = json!(even);
                }
                p
            }
            CleanStep::Denoise { strength, area } => {
                let mut p = strength.map_or_else(|| json!({}), |k| json!({ "strength": k }));
                if let Some(a) = area {
                    p["area"] = json!(a);
                }
                p
            }
            CleanStep::Remesh { cell, sharp, offset, shell, with, area, into } => {
                let mut p = json!({ "sharp": sharp });
                if let Some(into) = into {
                    p["into"] = json!(into.0);
                }
                if let Some(o) = offset {
                    p["offset"] = json!(o.as_str());
                }
                if let Some(w) = shell {
                    p["shell"] = json!(w.as_str());
                }
                if let Some(a) = area {
                    p["area"] = json!(a);
                }
                if let Some(c) = cell {
                    p["cell"] = json!(c);
                }
                if !with.is_empty() {
                    p["with"] = json!(with.iter().map(|w| w.0.clone()).collect::<Vec<_>>());
                }
                p
            }
            CleanStep::RemoveMarkers { radius, centres, fair } => json!({ "radius": radius, "centres": centres, "fair": fair }),
            CleanStep::RemoveAndFill { area, fair } => json!({ "area": area, "fair": fair }),
            CleanStep::Split { cutter, keep, envelope, facing, other, .. } => {
                let mut p = cutter.params();
                p["keep"] = json!(match (*keep > 0, other.is_some()) {
                    (true, true) => "both",
                    (true, false) => "front",
                    (false, _) => "back",
                });
                if *envelope > 0.0 {
                    p["envelope"] = json!(envelope);
                }
                if let Some(f) = facing {
                    p["facing"] = json!(f);
                }
                p
            }
            CleanStep::MirrorFill { point, normal, reach } => {
                let mut p = json!({ "plane": { "point": point, "normal": normal } });
                if let Some(r) = reach {
                    p["reach"] = json!(r);
                }
                p
            }
        }
    }

    /// The body the step makes of its result, when it is not the scan (Remesh's `into`).
    pub fn into_body(&self) -> Option<&BodyName> {
        match self {
            CleanStep::Remesh { into, .. } => into.as_ref(),
            _ => None,
        }
    }

    /// The other scans the step reads (Remesh's `with`).
    pub fn with(&self) -> &[BodyName] {
        match self {
            CleanStep::Remesh { with, .. } => with,
            _ => &[],
        }
    }

    /// Whether the step names parameters (a Remesh offset that is not a length written out): it is
    /// run only from a copy [`CleanStep::resolved`] by the design's values.
    pub fn needs_values(&self) -> bool {
        match self {
            CleanStep::Remesh { offset, shell, .. } => [offset, shell].into_iter().flatten().any(|e| !crate::expr::is_literal(e.as_str())),
            _ => false,
        }
    }

    /// The step with its expressions worked out by `length` (a Remesh offset, as a length in mm
    /// written out), as [`clean`] runs it. An offset that is not a finite length is refused.
    pub fn resolved(&self, length: impl Fn(&crate::Expr) -> crate::Result<f64>) -> crate::Result<CleanStep> {
        let mut out = self.clone();
        if let CleanStep::Remesh { offset, shell, .. } = &mut out {
            for (e, what) in [(offset, "an offset"), (shell, "a shell wall")] {
                let Some(e) = e else { continue };
                let v = length(e)?;
                if !v.is_finite() {
                    return Err(crate::DocError::Invalid(format!("a Remesh step needs {what} that is a length, not `{}`", e.as_str())));
                }
                *e = crate::Expr::new(format!("{v} mm"));
            }
        }
        Ok(out)
    }

    /// Settings a step can be run with: numbers that are numbers, within their tool's range.
    pub fn check(&self) -> crate::Result<()> {
        let bad = |why: &str| Err(crate::DocError::Invalid(format!("a {} step {why}", self.title())));
        match self {
            CleanStep::RemoveFloating { below, .. } if !(0.0..=0.5).contains(below) => bad("needs a share of the largest piece from 0 to 0.5"),
            CleanStep::RemoveFloating { keep, remove, .. } if !points_ok(keep) || !points_ok(remove) => {
                bad("takes at most 10000 points of three finite numbers")
            }
            CleanStep::FillHoles { at, .. } if !points_ok(at) => bad("takes at most 10000 points of three finite numbers"),
            CleanStep::FillHoles { max_edges, .. } if !(3..=5000).contains(max_edges) => bad("closes holes of 3 to 5000 edges"),
            CleanStep::Reduce { area: Some(a), .. } | CleanStep::Denoise { area: Some(a), .. } | CleanStep::Remesh { area: Some(a), .. }
                if !a.ok() || a.count() == 0 =>
            {
                bad("needs an area of the scan's triangles, in order")
            }
            CleanStep::RemoveAndFill { area, .. } if !area.ok() || area.count() == 0 => bad("needs an area of the scan's triangles, in order"),
            CleanStep::Remesh { area: Some(_), with, .. } if !with.is_empty() => bad("fuses other scans in only over the whole scan, not an area"),
            CleanStep::Remesh { area: Some(_), offset: Some(_), .. } => bad("offsets only the whole scan, not an area"),
            CleanStep::Remesh { area: Some(_), shell: Some(_), .. } => bad("makes only the whole scan a shell, not an area"),
            CleanStep::TidyRim { rows, .. } if *rows > solidcraft_scan::rim::MOST_ROWS => bad("takes at most 20 rows off"),
            CleanStep::TidyRim { even, .. } if !(even.is_finite() && *even >= 0.0) => bad("evens the rim out within a length"),
            CleanStep::TidyRim { ears: false, rows: 0, even, .. } if *even == 0.0 => bad("needs something to do: ears, rows or evening out"),
            CleanStep::Reduce { within: Some(w), .. } if !(w.is_finite() && *w > 0.0) => bad("stays within a length above 0"),
            CleanStep::Reduce { ratio, triangles, max_error, .. } => {
                if ratio.is_some_and(|r| !(r > 0.0 && r <= 1.0)) {
                    bad("keeps a share above 0 and at most 1")
                } else if triangles.is_some_and(|n| n == 0) {
                    bad("keeps at least one triangle")
                } else if ratio.is_some() && triangles.is_some() {
                    bad("keeps a share or a count, not both")
                } else if !(max_error.is_finite() && *max_error >= 0.0) {
                    bad("allows an error that is a length")
                } else {
                    Ok(())
                }
            }
            CleanStep::Denoise { strength: Some(k), .. } if !(0.0..=solidcraft_scan::denoise::MOST_PASSES as f64).contains(k) => {
                bad("smooths 0 to 8 passes")
            }
            CleanStep::Remesh { cell: Some(c), .. } if !(c.is_finite() && *c > 0.0) => bad("needs a cell that is a length above 0"),
            CleanStep::Remesh { with, .. } if with.len() > MAX_WITH => bad("fuses in too many scans"),
            CleanStep::RemoveMarkers { radius, .. } if !(radius.is_finite() && *radius > 0.0) => bad("needs a radius that is a length above 0"),
            CleanStep::RemoveMarkers { centres, .. } if centres.is_empty() || !points_ok(centres) => {
                bad("takes 1 to 10000 centres of three finite numbers")
            }
            CleanStep::Split { keep, .. } if !matches!(keep, -1 | 1) => bad("keeps side 1 or -1"),
            CleanStep::Split { keep: -1, other: Some(_), .. } => bad("names the other side's scan only when it keeps side 1 (Both)"),
            CleanStep::Split { other, slab, .. } if [other, slab].into_iter().flatten().any(|n| n.trim().is_empty()) => {
                bad("names the other side's scan and the slab's by a name that is not empty")
            }
            CleanStep::Split { envelope, .. } if !(envelope.is_finite() && *envelope >= 0.0) => {
                bad("needs an envelope that is a length of 0 or more")
            }
            CleanStep::Split { facing: Some(f), .. } if !unit_ish(f) => bad("needs a facing that is a direction"),
            CleanStep::MirrorFill { point, normal, .. } if !(finite(point) && unit_ish(normal)) => bad("needs a plane of a point and a direction"),
            CleanStep::MirrorFill { reach: Some(r), .. } if !(r.is_finite() && *r > 0.0) => bad("needs a reach that is a length above 0"),
            CleanStep::Split { cutter, .. } if !cutter.ok() => {
                bad("needs a plane of a point and a direction, or a curve of 2 to 10000 points with a facing and a reach above 0")
            }
            _ => Ok(()),
        }
    }
}

/// Why none of the holes asked for could be closed: the first few, each with its reason.
fn none_closed(left: &[solidcraft_scan::holes::Unfilled]) -> String {
    let told: Vec<String> =
        left.iter().take(3).map(|u| format!("the one of {} edges at [{:.2}, {:.2}, {:.2}]: {}", u.edges, u.at.x, u.at.y, u.at.z, u.why)).collect();
    match left.len() {
        0 => "no hole could be closed".to_owned(),
        n if n > told.len() => format!("no hole could be closed ({}; and {} more)", told.join("; "), n - told.len()),
        _ => format!("no hole could be closed ({})", told.join("; ")),
    }
}

/// What a step did, for the command that made it to say.
#[derive(Clone, Debug, PartialEq)]
pub enum Report {
    Floating {
        pieces: usize,
        removed: usize,
        removed_triangles: usize,
    },
    Holes {
        holes: usize,
        filled: usize,
        failed: usize,
        larger: usize,
        added_triangles: usize,
        unfillable_edges: usize,
        left: Vec<solidcraft_scan::holes::Unfilled>,
    },
    Reduce {
        before: usize,
        collapses: usize,
        stopped: &'static str,
        largest_error: f64,
        /// With a tolerance: the farthest a point of the scan as it was lies from the reduced
        /// surface (mm), and the share of its points within the tolerance.
        measured: Option<(f64, f64)>,
    },
    TidyRim {
        ears: usize,
        trimmed: usize,
        moved: usize,
        farthest: f64,
    },
    Repair {
        joined: usize,
        duplicates: usize,
        non_manifold: usize,
        slivers: usize,
        crossings: usize,
        crossing_faces: usize,
        refilled: usize,
    },
    Denoise {
        strength: f64,
        suggested: Option<f64>,
        noise: f64,
        roughness: f64,
        rms_moved: f64,
        max_moved: f64,
    },
    Remesh {
        before: usize,
        cell: f64,
        new_rms: f64,
        new_max: f64,
        scan_rms: f64,
        scan_p95: f64,
        uncovered: f64,
    },
    Markers {
        markers: usize,
        removed_triangles: usize,
        filled: usize,
        failed: usize,
    },
    RemoveAndFill {
        removed_triangles: usize,
        filled: usize,
        failed: usize,
        added_triangles: usize,
        open_to_edge: usize,
    },
    Split {
        before: usize,
        kept: usize,
    },
    /// Complete by Mirroring: the pieces added, their triangles and area (mm²), their corners put
    /// on a vertex of the scan, and the reach used (mm).
    MirrorFill {
        pieces: usize,
        added_triangles: usize,
        area: f64,
        joined: usize,
        reach: f64,
    },
}

/// Why a step made nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// The scan needs nothing of this step as it now is: it is left as it is. Why, and what the
    /// step found (its report with nothing done).
    Nothing(String, Report),
    /// The step cannot be done on this scan.
    Failed(String),
}

impl Refused {
    pub fn why(&self) -> &str {
        match self {
            Refused::Nothing(why, _) | Refused::Failed(why) => why,
        }
    }
}

/// A step done: the scan as it leaves it (a mesh body, uncoloured) and what it did.
#[derive(Clone, Debug)]
pub struct Cleaned {
    pub body: Body,
    pub report: Report,
}

impl Cleaned {
    /// How many triangles the cleaned scan has.
    pub fn triangles(&self) -> usize {
        self.body.triangle_mesh().map_or(0, |(_, t)| t.len())
    }
}

/// The last step worked out: on which scans (held weakly, so the scans are not kept alive by it),
/// with which settings, and what it made.
struct Last {
    scan: Weak<solidcraft_geom::Mesh>,
    with: Vec<Weak<solidcraft_geom::Mesh>>,
    step: CleanStep,
    done: Result<Cleaned, Refused>,
}

static LAST: Mutex<Option<Last>> = Mutex::new(None);

fn same(kept: &Weak<solidcraft_geom::Mesh>, body: &Body) -> bool {
    match (kept.upgrade(), body.kept_mesh()) {
        (Some(a), Some(b)) => Arc::ptr_eq(&a, &b),
        _ => false,
    }
}

/// Points clicked on a scan, as a step keeps them: few enough, and numbers.
fn points_ok(points: &[[f64; 3]]) -> bool {
    points.len() <= 10_000 && points.iter().flatten().all(|x| x.is_finite())
}

/// The step done on the scan `scan` (a mesh body), fusing in `with` for a Remesh: worked out once
/// for the same scans and settings, however many times it is asked for in a row.
/// A length written out (`-1.2 mm`, `3`), in mm; `None` for one that names anything.
fn literal_length(e: &crate::Expr) -> Option<f64> {
    if !crate::expr::is_literal(e.as_str()) {
        return None;
    }
    let none = |_: &str| -> std::result::Result<crate::expr::Value, crate::DocError> { Err(crate::DocError::Invalid("no names".into())) };
    crate::expr::eval_with(e.as_str(), &none).ok()?.to_kind(crate::expr::Kind::Length).ok().filter(|v| v.is_finite())
}

pub fn clean(step: &CleanStep, scan: &Body, with: &[&Body]) -> Result<Cleaned, Refused> {
    if let Ok(last) = LAST.lock()
        && let Some(l) = last.as_ref()
        && l.step == *step
        && same(&l.scan, scan)
        && l.with.len() == with.len()
        && l.with.iter().zip(with).all(|(k, b)| same(k, b))
    {
        return l.done.clone();
    }
    let done = work(step, scan, with);
    if let (Some(kept), Ok(mut last)) = (scan.kept_mesh(), LAST.lock()) {
        *last = Some(Last {
            scan: Arc::downgrade(&kept),
            with: with.iter().filter_map(|b| b.kept_mesh()).map(|m| Arc::downgrade(&m)).collect(),
            step: step.clone(),
            done: done.clone(),
        });
    }
    done
}

/// A step's area as flags on the scan it meets (`None`: the whole scan). Refused when the scan is
/// not the one it was chosen on: a step before it was changed.
fn within(area: Option<&StepArea>, triangles: usize) -> Result<Option<Vec<bool>>, Refused> {
    match area {
        None => Ok(None),
        Some(a) if a.triangles as usize != triangles => Err(Refused::Failed(format!(
            "its area was chosen on the scan with {} triangles; a step before it now leaves {triangles}: choose the area again",
            a.triangles
        ))),
        Some(a) => Ok(Some(a.flags())),
    }
}

fn work(step: &CleanStep, scan: &Body, with: &[&Body]) -> Result<Cleaned, Refused> {
    use solidcraft_scan::{denoise, holes, pieces, reduce, remesh, repair};
    let (positions, triangles) = scan.triangle_mesh().ok_or_else(|| Refused::Failed("the scan is not a mesh body".into()))?;
    let on = Scan::new(positions, triangles);
    let made = |p: &[Vec3], t: &[[u32; 3]], report: Report| -> Result<Cleaned, Refused> {
        let body = solidcraft_kernel::mesh_body(p, t).map_err(|e| Refused::Failed(format!("the cleaned scan is not a mesh: {e}")))?;
        Ok(Cleaned { body, report })
    };
    match step {
        CleanStep::RemoveFloating { below, keep, remove } => {
            let found = pieces::pieces(&on);
            let mut floating = found.floating(*below);
            // The pieces clicked: kept or taken off whatever their size.
            let piece = |at: &[f64; 3]| {
                let t = solidcraft_scan::base::nearest_triangle(&on, Vec3::new(at[0], at[1], at[2]))?;
                found.of.get(t).copied().filter(|&k| k != u32::MAX).map(|k| k as usize)
            };
            for (points, goes) in [(keep, false), (remove, true)] {
                for at in points {
                    if let Some(f) = piece(at).and_then(|k| floating.get_mut(k)) {
                        *f = goes;
                    }
                }
            }
            let removed = floating.iter().filter(|f| **f).count();
            if removed == 0 {
                return Err(Refused::Nothing(
                    format!("no piece floats: all {} are at least {:.1} % of the largest", found.sizes.len(), 100.0 * below),
                    Report::Floating { pieces: found.sizes.len(), removed: 0, removed_triangles: 0 },
                ));
            }
            let (p, t) = pieces::keeping(&on, |t| found.of.get(t).is_some_and(|&k| k != u32::MAX && !floating[k as usize]));
            let removed_triangles = found.sizes.iter().zip(&floating).filter(|(_, f)| **f).map(|(n, _)| n).sum();
            made(&p, &t, Report::Floating { pieces: found.sizes.len(), removed, removed_triangles })
        }
        CleanStep::FillHoles { at, fair, .. } if !at.is_empty() => {
            let found = holes::survey(&on);
            let points: Vec<Vec3> = at.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect();
            let chosen = found.chosen(positions, &points);
            let count = found.rings.iter().filter(|r| !r.rim).count();
            let done = holes::fill_rings(&on, &chosen, *fair).ok_or_else(|| Refused::Failed(none_closed(&holes::unfillable(&on, &chosen, *fair))))?;
            let report = Report::Holes {
                holes: count,
                filled: done.filled,
                failed: done.failed,
                larger: 0,
                added_triangles: done.added_triangles,
                unfillable_edges: found.unfillable_edges,
                left: done.left,
            };
            made(&done.positions, &done.triangles, report)
        }
        CleanStep::FillHoles { max_edges, fair, .. } => {
            let limit = *max_edges as usize;
            let found = holes::survey(&on);
            let count = found.rings.iter().filter(|r| !r.rim).count();
            let within = found.holes(limit).count();
            if within == 0 {
                let nothing = Report::Holes {
                    holes: count,
                    filled: 0,
                    failed: 0,
                    larger: count,
                    added_triangles: 0,
                    unfillable_edges: found.unfillable_edges,
                    left: Vec::new(),
                };
                let why = if count == 0 {
                    let pinched = if found.unfillable_edges > 0 {
                        format!(" ({} open edges pinch or dead-end, so they make no ring to close)", found.unfillable_edges)
                    } else {
                        String::new()
                    };
                    match found.rings.len() {
                        0 if found.unfillable_edges == 0 => "the scan has no holes: it is closed".to_owned(),
                        0 => format!("the scan has no holes to close{pinched}"),
                        _ => format!("the scan has no holes to close: its only open ring is its outer rim{pinched}"),
                    }
                } else {
                    format!(
                        "no hole has {limit} edges or fewer: the smallest has {}",
                        found.rings.iter().filter(|r| !r.rim).map(|r| r.points.len()).min().unwrap_or(0)
                    )
                };
                return Err(Refused::Nothing(why, nothing));
            }
            let done = holes::fill(&on, &found, limit, *fair)
                .ok_or_else(|| Refused::Failed(none_closed(&holes::unfillable(&on, &found.holes(limit).collect::<Vec<_>>(), *fair))))?;
            let report = Report::Holes {
                holes: count,
                filled: done.filled,
                failed: done.failed,
                larger: count - within,
                added_triangles: done.added_triangles,
                unfillable_edges: found.unfillable_edges,
                left: done.left,
            };
            made(&done.positions, &done.triangles, report)
        }
        CleanStep::Reduce { within: held, ratio, triangles: count, max_error, keep_rim, area } => {
            let before = on.triangle_count();
            let flags = within(area.as_ref(), before)?;
            // A share is of the area's triangles; the rest are kept as they are.
            let (inside, outside) = flags.as_ref().map_or((before, 0), |f| {
                let n = f.iter().filter(|x| **x).count();
                (n, before - n)
            });
            let target = match (ratio, count) {
                (Some(r), _) => outside + ((r * inside as f64).round() as usize).max(1),
                (_, Some(n)) => usize::try_from(*n).unwrap_or(usize::MAX),
                _ if *max_error > 0.0 || held.is_some() => 0,
                _ => outside + (inside / 2).max(1),
            };
            let nothing = |why: String, stopped: reduce::Stopped| {
                Refused::Nothing(why, Report::Reduce { before, collapses: 0, stopped: stopped.name(), largest_error: 0.0, measured: None })
            };
            if target >= before && (target > 0 || (*max_error == 0.0 && held.is_none())) {
                return Err(nothing(format!("the scan has {before} triangles already: ask for fewer"), reduce::Stopped::Target));
            }
            let settings = reduce::Settings { target, max_error: *max_error, keep_rim: *keep_rim };
            let (reduced, measured) = match held {
                Some(w) => {
                    let done = reduce::reduce_within_tolerance(&on, settings, *w, flags.as_deref())
                        .ok_or_else(|| Refused::Failed("the scan has no triangles to reduce".into()))?;
                    if done.reduced.collapses == 0 {
                        return Err(nothing(format!("nothing could be collapsed within {w} mm of the scan"), done.reduced.stopped));
                    }
                    (done.reduced, Some((done.farthest, done.share_within)))
                }
                None => {
                    let reduced = reduce::reduce_within(&on, settings, flags.as_deref())
                        .ok_or_else(|| Refused::Failed("the scan has no triangles to reduce".into()))?;
                    if reduced.collapses == 0 {
                        return Err(nothing("nothing could be collapsed within the error allowed".into(), reduced.stopped));
                    }
                    (reduced, None)
                }
            };
            let report = Report::Reduce {
                before,
                collapses: reduced.collapses,
                stopped: reduced.stopped.name(),
                largest_error: reduced.largest_error,
                measured,
            };
            made(&reduced.positions, &reduced.triangles, report)
        }
        CleanStep::RemoveMarkers { radius, centres, fair } => {
            let at: Vec<Vec3> = centres.iter().map(|c| Vec3::new(c[0], c[1], c[2])).collect();
            let done = solidcraft_scan::markers::remove(&on, &at, *radius, *fair).ok_or_else(|| {
                Refused::Nothing(
                    "no marker is on the scan any more: nothing to take off".into(),
                    Report::Markers { markers: at.len(), removed_triangles: 0, filled: 0, failed: 0 },
                )
            })?;
            let report = Report::Markers { markers: at.len(), removed_triangles: done.removed, filled: done.filled, failed: done.failed };
            made(&done.positions, &done.triangles, report)
        }
        CleanStep::RemoveAndFill { area, fair } => {
            let flags = within(Some(area), on.triangle_count())?.unwrap_or_default();
            let done = solidcraft_scan::defeature::remove_and_fill(&on, &flags, *fair)
                .ok_or_else(|| Refused::Failed("the area takes the whole scan or none of it: choose the part to take off".into()))?;
            let report = Report::RemoveAndFill {
                removed_triangles: done.removed,
                filled: done.filled,
                failed: done.failed,
                added_triangles: done.added_triangles,
                open_to_edge: done.open_to_edge,
            };
            made(&done.positions, &done.triangles, report)
        }
        CleanStep::Split { cutter, keep, envelope, facing, .. } => {
            let facing = facing.as_ref().and_then(|f| vec3(f).normalized());
            let cut = solidcraft_scan::split::split(&on, cutter.build()?, *envelope, facing).map_err(|e| Refused::Failed(e.to_string()))?;
            let (p, t) = cut.keep(&[*keep]);
            if t.is_empty() {
                return Err(Refused::Failed("the cut leaves nothing of the scan on the side kept".into()));
            }
            made(&p, &t, Report::Split { before: on.triangle_count(), kept: t.len() })
        }
        CleanStep::MirrorFill { point, normal, reach } => {
            let plane = solidcraft_scan::symmetry::measure(&on, vec3(point), vec3(normal))
                .ok_or_else(|| Refused::Failed("the plane has no direction, or the scan is too small".into()))?;
            let Some(fill) = solidcraft_scan::mirror_fill::complete(&on, &plane, *reach) else {
                let nothing = Report::MirrorFill { pieces: 0, added_triangles: 0, area: 0.0, joined: 0, reach: reach.unwrap_or(0.0) };
                return Err(Refused::Nothing(
                    "nothing is missing: every reflected triangle lands on the scan (a smaller reach finds smaller gaps)".into(),
                    nothing,
                ));
            };
            // The fill's own points after the scan's, its triangles numbered on from them.
            let first = u32::try_from(positions.len()).map_err(|_| Refused::Failed("the scan has too many points".into()))?;
            let mut p = positions.to_vec();
            p.extend_from_slice(&fill.positions);
            let mut t = triangles.to_vec();
            for tri in &fill.triangles {
                let [a, b, c] = tri.map(|i| i.checked_add(first));
                let (Some(a), Some(b), Some(c)) = (a, b, c) else { return Err(Refused::Failed("the scan has too many points".into())) };
                t.push([a, b, c]);
            }
            let report = Report::MirrorFill {
                pieces: fill.pieces,
                added_triangles: fill.triangles.len(),
                area: fill.area,
                joined: fill.joined,
                reach: fill.reach,
            };
            made(&p, &t, report)
        }
        CleanStep::TidyRim { ears, rows, even, holes } => {
            let settings = solidcraft_scan::rim::Settings { ears: *ears, rows: *rows, even: *even, holes: *holes };
            let nothing = |why: &str| Refused::Nothing(why.into(), Report::TidyRim { ears: 0, trimmed: 0, moved: 0, farthest: 0.0 });
            let done = solidcraft_scan::rim::tidy(&on, settings).ok_or_else(|| Refused::Failed("the scan has no triangles to tidy".into()))?;
            if !done.changed() {
                return Err(nothing("the scan's rim needs no tidying: no triangle hangs on it, and nothing else was asked that it has an edge for"));
            }
            if done.triangles.is_empty() {
                return Err(Refused::Failed("that many rows would take the whole scan off: ask for fewer".into()));
            }
            let report = Report::TidyRim { ears: done.ears, trimmed: done.trimmed, moved: done.moved, farthest: done.farthest };
            made(&done.positions, &done.triangles, report)
        }
        CleanStep::Repair { crossings } => {
            let fixed = repair::repair(&on, *crossings);
            if !fixed.changed() {
                return Err(Refused::Nothing(
                    "the scan needs no repair: no points a hair apart, no copied triangles, no edge of three or more faces, no slivers, no faces passing through others"
                        .into(),
                    Report::Repair { joined: 0, duplicates: 0, non_manifold: 0, slivers: 0, crossings: 0, crossing_faces: 0, refilled: 0 },
                ));
            }
            let report = Report::Repair {
                joined: fixed.joined,
                duplicates: fixed.duplicates,
                non_manifold: fixed.non_manifold,
                slivers: fixed.slivers,
                crossings: fixed.crossings,
                crossing_faces: fixed.crossing_faces,
                refilled: fixed.refilled,
            };
            made(&fixed.positions, &fixed.triangles, report)
        }
        CleanStep::Denoise { strength, area } => {
            let flags = within(area.as_ref(), on.triangle_count())?;
            let done = denoise::denoise_within(&on, *strength, flags.as_deref())
                .ok_or_else(|| Refused::Failed("the scan has no triangles to smooth".into()))?;
            if !(done.strength > 0.0) {
                let why = match strength {
                    Some(_) => "a `strength` of 0 smooths nothing: give 0.05 to 8 passes".to_owned(),
                    None => format!(
                        "smoothing would not lower the scan's error: it is as smooth as it can be read (noise {:.4} mm); give a `strength` to smooth it anyway",
                        done.noise
                    ),
                };
                let nothing = Report::Denoise {
                    strength: 0.0,
                    suggested: done.suggested,
                    noise: done.noise,
                    roughness: done.roughness,
                    rms_moved: 0.0,
                    max_moved: 0.0,
                };
                return Err(Refused::Nothing(why, nothing));
            }
            let report = Report::Denoise {
                strength: done.strength,
                suggested: done.suggested,
                noise: done.noise,
                roughness: done.roughness,
                rms_moved: done.rms_moved,
                max_moved: done.max_moved,
            };
            made(&done.positions, triangles, report)
        }
        CleanStep::Remesh { cell, sharp, offset, shell, area, .. } => {
            // Resolved by the caller (`CleanStep::resolved`): a length written out.
            let worked =
                |e: &Option<crate::Expr>, what: &str| -> Result<Option<f64>, Refused> {
                    match e {
                        Some(e) => Ok(Some(literal_length(e).ok_or_else(|| {
                            Refused::Failed(format!("the {what} `{}` was not worked out from the design's parameters", e.as_str()))
                        })?)),
                        None => Ok(None),
                    }
                };
            let offset = worked(offset, "offset")?;
            let shell = worked(shell, "shell wall")?;
            if shell.is_some_and(|w| !(w > 0.0)) {
                return Err(Refused::Failed("a shell's wall must be thicker than nothing".into()));
            }
            let flags = within(area.as_ref(), on.triangle_count())?;
            let cell = match cell {
                Some(c) => *c,
                None => {
                    let edge = remesh::typical_edge(&on);
                    if !(edge > 0.0) {
                        return Err(Refused::Failed("the scan has no edges to remesh".into()));
                    }
                    edge
                }
            };
            if let Some(flags) = flags {
                let done = solidcraft_scan::remesh_area::remesh_area(&on, &flags, cell, *sharp).map_err(|e| Refused::Failed(e.to_string()))?;
                let report = Report::Remesh {
                    before: on.triangle_count(),
                    cell,
                    new_rms: done.new_rms,
                    new_max: done.new_max,
                    scan_rms: done.scan_rms,
                    scan_p95: done.scan_p95,
                    uncovered: done.uncovered,
                };
                return made(&done.positions, &done.triangles, report);
            }
            let mut sources = vec![on];
            for b in with {
                let (p, t) = b.triangle_mesh().ok_or_else(|| Refused::Failed("a scan fused in is not a mesh body".into()))?;
                sources.push(Scan::new(p, t));
            }
            let settings = remesh::Settings { cell, sharp: *sharp };
            let done = match shell {
                Some(wall) => remesh::shell(&sources, &settings, offset.unwrap_or(0.0), wall),
                None => remesh::remesh_at(&sources, &settings, offset.unwrap_or(0.0)),
            }
            .map_err(|e| Refused::Failed(e.to_string()))?;
            let report = Report::Remesh {
                before: on.triangle_count(),
                cell,
                new_rms: done.new_rms,
                new_max: done.new_max,
                scan_rms: done.scan_rms,
                scan_p95: done.scan_p95,
                uncovered: done.uncovered,
            };
            made(&done.positions, &done.triangles, report)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two triangles apart: a square of two and a lone triangle far off.
    fn scan() -> Body {
        let p = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(10.0, 10.0, 0.0),
            Vec3::new(0.0, 10.0, 0.0),
            Vec3::new(50.0, 0.0, 0.0),
            Vec3::new(51.0, 0.0, 0.0),
            Vec3::new(50.0, 1.0, 0.0),
        ];
        let t = [[0, 1, 2], [0, 2, 3], [4, 5, 6]];
        solidcraft_kernel::mesh_body(&p, &t).unwrap()
    }

    #[test]
    fn a_step_round_trips_and_is_checked() {
        let steps = [
            CleanStep::RemoveFloating { below: 0.6, keep: Vec::new(), remove: Vec::new() },
            CleanStep::FillHoles { max_edges: 2, fair: true, at: Vec::new() },
            CleanStep::Reduce { within: None, ratio: Some(0.5), triangles: Some(3), max_error: 0.0, keep_rim: true, area: None },
            CleanStep::Reduce { within: Some(0.0), ratio: None, triangles: None, max_error: 0.0, keep_rim: true, area: None },
            CleanStep::Denoise { strength: Some(9.0), area: None },
            // Runs out of order, past the scan, or empty.
            CleanStep::Denoise { strength: None, area: Some(StepArea { triangles: 10, runs: vec![[5, 2], [1, 1]] }) },
            CleanStep::Denoise { strength: None, area: Some(StepArea { triangles: 10, runs: vec![[8, 5]] }) },
            CleanStep::Reduce {
                within: None,
                ratio: None,
                triangles: None,
                max_error: 0.1,
                keep_rim: true,
                area: Some(StepArea { triangles: 10, runs: Vec::new() }),
            },
            CleanStep::Remesh { cell: Some(0.0), sharp: false, offset: None, shell: None, with: Vec::new(), area: None, into: None },
            CleanStep::Remesh {
                cell: None,
                sharp: false,
                offset: None,
                shell: None,
                with: vec!["other".into()],
                area: Some(StepArea { triangles: 10, runs: vec![[0, 4]] }),
                into: None,
            },
            CleanStep::Remesh {
                cell: None,
                sharp: false,
                offset: Some("1 mm".into()),
                shell: Some("2 mm".into()),
                with: Vec::new(),
                area: Some(StepArea { triangles: 10, runs: vec![[0, 4]] }),
                into: None,
            },
        ];
        for s in &steps {
            assert!(s.check().is_err(), "{s:?}");
        }
        // A Remesh offset is kept as written, a parameter's name and all, and worked out by the values.
        let offset =
            CleanStep::Remesh { cell: None, sharp: false, offset: Some("-gap".into()), shell: None, with: Vec::new(), area: None, into: None };
        let text = serde_json::to_string(&offset).unwrap();
        assert_eq!(text, r#"{"op":"remesh","sharp":false,"offset":"-gap"}"#);
        assert_eq!(serde_json::from_str::<CleanStep>(&text).unwrap(), offset);
        assert!(offset.needs_values());
        let resolved = offset.resolved(|_| Ok(-1.5)).unwrap();
        assert!(!resolved.needs_values() && matches!(&resolved, CleanStep::Remesh { offset: Some(e), .. } if literal_length(e) == Some(-1.5)));
        assert!(offset.resolved(|_| Ok(f64::NAN)).is_err());
        let tidy = CleanStep::TidyRim { ears: true, rows: 2, even: 0.05, holes: false };
        tidy.check().unwrap();
        let text = serde_json::to_string(&tidy).unwrap();
        assert_eq!(text, r#"{"op":"tidy_rim","ears":true,"rows":2,"even":0.05,"holes":false}"#);
        assert_eq!(serde_json::from_str::<CleanStep>(&text).unwrap(), tidy);
        assert_eq!(tidy.params(), serde_json::json!({"ears": true, "rows": 2, "even": 0.05, "holes": false}));
        for bad in [
            CleanStep::TidyRim { ears: false, rows: 0, even: 0.0, holes: true },
            CleanStep::TidyRim { ears: true, rows: 21, even: 0.0, holes: false },
            CleanStep::TidyRim { ears: true, rows: 0, even: -1.0, holes: false },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
        // A tolerance is kept only by a step that has one: a step without is saved as it always was.
        let held = CleanStep::Reduce { within: Some(0.05), ratio: None, triangles: None, max_error: 0.0, keep_rim: true, area: None };
        held.check().unwrap();
        let text = serde_json::to_string(&held).unwrap();
        assert_eq!(text, r#"{"op":"reduce","within":0.05,"max_error":0.0,"keep_rim":true}"#);
        assert_eq!(serde_json::from_str::<CleanStep>(&text).unwrap(), held);
        assert_eq!(held.params(), serde_json::json!({"within": 0.05, "keep_rim": true}));
        // A Split step and a Mirror Fill step keep plain numbers, checked as untrusted.
        let plane = SplitCutter::Plane { point: [0.0, 0.0, 8.0], normal: [0.0, 0.0, 1.0] };
        let split = CleanStep::Split { cutter: plane.clone(), keep: -1, envelope: 0.0, facing: None, other: None, slab: None };
        split.check().unwrap();
        let text = serde_json::to_string(&split).unwrap();
        assert_eq!(text, r#"{"op":"split","cutter":{"kind":"plane","point":[0.0,0.0,8.0],"normal":[0.0,0.0,1.0]},"keep":-1,"envelope":0.0}"#);
        assert_eq!(serde_json::from_str::<CleanStep>(&text).unwrap(), split);
        assert_eq!(split.params(), serde_json::json!({"plane": {"origin": [0.0, 0.0, 8.0], "normal": [0.0, 0.0, 1.0]}, "keep": "back"}));
        // With Both, the other side's scan is named, and the step is made again as Both.
        let both = CleanStep::Split { cutter: plane.clone(), keep: 1, envelope: 0.0, facing: None, other: Some("b Behind".into()), slab: None };
        both.check().unwrap();
        let text = serde_json::to_string(&both).unwrap();
        assert!(text.ends_with(r#""keep":1,"envelope":0.0,"other":"b Behind"}"#), "{text}");
        assert_eq!(serde_json::from_str::<CleanStep>(&text).unwrap(), both);
        assert_eq!(both.params()["keep"], "both");
        let fill = CleanStep::MirrorFill { point: [30.0, 0.0, 0.0], normal: [1.0, 0.0, 0.0], reach: None };
        fill.check().unwrap();
        let text = serde_json::to_string(&fill).unwrap();
        assert_eq!(text, r#"{"op":"mirror_fill","point":[30.0,0.0,0.0],"normal":[1.0,0.0,0.0]}"#);
        assert_eq!(serde_json::from_str::<CleanStep>(&text).unwrap(), fill);
        let curve = |points: Vec<[f64; 3]>, reach: f64| SplitCutter::Curve { points, closed: false, facing: [0.0, 0.0, 1.0], reach, ribbon: None };
        for bad in [
            CleanStep::Split { cutter: plane.clone(), keep: 0, envelope: 0.0, facing: None, other: None, slab: None },
            CleanStep::Split { cutter: plane.clone(), keep: 1, envelope: f64::NAN, facing: None, other: None, slab: None },
            CleanStep::Split { cutter: plane.clone(), keep: 1, envelope: 0.0, facing: Some([0.0, 0.0, 0.0]), other: None, slab: None },
            CleanStep::Split {
                cutter: SplitCutter::Plane { point: [f64::INFINITY, 0.0, 0.0], normal: [0.0, 0.0, 1.0] },
                keep: 1,
                envelope: 0.0,
                facing: None,
                other: None,
                slab: None,
            },
            CleanStep::Split {
                cutter: SplitCutter::Plane { point: [0.0; 3], normal: [0.0, 0.0, 1e-12] },
                keep: 1,
                envelope: 0.0,
                facing: None,
                other: None,
                slab: None,
            },
            CleanStep::Split { cutter: curve(vec![[0.0; 3]], 1.0), keep: 1, envelope: 0.0, facing: None, other: None, slab: None },
            CleanStep::Split { cutter: curve(vec![[0.0; 3], [1.0, 0.0, 0.0]], 0.0), keep: 1, envelope: 0.0, facing: None, other: None, slab: None },
            CleanStep::Split {
                cutter: curve(vec![[0.0; 3]; MAX_CURVE_POINTS + 1], 1.0),
                keep: 1,
                envelope: 0.0,
                facing: None,
                other: None,
                slab: None,
            },
            CleanStep::Split { cutter: plane.clone(), keep: -1, envelope: 0.0, facing: None, other: Some("b".into()), slab: None },
            CleanStep::Split { cutter: plane.clone(), keep: 1, envelope: 0.0, facing: None, other: Some(" ".into()), slab: None },
            CleanStep::MirrorFill { point: [f64::NAN, 0.0, 0.0], normal: [1.0, 0.0, 0.0], reach: None },
            CleanStep::MirrorFill { point: [0.0; 3], normal: [0.0; 3], reach: None },
            CleanStep::MirrorFill { point: [0.0; 3], normal: [1.0, 0.0, 0.0], reach: Some(-1.0) },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
        let fine = CleanStep::Reduce { within: None, ratio: Some(0.5), triangles: None, max_error: 0.1, keep_rim: false, area: None };
        fine.check().unwrap();
        let text = serde_json::to_string(&fine).unwrap();
        assert_eq!(text, r#"{"op":"reduce","ratio":0.5,"max_error":0.1,"keep_rim":false}"#);
        assert_eq!(serde_json::from_str::<CleanStep>(&text).unwrap(), fine);
    }

    /// An area keeps its triangles as runs and gives them back; a step with one round-trips, and a
    /// step saved before areas (none) still reads, as the whole scan.
    #[test]
    fn an_area_round_trips_as_runs() {
        let chosen = [false, true, true, true, false, false, true, false];
        let area = StepArea::of(&chosen);
        assert_eq!(area, StepArea { triangles: 8, runs: vec![[1, 3], [6, 1]] });
        assert_eq!(area.flags(), chosen);
        assert_eq!(area.count(), 4);
        let step = CleanStep::Denoise { strength: Some(2.0), area: Some(area) };
        step.check().unwrap();
        let text = serde_json::to_string(&step).unwrap();
        assert_eq!(text, r#"{"op":"denoise","strength":2.0,"area":{"triangles":8,"runs":[[1,3],[6,1]]}}"#);
        assert_eq!(serde_json::from_str::<CleanStep>(&text).unwrap(), step);
        assert_eq!(
            serde_json::from_str::<CleanStep>(r#"{"op":"denoise","strength":2.0}"#).unwrap(),
            CleanStep::Denoise { strength: Some(2.0), area: None }
        );
        // On a scan with other triangles than it was chosen on, the step says so.
        let other = CleanStep::Denoise { strength: Some(2.0), area: Some(StepArea { triangles: 99, runs: vec![[0, 1]] }) };
        assert!(matches!(clean(&other, &scan(), &[]), Err(Refused::Failed(why)) if why.contains("choose the area again")));
    }

    #[test]
    fn floating_pieces_go_once_and_a_second_time_there_is_nothing() {
        let step = CleanStep::RemoveFloating { below: 0.6, keep: Vec::new(), remove: Vec::new() };
        let scan = scan();
        let done = clean(&step, &scan, &[]).unwrap();
        assert_eq!(done.triangles(), 2);
        assert_eq!(done.report, Report::Floating { pieces: 2, removed: 1, removed_triangles: 1 });
        // Asked again for the same scan: the same result, not worked out again.
        let again = clean(&step, &scan, &[]).unwrap();
        assert!(Arc::ptr_eq(&again.body.kept_mesh().unwrap(), &done.body.kept_mesh().unwrap()));
        let nothing = Report::Floating { pieces: 1, removed: 0, removed_triangles: 0 };
        assert!(matches!(clean(&step, &done.body, &[]), Err(Refused::Nothing(_, found)) if found == nothing));
    }
}
