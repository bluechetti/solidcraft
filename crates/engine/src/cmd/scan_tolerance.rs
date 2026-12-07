//! The tolerance of a scan (`scan.tolerance`): how far off its surface still counts as on it, kept
//! in the design per scan. Scan Deviation, Free Form, Edit Surface, Fit Patches and Flat Template
//! all colour and report against it, so it is set once and every tool answers "is this still
//! faithful?" the same way. [`of`] is what they ask.

use serde_json::Value;
use solidcraft_doc::scan_tolerance::{DEFAULT_MM, MAX_NAME, MAX_SCANS, valid};

use super::{CommandSpec, mesh_name};
use crate::params::{bad, bool_};
use crate::schema::scan_tolerance::{ScanToleranceParams, ScanToleranceResult};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session};

const CONTRACT: TypedContract<ScanToleranceParams> = TypedContract::new();

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("scan.tolerance", "Scan Tolerance", crate::checked!("scan.tolerance", tolerance))
        .icon("curvature_map")
        .contract(&CONTRACT)
        .output(output_schema_for::<ScanToleranceResult>)
        .params("scan? (or body?): mesh body (default: the selected or only one); tolerance?: length above 0; reset?: bool (the kept one taken away: the scan is then read at three times its noise, at least 0.1 mm): how far off the scan's surface still counts as on it, kept in the design for that scan and used by Scan Deviation, Free Form, Edit Surface, Fit Patches and Flat Template; with neither tolerance nor reset it changes nothing; one undo step when it changes → scan, tolerance, set, source (kept|from_noise|default: the one answer every scan command, the verdict and the window's tools read), noise?, changed"),
];

/// Where a scan's tolerance comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Kept in the design for the scan (`scan.tolerance`, `scan.plan {tolerance}`).
    Kept,
    /// Read from the scan: three times its noise, where that is above the default.
    FromNoise,
    /// The default: nothing kept, and a scan too clean or too small for its noise to raise it.
    Default,
    /// Given to the one command that judged, for that reading alone.
    Given,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Kept => "kept",
            Source::FromNoise => "from_noise",
            Source::Default => "default",
            Source::Given => "given",
        }
    }
}

/// A scan's tolerance as every command reads it, and where it comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resolved {
    pub mm: f64,
    pub source: Source,
    /// The scan's noise, mm, when it was read for this.
    pub noise: Option<f64>,
}

impl Resolved {
    /// A tolerance given to one command, in place of the scan's.
    pub fn given(mm: f64) -> Resolved {
        Resolved { mm, source: Source::Given, noise: None }
    }
}

/// The one answer to "what is this scan's tolerance": the one kept for it; else (unless the
/// session turns it off, [`Session::set_scan_tolerance_from_noise`]) three times its noise, never
/// under the default nor too coarse to judge the part by; else the default. Every scan command, the verdict, the step gate and the
/// window's tools read this, so the same scan is judged at one number wherever it is asked (it was
/// 0.1 mm to an agent and three times the noise in the window). Reads the scan's noise once per
/// mesh: on a large scan the first call takes that long ([`resolved_now`] never does).
pub fn resolved(s: &Session, scan: &str) -> Resolved {
    resolve(s, scan, |s, scan| Some(noise(s, scan)))
}

/// [`resolved`] without reading the scan: `None` while its noise is needed and not read yet.
pub fn resolved_now(s: &Session, scan: &str) -> Option<Resolved> {
    resolve_with(s, scan, noise_known)
}

fn resolve(s: &Session, scan: &str, noise: impl Fn(&Session, &str) -> Option<Option<f64>>) -> Resolved {
    resolve_with(s, scan, noise).unwrap_or(Resolved { mm: DEFAULT_MM, source: Source::Default, noise: None })
}

fn resolve_with(s: &Session, scan: &str, noise: impl Fn(&Session, &str) -> Option<Option<f64>>) -> Option<Resolved> {
    if let Some(mm) = s.doc.scan_tolerances.get(scan).copied().filter(|t| valid(*t)) {
        return Some(Resolved { mm, source: Source::Kept, noise: None });
    }
    if !s.scan_tolerance_from_noise() {
        return Some(Resolved { mm: DEFAULT_MM, source: Source::Default, noise: None });
    }
    let noise = noise(s, scan)?;
    // A tolerance read off the scan is never one too coarse to judge the part by (the verdict
    // refuses those): what reads as that much noise is long triangles on an exact mesh, or a scan
    // too small to read (a 75 mm box of two triangles a face read as 4 mm of noise, 12.5 mm of
    // tolerance). The default then, with the noise still said.
    let mm = noise.map(for_noise).filter(|mm| !solidcraft_scan::verdict::coarse(*mm, extent(s, scan))).unwrap_or(DEFAULT_MM);
    Some(Resolved { mm, source: if mm > DEFAULT_MM { Source::FromNoise } else { Source::Default }, noise })
}

/// A scan's tolerance in mm: [`resolved`]'s.
pub fn of(s: &Session, scan: &str) -> f64 {
    resolved(s, scan).mm
}

/// A scan's budget: its tolerance and every distance the scan tools read from it.
pub fn budget(s: &Session, scan: &str) -> solidcraft_scan::budget::Budget {
    solidcraft_scan::budget::Budget::new(of(s, scan))
}

/// The tolerance a scan with `noise` (mm) is read against so that a faithful fit reads as on it:
/// three times the noise, rounded up to a hundredth of a millimetre, and never under the default.
pub fn for_noise(noise: f64) -> f64 {
    let three = (300.0 * noise).ceil() / 100.0;
    if three.is_finite() && valid(three) { three.max(DEFAULT_MM) } else { DEFAULT_MM }
}

/// The noise read per scan mesh (as its body keeps it), the latest few: a scan is read once.
type NoiseRead = (std::sync::Weak<solidcraft_geom::Mesh>, Option<f64>);
static NOISE: std::sync::Mutex<Vec<NoiseRead>> = std::sync::Mutex::new(Vec::new());
/// The most meshes whose noise is remembered.
const NOISE_KEPT: usize = 16;

fn kept_mesh(s: &Session, scan: &str) -> Option<std::sync::Arc<solidcraft_geom::Mesh>> {
    s.model.state().body(scan).and_then(|b| b.body.kept_mesh())
}

/// The scan's size across (its box's diagonal), 0 for a body with no mesh.
fn extent(s: &Session, scan: &str) -> f64 {
    let state = s.model.state();
    state
        .body(scan)
        .and_then(|b| b.body.triangle_mesh())
        .map_or(0.0, |(positions, triangles)| solidcraft_scan::Scan::new(positions, triangles).extent())
}

/// The noise of `scan` if it has been read (or the body has no mesh to read): `None` when not yet.
fn noise_known(s: &Session, scan: &str) -> Option<Option<f64>> {
    let Some(mesh) = kept_mesh(s, scan) else { return Some(None) };
    let cache = NOISE.lock().ok()?;
    cache.iter().find(|(of, _)| of.upgrade().is_some_and(|of| std::sync::Arc::ptr_eq(&of, &mesh))).map(|(_, n)| *n)
}

/// The noise of the scan `scan` in mm (Survey Scan's reading of it), `None` for a body that is not
/// a scan or too small to read. Reads the whole scan the first time it is asked of a mesh: on a
/// large one, call it beside the window.
pub fn noise(s: &Session, scan: &str) -> Option<f64> {
    if let Some(known) = noise_known(s, scan).filter(|_| kept_mesh(s, scan).is_some()) {
        return known;
    }
    let state = s.model.state();
    let read = {
        let (positions, triangles) = state.body(scan)?.body.triangle_mesh()?;
        solidcraft_scan::survey::noise(&solidcraft_scan::Scan::new(positions, triangles)).filter(|n| n.is_finite() && *n >= 0.0)
    };
    if let Some(mesh) = kept_mesh(s, scan)
        && let Ok(mut cache) = NOISE.lock()
    {
        cache.retain(|(of, _)| of.strong_count() > 0);
        if cache.len() >= NOISE_KEPT {
            cache.remove(0);
        }
        cache.push((std::sync::Arc::downgrade(&mesh), read));
    }
    read
}

/// Whether `scan` has a tolerance of its own.
pub fn is_set(s: &Session, scan: &str) -> bool {
    s.doc.scan_tolerances.contains_key(scan)
}

fn tolerance(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.tolerance";
    // `scan`, or `body` as every other scan command names it.
    let named = match (crate::params::str_(p, "scan"), crate::params::str_(p, "body")) {
        (Some(a), Some(b)) if a != b => return Err(bad(cmd, format!("`scan` (`{a}`) and `body` (`{b}`) name different scans: give one"))),
        (a, b) => a.or(b),
    };
    let scan = mesh_name(s, &serde_json::json!({ "body": named }), cmd)?;
    let reset = bool_(p, "reset") == Some(true);
    let given = crate::params::expr(p, "tolerance");
    if reset && given.is_some() {
        return Err(bad(cmd, "give a `tolerance` or `reset`, not both"));
    }
    let before = resolved(s, &scan).mm;
    let was_set = is_set(s, &scan);
    if reset {
        if was_set {
            s.doc_mut().scan_tolerances.remove(&scan);
        }
    } else if let Some(e) = given {
        let mm = s.doc.eval(&e, solidcraft_doc::expr::Kind::Length).map_err(|e| bad(cmd, format!("tolerance: {e}")))?;
        if !valid(mm) {
            return Err(bad(cmd, "`tolerance` must be a length above 0"));
        }
        if scan.chars().count() > MAX_NAME || (!was_set && s.doc.scan_tolerances.len() >= MAX_SCANS) {
            return Err(bad(cmd, "the design keeps as many scan tolerances as it can"));
        }
        if !(was_set && (mm - before).abs() <= f64::EPSILON * before.abs()) {
            s.doc_mut().scan_tolerances.insert(scan.clone(), mm);
        }
    }
    let read = resolved(s, &scan);
    let now = read.mm;
    let reply = ScanToleranceResult {
        source: read.source.name().into(),
        noise: read.noise,
        set: is_set(s, &scan),
        changed: now != before || is_set(s, &scan) != was_set,
        tolerance: now,
        scan,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Session;

    fn run(s: &mut Session, id: &str, p: serde_json::Value) -> serde_json::Value {
        s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
    }

    /// A scan with no tolerance reads the default; one set is kept in the design, undone with one
    /// undo, read by Scan Deviation as its default and taken back by reset; nonsense is refused.
    #[test]
    fn a_scan_keeps_one_tolerance_set_undone_and_reset() {
        let dir = std::env::temp_dir().join(format!("solidcraft-scan-tol-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tri.stl");
        std::fs::write(&path, "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 10 0 0\nvertex 0 10 0\nendloop\nendfacet\nendsolid t\n")
            .unwrap();
        let mut s = Session::new(solidcraft_doc::Document::new("t"));
        run(&mut s, "file.insert_mesh", json!({"path": path}));
        let read = run(&mut s, "scan.tolerance", json!({}));
        assert_eq!((read["tolerance"].as_f64(), read["set"].as_bool(), read["changed"].as_bool()), (Some(0.1), Some(false), Some(false)));
        let set = run(&mut s, "scan.tolerance", json!({"tolerance": 0.25}));
        assert_eq!((set["tolerance"].as_f64(), set["set"].as_bool(), set["changed"].as_bool()), (Some(0.25), Some(true), Some(true)));
        assert_eq!(super::of(&s, set["scan"].as_str().unwrap()), 0.25);
        let again = run(&mut s, "scan.tolerance", json!({"tolerance": 0.25}));
        assert_eq!(again["changed"].as_bool(), Some(false), "the same value changes nothing");
        for bad in [json!({"tolerance": 0}), json!({"tolerance": -1}), json!({"tolerance": 0.1, "reset": true})] {
            assert!(s.execute("scan.tolerance", &bad).is_err(), "{bad}");
        }
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(run(&mut s, "scan.tolerance", json!({}))["set"].as_bool(), Some(false), "one undo takes it back");
        run(&mut s, "scan.tolerance", json!({"tolerance": 0.3}));
        let reset = run(&mut s, "scan.tolerance", json!({"reset": true}));
        assert_eq!((reset["tolerance"].as_f64(), reset["set"].as_bool()), (Some(0.1), Some(false)));
    }

    /// A sheet 60 mm square with 0.35 mm of noise across it.
    fn noisy_sheet_stl() -> String {
        let mut seed = 99u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
        };
        let n = 60;
        let z: Vec<f64> = (0..(n + 1) * (n + 1)).map(|_| 0.35 * next()).collect();
        let at = |i: usize, j: usize| [i as f64, j as f64, z[j * (n + 1) + i]];
        let mut out = String::from("solid s\n");
        for j in 0..n {
            for i in 0..n {
                for tri in [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]] {
                    out.push_str("facet normal 0 0 0\nouter loop\n");
                    for [x, y, z] in tri {
                        out.push_str(&format!("vertex {x} {y} {z}\n"));
                    }
                    out.push_str("endloop\nendfacet\n");
                }
            }
        }
        out.push_str("endsolid s\n");
        out
    }

    /// One answer for every command: a noisy scan with nothing kept reads three times its noise
    /// (the plan and the tolerance command say the same number and where it comes from), the
    /// session's setting turns that off, a kept one wins, and reading it never keeps anything.
    #[test]
    fn a_scans_tolerance_is_one_answer_with_its_source() {
        let dir = std::env::temp_dir().join(format!("solidcraft-scan-tol-one-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("noisy.stl");
        std::fs::write(&path, noisy_sheet_stl()).unwrap();
        let mut s = Session::new(solidcraft_doc::Document::new("t"));
        run(&mut s, "file.insert_mesh", json!({"path": path}));
        let scan = s.model.state().bodies[0].name.clone();
        assert_eq!(super::resolved_now(&s, &scan), None, "not read yet, and not read by asking");
        let noise = super::noise(&s, &scan).expect("the noise read");
        let expected = super::for_noise(noise);
        assert!(expected > 0.15, "a noisy scan: {noise} → {expected}");
        let read = super::resolved(&s, &scan);
        assert_eq!((read.mm, read.source, read.noise), (expected, super::Source::FromNoise, Some(noise)));
        assert_eq!(super::resolved_now(&s, &scan), Some(read), "known once read");
        let told = run(&mut s, "scan.tolerance", json!({}));
        assert_eq!((told["tolerance"].as_f64(), told["source"].as_str(), told["set"].as_bool()), (Some(expected), Some("from_noise"), Some(false)));
        let plan = run(&mut s, "scan.plan", json!({}));
        assert_eq!((plan["tolerance"].as_f64(), plan["tolerance_source"].as_str()), (Some(expected), Some("from_noise")));
        assert!(!super::is_set(&s, &scan), "nothing kept by reading");

        s.set_scan_tolerance_from_noise(false);
        let off = super::resolved(&s, &scan);
        assert_eq!((off.mm, off.source), (0.1, super::Source::Default));
        s.set_scan_tolerance_from_noise(true);

        run(&mut s, "scan.tolerance", json!({"tolerance": 0.2}));
        let kept = super::resolved(&s, &scan);
        assert_eq!((kept.mm, kept.source), (0.2, super::Source::Kept));
        let reset = run(&mut s, "scan.tolerance", json!({"reset": true}));
        assert_eq!((reset["tolerance"].as_f64(), reset["source"].as_str()), (Some(expected), Some("from_noise")), "reset: back to the scan's own");
    }

    /// A noisy scan's tolerance is three times its noise, rounded up; a clean one keeps the
    /// default, and nonsense noise gives the default.
    #[test]
    fn the_tolerance_for_a_noise_is_three_times_it() {
        assert_eq!(super::for_noise(0.1), 0.3);
        assert_eq!(super::for_noise(0.0412), 0.13);
        assert_eq!(super::for_noise(0.001), 0.1, "never under the default");
        for bad in [f64::NAN, f64::INFINITY, -1.0] {
            assert_eq!(super::for_noise(bad), 0.1, "{bad}");
        }
    }
}
