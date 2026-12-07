//! `cargo xtask scan-jobs [--scans DIR] [--only NAME] [--cli PATH] [--record "why"]`: real scans,
//! each with the job a person brings it for, run headless and held to that job's own checks.
//!
//! `tests/scan-jobs.toml` lists the scans (file name, SHA-256, where it comes from) and the jobs:
//! what the person asks for in their words, the commands that do it, and the numbers that say
//! whether it is done. The scan benchmark (`scan-bench`) proves generated machined parts whose
//! answer is known; this holds the parts people actually scan, where the benchmark's parts pass
//! and the real ones do not.
//!
//! Each check has a `target` (the job is done at or past it) and the value recorded `now`:
//! - met: at or past the target;
//! - short: not there yet, and no worse than recorded (the known state: not a failure);
//! - WORSE: worse than recorded by more than the check's slack (fails the run);
//! - better: past the recorded value by more than the slack, short of the target (record it).
//!
//! The scans are 100 MB and more, some a person's own, so none is in the repository: they are
//! looked for in `--scans DIR` (or `SOLIDCRAFT_SCANS`), and a job whose scan is not there, or
//! whose hash differs, is "not run", never a failure. `--record "why"` writes the values
//! measured into the manifest as the new `now`.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

const MANIFEST: &str = "tests/scan-jobs.toml";
const WORK_DIR: &str = "target/scan-jobs";
const DEFAULT_SECONDS_MAX: u64 = 1200;
/// How far a share (0 to 1) may move between runs before it is worse or better.
const DEFAULT_SLACK: f64 = 0.01;

#[derive(Deserialize)]
struct Scan {
    name: String,
    /// Where the file may lie under the scans folder, first found wins (the fetch script saves a
    /// flat folder, a corpus keeps one folder a source).
    paths: Vec<String>,
    sha256: String,
    #[allow(dead_code)] // for the reader of the manifest: how to get the file, and its terms
    from: String,
    #[allow(dead_code)]
    licence: String,
}

#[derive(Deserialize)]
struct Job {
    name: String,
    scan: String,
    #[allow(dead_code)] // the job in the person's words: what the checks stand for
    person: String,
    /// The script, as `solidcraft-cli run` takes it, with `{scan}` for the scan's path. A job
    /// with none is written down but not yet scripted.
    steps: Option<String>,
    seconds_max: Option<u64>,
    #[serde(default)]
    check: Vec<Check>,
}

#[derive(Deserialize)]
struct Check {
    what: String,
    /// Which step's reply, and where in it (a JSON pointer).
    step: usize,
    value: String,
    /// The job is done when the value is at least, or at most, this. One of the two, or neither:
    /// a check with no target is a record, measured and written down and never judged.
    at_least: Option<f64>,
    at_most: Option<f64>,
    /// The value recorded, absent until `--record`.
    now: Option<f64>,
    slack: Option<f64>,
}

#[derive(Deserialize)]
struct Manifest {
    scan: Vec<Scan>,
    job: Vec<Job>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Outcome {
    Met,
    Short,
    Better,
    Worse,
    Unrecorded,
    /// No target: the value is only written down.
    Record,
}

/// How a check's `value` stands against its target and what was recorded.
fn judge(check: &Check, value: f64) -> Outcome {
    let slack = check.slack.unwrap_or(DEFAULT_SLACK);
    // Larger is better with `at_least`; turned over, the same comparisons serve `at_most`.
    let (toward, target) = match (check.at_least, check.at_most) {
        (Some(t), _) => (1.0, t),
        (None, Some(t)) => (-1.0, t),
        (None, None) => return Outcome::Record,
    };
    if toward * value >= toward * target {
        return Outcome::Met;
    }
    match check.now {
        None => Outcome::Unrecorded,
        // Recorded as met and now short of the target: worse, whatever the slack.
        Some(now) if toward * now >= toward * target => Outcome::Worse,
        Some(now) if toward * (value - now) < -slack => Outcome::Worse,
        Some(now) if toward * (value - now) > slack => Outcome::Better,
        Some(_) => Outcome::Short,
    }
}

pub fn run(root: &Path, rest: &[&str]) -> Result<(), String> {
    let arg = |name: &str| rest.iter().position(|a| *a == name).and_then(|i| rest.get(i + 1)).copied();
    let record = match rest.iter().position(|a| *a == "--record") {
        Some(_) => Some(arg("--record").ok_or("--record needs a reason: --record \"why the numbers moved\"")?.to_string()),
        None => None,
    };
    let only = arg("--only");
    let scans_dir = arg("--scans").map(PathBuf::from).or_else(|| std::env::var_os("SOLIDCRAFT_SCANS").map(PathBuf::from));
    let cli: Vec<String> = match arg("--cli") {
        Some(path) => vec![path.to_string()],
        None => {
            let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
            vec![cargo, "run".into(), "-q".into(), "--profile".into(), "ci".into(), "-p".into(), "solidcraft-cli".into(), "--".into()]
        }
    };

    let manifest_path = root.join(MANIFEST);
    let text = std::fs::read_to_string(&manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let manifest: Manifest = toml::from_str(&text).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let scans: BTreeMap<&str, &Scan> = manifest.scan.iter().map(|s| (s.name.as_str(), s)).collect();
    for job in &manifest.job {
        if !scans.contains_key(job.scan.as_str()) {
            return Err(format!("{}: unknown scan '{}'", job.name, job.scan));
        }
        if let Some(c) = job.check.iter().find(|c| c.at_least.is_some() && c.at_most.is_some()) {
            return Err(format!("{}: check '{}' takes at_least or at_most, not both", job.name, c.what));
        }
    }
    let work = root.join(WORK_DIR);
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;

    // A scan is hashed once, however many jobs use it: `Err` says why its jobs do not run.
    let mut found: BTreeMap<&str, Result<PathBuf, String>> = BTreeMap::new();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut failed: Vec<String> = Vec::new();
    let mut measured: BTreeMap<(String, usize), f64> = BTreeMap::new();
    for job in &manifest.job {
        if only.is_some_and(|o| o != job.name) {
            continue;
        }
        let Some(steps) = &job.steps else {
            println!("  no script  {}", job.name);
            *counts.entry("no script").or_default() += 1;
            continue;
        };
        let scan = scans[job.scan.as_str()];
        let file = found.entry(scan.name.as_str()).or_insert_with(|| locate(scans_dir.as_deref(), scan));
        let file = match file {
            Ok(file) => file.clone(),
            Err(why) => {
                println!("  not run    {} ({why})", job.name);
                *counts.entry("not run").or_default() += 1;
                continue;
            }
        };
        let started = Instant::now();
        let results = match run_steps(&cli, &work, job, steps, &file) {
            Ok(results) => results,
            Err(e) => {
                println!("  FAIL       {}: {e}", job.name);
                failed.push(format!("{}: {e}", job.name));
                continue;
            }
        };
        println!("  ran        {} ({:.0} s)", job.name, started.elapsed().as_secs_f64());
        for (index, check) in job.check.iter().enumerate() {
            let Some(value) = results.get(check.step).and_then(|r| r.pointer(&check.value)).and_then(number) else {
                println!("    FAIL     {}: step {} has no number at {}", check.what, check.step, check.value);
                failed.push(format!("{}: {}: step {} has no number at {}", job.name, check.what, check.step, check.value));
                continue;
            };
            measured.insert((job.name.clone(), index), value);
            let outcome = judge(check, value);
            let target = check
                .at_least
                .map(|t| format!("at least {t}"))
                .or_else(|| check.at_most.map(|t| format!("at most {t}")))
                .unwrap_or_else(|| "no target".into());
            let was = check.now.map_or(String::new(), |now| format!(", recorded {now}"));
            let label = match outcome {
                Outcome::Met => "met",
                Outcome::Short => "short",
                Outcome::Better => "better",
                Outcome::Worse => "WORSE",
                Outcome::Unrecorded => "unrecorded",
                Outcome::Record => "record",
            };
            println!("    {label:<10} {}: {value:.4} ({target}{was})", check.what);
            *counts.entry(label).or_default() += 1;
            if outcome == Outcome::Worse {
                failed.push(format!("{}: {}: {value:.4} is worse than the {} recorded", job.name, check.what, check.now.unwrap_or(f64::NAN)));
            }
        }
    }

    if let Some(reason) = &record {
        let rewritten = rewrite_now(&text, &measured, &stamp(reason));
        std::fs::write(&manifest_path, rewritten).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        println!("scan-jobs: recorded {} checks ({reason})", measured.len());
    }
    let count = |label: &str| counts.get(label).copied().unwrap_or(0);
    println!(
        "scan-jobs: checks: {} met, {} short, {} better, {} worse, {} unrecorded, {} records; jobs: {} not run, {} with no script, {} failed",
        count("met"),
        count("short"),
        count("better"),
        count("WORSE"),
        count("unrecorded"),
        count("record"),
        count("not run"),
        count("no script"),
        failed.len()
    );
    if scans_dir.is_none() {
        println!("  no scans folder: give --scans DIR or set SOLIDCRAFT_SCANS (tests/scan-jobs.toml says where each scan comes from)");
    }
    // Recording is how a known worse value is accepted, with its reason in the manifest.
    if !failed.is_empty() && record.is_none() {
        for f in &failed {
            println!("  FAIL {f}");
        }
        return Err(format!("scan-jobs: {} failure(s)", failed.len()));
    }
    Ok(())
}

/// A reply's value as a number: a number, or a yes or no as 1 or 0.
fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_bool().map(|b| if b { 1.0 } else { 0.0 }))
}

/// The scan's file under the scans folder, at the hash the manifest pins.
fn locate(scans_dir: Option<&Path>, scan: &Scan) -> Result<PathBuf, String> {
    let dir = scans_dir.ok_or("no scans folder")?;
    let file =
        scan.paths.iter().map(|p| dir.join(p)).find(|p| p.is_file()).ok_or_else(|| format!("scan '{}' is not in {}", scan.name, dir.display()))?;
    let actual = sha256_file(&file)?;
    if !actual.eq_ignore_ascii_case(&scan.sha256) {
        return Err(format!("scan '{}' has changed: its hash is {actual}", scan.name));
    }
    Ok(file)
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The job's script run headless on the scan: each step's reply. `Err` when the run fails, a step
/// is refused, or it takes longer than the job allows.
fn run_steps(cli: &[String], work: &Path, job: &Job, steps: &str, scan: &Path) -> Result<Vec<Value>, String> {
    // The path goes in as a JSON string's contents: backslashes and quotes escaped.
    let path = serde_json::to_string(&scan.display().to_string()).map_err(|e| e.to_string())?;
    let script_text = steps.replace("{scan}", path.trim_matches('"'));
    let parsed: Value = serde_json::from_str(&script_text).map_err(|e| format!("steps are not JSON: {e}"))?;
    let script = work.join(format!("{}.json", job.name));
    let out = work.join(format!("{}.out.json", job.name));
    let _ = std::fs::remove_file(&out);
    std::fs::write(&script, serde_json::to_string_pretty(&parsed).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", script.display()))?;
    let mut cmd = Command::new(&cli[0]);
    cmd.args(&cli[1..]).arg("run").arg(&script).args(["--results", "--quiet", "--json-out"]).arg(&out).stdout(Stdio::null()).stderr(Stdio::piped());
    let started = Instant::now();
    let mut child = cmd.spawn().map_err(|e| format!("{}: failed to spawn: {e}", cli.join(" ")))?;
    let limit = Duration::from_secs(job.seconds_max.unwrap_or(DEFAULT_SECONDS_MAX));
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("took over {} s", limit.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let raw = std::fs::read_to_string(&out).unwrap_or_default();
    let results: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    // A refused step stops the run: the file then holds the replies before it and the error.
    if let Some(error) = results.get("error") {
        return Err(format!("a step was refused: {}", error.to_string().chars().take(400).collect::<String>()));
    }
    if !status.success() {
        let stderr = child.stderr.take().map_or(String::new(), |mut e| {
            let mut t = String::new();
            let _ = e.read_to_string(&mut t);
            t.trim().chars().take(400).collect()
        });
        return Err(format!("the run failed ({status}): {stderr}"));
    }
    results.as_array().cloned().ok_or_else(|| format!("{} holds no replies", out.display()))
}

/// `"<UTC date>: <reason>"`, as the manifest keeps beside a recorded value.
fn stamp(reason: &str) -> String {
    let days = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}: {}", reason.replace('"', "'"))
}

/// The manifest with each measured check's `now` and `recorded` lines replaced (or added at the
/// end of its block). Everything else, comments included, stays as written.
fn rewrite_now(text: &str, measured: &BTreeMap<(String, usize), f64>, stamp: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_job = false;
    let mut job: Option<String> = None;
    let mut check: Option<usize> = None;
    let mut pending: Option<f64> = None;
    let flush = |out: &mut Vec<String>, pending: &mut Option<f64>| {
        if let Some(value) = pending.take() {
            // Before the blank lines and comments that end the block (a comment there heads the
            // next block).
            let at = out.iter().rposition(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).map_or(out.len(), |i| i + 1);
            out.insert(at, format!("recorded = \"{stamp}\""));
            out.insert(at, format!("now = {}", (value * 1e4).round() / 1e4));
        }
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed == "[[job]]" {
            flush(&mut out, &mut pending);
            (in_job, job, check) = (true, None, None);
        } else if trimmed == "[[job.check]]" {
            flush(&mut out, &mut pending);
            let index = check.map_or(0, |i| i + 1);
            check = Some(index);
            pending = job.as_ref().and_then(|name| measured.get(&(name.clone(), index))).copied();
        } else if trimmed.starts_with("[[") {
            flush(&mut out, &mut pending);
            (in_job, job, check) = (false, None, None);
        } else if in_job && check.is_none() && job.is_none() && trimmed.starts_with("name") {
            job = trimmed.split_once('=').map(|(_, v)| v.trim().trim_matches('"').to_string());
        } else if pending.is_some() && (trimmed.starts_with("now ") || trimmed.starts_with("now=") || trimmed.starts_with("recorded")) {
            continue;
        }
        out.push(line.to_string());
    }
    flush(&mut out, &mut pending);
    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(at_least: Option<f64>, at_most: Option<f64>, now: Option<f64>) -> Check {
        Check { what: String::new(), step: 0, value: String::new(), at_least, at_most, now, slack: None }
    }

    #[test]
    fn a_check_is_met_short_better_or_worse_against_its_target_and_what_was_recorded() {
        let share = check(Some(0.95), None, Some(0.835));
        assert_eq!(judge(&share, 0.96), Outcome::Met);
        assert_eq!(judge(&share, 0.84), Outcome::Short, "within the slack of what was recorded");
        assert_eq!(judge(&share, 0.90), Outcome::Better);
        assert_eq!(judge(&share, 0.80), Outcome::Worse);
        // Smaller is better with at_most.
        let layered = check(None, Some(0.1), Some(0.3));
        assert_eq!(judge(&layered, 0.05), Outcome::Met);
        assert_eq!(judge(&layered, 0.5), Outcome::Worse);
        assert_eq!(judge(&layered, 0.2), Outcome::Better);
        // Recorded as met, now short of the target: worse, however little.
        assert_eq!(judge(&check(Some(0.95), None, Some(0.972)), 0.949), Outcome::Worse);
        // Nothing recorded yet: short of the target is not judged.
        assert_eq!(judge(&check(Some(0.95), None, None), 0.5), Outcome::Unrecorded);
        // No target: a record, whatever it was and is.
        assert_eq!(judge(&check(None, None, Some(0.6)), 0.1), Outcome::Record);
        assert_eq!(judge(&check(None, None, None), 0.9), Outcome::Record);
    }

    #[test]
    fn recording_replaces_each_measured_checks_value_and_leaves_the_rest() {
        let text = "# heading\n[[scan]]\nname = \"s\"\n\n[[job]]\nname = \"a\"\nscan = \"s\"\n[[job.check]]\nwhat = \"one\"\nat_least = 0.9\nnow = 0.5\nrecorded = \"old\"\n\n[[job.check]]\nwhat = \"two\"\nat_most = 0.1\n\n# about b\n[[job]]\nname = \"b\"\n[[job.check]]\nwhat = \"three\"\nnow = 0.7\n";
        let measured = BTreeMap::from([(("a".to_string(), 0), 0.61234), (("a".to_string(), 1), 0.05)]);
        let got = rewrite_now(text, &measured, "2026-12-01: why");
        let want = "# heading\n[[scan]]\nname = \"s\"\n\n[[job]]\nname = \"a\"\nscan = \"s\"\n[[job.check]]\nwhat = \"one\"\nat_least = 0.9\nnow = 0.6123\nrecorded = \"2026-12-01: why\"\n\n[[job.check]]\nwhat = \"two\"\nat_most = 0.1\nnow = 0.05\nrecorded = \"2026-12-01: why\"\n\n# about b\n[[job]]\nname = \"b\"\n[[job.check]]\nwhat = \"three\"\nnow = 0.7\n";
        assert_eq!(got, want);
    }
}
