//! The browser's stand-in for [`sandbox`](super::sandbox): the Python interpreter (monty) does not
//! build for wasm32-unknown-unknown (its hasher wants a random source the browser target lacks),
//! and there are no worker processes to run it in, so script mode answers that it is not here.

use serde_json::Value;
use std::path::Path;

/// A script's step time limit, as on the desktop.
pub const STEP_SECONDS: u64 = 30;

/// What the agent asked for.
pub enum Job {
    /// The agent's script; `fresh` (true or a name) starts a new design first.
    Run { code: String, fresh: Value },
    /// The outline of the design (the `design` tool).
    Design,
}

/// The reply text, and whether the script ended in an error.
#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub text: String,
    pub error: bool,
}

/// Calls a SolidCraft tool for the script.
pub type Host<'a> = dyn FnMut(&str, &str) -> Result<String, String> + 'a;

fn unavailable() -> Outcome {
    Outcome { text: "script mode is not available in the browser: use the usual tools (--no-scx)".into(), error: true }
}

/// Refuses: no interpreter here.
pub fn execute(_job: &Job, _host: &mut Host<'_>) -> Outcome {
    unavailable()
}

/// Refuses: no worker processes here.
pub fn in_worker(_program: &Path, _job: &Job, _host: &mut Host<'_>) -> Outcome {
    unavailable()
}
