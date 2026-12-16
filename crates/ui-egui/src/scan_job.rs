//! Scan-tab previews on a large scan, worked out beside the window. A Free Form's fit, Fit Patches'
//! patches and Flat Template's outline each look over the scan; on a scan of millions of triangles
//! that takes long enough to stop the window, so past [`LARGE`] triangles the work runs on a copy of
//! the session on a worker, the previous preview stays drawn while it works, and the dialog says
//! Refining… until the new one arrives. A result for values that have since changed is dropped. The
//! preview itself already works from a thinned sample of the scan (a few thousand to forty thousand
//! points), so what is worked out beside the window is the look over the whole scan for those
//! points. In the browser, or where no thread can start, the work is done here, as before.
//!
//! A preview that values typed since have superseded is let go: a dialog drops its [`Job`], which
//! marks it superseded. A superseded worker that has not begun never begins, one that has begun
//! hands back nothing (and work that can stop early polls [`superseded`]). Each kind of preview
//! (each place that calls [`spawn`]) has one lane, so at most one of its workers works at a time;
//! one started while the last is still working, or within [`SETTLE`] of it (typing "12.5" is four
//! edits), first waits [`SETTLE`], and is let go unbegun if a newer edit comes meanwhile. The
//! dialog keeps drawing its last result until the new one is handed back.

#[cfg(not(target_arch = "wasm32"))]
use std::any::TypeId;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use solidcraft_engine::Session;

use crate::SolveApp;

/// The triangles from which a preview is worked out beside the window.
pub(crate) const LARGE: usize = 300_000;

thread_local! {
    /// For tests: treat every scan as large.
    static FORCED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Treat every scan as large (tests only).
#[cfg(test)]
pub(crate) fn force(on: bool) {
    FORCED.with(|f| f.set(on));
}

/// Holds back what the workers started from this thread work out until [`Gate::open`] (tests
/// only): a test sees the work under way however fast it is done.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct Gate(std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>);

#[cfg(test)]
impl Gate {
    /// Lets every held worker's result through, and those started after.
    pub(crate) fn open(&self) {
        let (open, wake) = &*self.0;
        if let Ok(mut o) = open.lock() {
            *o = true;
        }
        wake.notify_all();
    }

    /// Waits until the gate is open, a minute at most (a test that never opens it fails on its
    /// own assertions rather than hanging).
    fn wait(&self) {
        let (open, wake) = &*self.0;
        let Ok(o) = open.lock() else { return };
        let _ = wake.wait_timeout_while(o, std::time::Duration::from_secs(60), |o| !*o);
    }
}

#[cfg(test)]
thread_local! {
    static GATE: std::cell::RefCell<Option<Gate>> = const { std::cell::RefCell::new(None) };
}

/// A gate the workers started from this thread wait at before handing back their result (tests
/// only).
#[cfg(test)]
pub(crate) fn hold() -> Gate {
    let gate = Gate::default();
    GATE.with(|g| *g.borrow_mut() = Some(gate.clone()));
    gate
}

/// The most triangles any scan (mesh body) of the design has.
pub(crate) fn biggest_scan(app: &SolveApp) -> usize {
    app.session.model.state().bodies.iter().filter_map(|b| b.body.kept_mesh()).map(|m| m.triangles.len()).max().unwrap_or(0)
}

/// Whether previews are worked out beside the window now.
pub(crate) fn beside_window(app: &SolveApp) -> bool {
    cfg!(not(target_arch = "wasm32")) && (FORCED.with(std::cell::Cell::get) || biggest_scan(app) > LARGE)
}

/// How long a preview started hard on the heels of the last one waits before it begins: a newer
/// edit in that time lets it go unbegun.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) const SETTLE: Duration = Duration::from_millis(150);

/// What a job's worker and its dialog share.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Debug, Default)]
pub(crate) struct Flags {
    /// The dialog has let the job go (a newer one took its place, or the dialog closed).
    superseded: AtomicBool,
    /// The worker began the work.
    worked: AtomicBool,
    /// The worker handed its result back.
    delivered: AtomicBool,
    /// The worker is done, with or without a result.
    finished: AtomicBool,
}

#[cfg(test)]
impl Flags {
    pub(crate) fn superseded(&self) -> bool {
        self.superseded.load(Ordering::Acquire)
    }
    pub(crate) fn worked(&self) -> bool {
        self.worked.load(Ordering::Acquire)
    }
    pub(crate) fn delivered(&self) -> bool {
        self.delivered.load(Ordering::Acquire)
    }
    pub(crate) fn finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }
}

/// One kind of preview's workers: one works at a time, and the last one started.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct Lane {
    working: Mutex<()>,
    last: Mutex<Option<(Instant, Arc<Flags>)>>,
}

/// The lanes, one per place that calls [`spawn`] (each passes work of a type of its own) and thread
/// that calls it. In the app every preview is started from the window thread, so this is a lane per
/// place, as it was. Tests run side by side on threads of their own, each with its own app: keyed
/// by the place alone, two tests' previews of one kind shared a lane and waited on each other, a
/// worker held at one test's gate ([`hold`]) keeping the lane from the other's, which then ran out
/// of its time (Free Form's and Denoise's dialog tests, failing only in the full run; 2026-12-12).
#[cfg(not(target_arch = "wasm32"))]
static LANES: LazyLock<Mutex<HashMap<(TypeId, std::thread::ThreadId), Arc<Lane>>>> = LazyLock::new(Mutex::default);

#[cfg(not(target_arch = "wasm32"))]
fn lane(of: TypeId) -> Arc<Lane> {
    // A lane stays once made (it keeps when its last preview began, for the settle): a few
    // per kind of preview in the app, one per test thread and kind in a test run.
    LANES.lock().unwrap_or_else(PoisonError::into_inner).entry((of, std::thread::current().id())).or_default().clone()
}

thread_local! {
    /// The job a worker thread works for.
    static WORKING_FOR: std::cell::RefCell<Option<Arc<Flags>>> = const { std::cell::RefCell::new(None) };
}

/// On a worker: whether the dialog has let this job go, so the work can stop early (its result
/// would go nowhere). Always false on the window thread.
pub(crate) fn superseded() -> bool {
    WORKING_FOR.with(|f| f.borrow().as_ref().is_some_and(|f| f.superseded.load(Ordering::Acquire)))
}

/// Marks the worker done however it ends.
#[cfg(not(target_arch = "wasm32"))]
struct Finished(Arc<Flags>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Finished {
    fn drop(&mut self) {
        self.0.finished.store(true, Ordering::Release);
    }
}

/// A preview being worked out for the values `key`. Dropped, it is superseded.
#[derive(Debug)]
pub(crate) struct Job<K, T> {
    pub key: K,
    done: std::sync::Mutex<Receiver<T>>,
    flags: Arc<Flags>,
}

impl<K, T> Drop for Job<K, T> {
    fn drop(&mut self) {
        self.flags.superseded.store(true, Ordering::Release);
    }
}

/// What [`Job::poll`] found.
pub(crate) enum Poll<T> {
    Working,
    Done(T),
    /// The worker is gone without a result.
    Lost,
}

impl<K, T> Job<K, T> {
    pub(crate) fn poll(&self) -> Poll<T> {
        let Ok(done) = self.done.lock() else { return Poll::Lost };
        match done.try_recv() {
            Ok(t) => Poll::Done(t),
            Err(TryRecvError::Empty) => Poll::Working,
            Err(TryRecvError::Disconnected) => Poll::Lost,
        }
    }

    /// What the worker has done so far (tests only).
    #[cfg(test)]
    pub(crate) fn flags(&self) -> Arc<Flags> {
        self.flags.clone()
    }
}

/// Start `work` on a copy of the session beside the window for the values `key`. `None` where no
/// thread can start: the caller does the work itself. The work waits its turn in its lane (and
/// [`SETTLE`] first when it follows the last one closely); dropping the job lets it go.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn<K, T: Send + 'static, F: FnOnce(&Session) -> T + Send + 'static>(app: &SolveApp, key: K, work: F) -> Option<Job<K, T>> {
    let lane = lane(TypeId::of::<F>());
    let flags = Arc::new(Flags::default());
    let settle = {
        let mut last = lane.last.lock().unwrap_or_else(PoisonError::into_inner);
        let close = last.as_ref().is_some_and(|(at, before)| at.elapsed() < SETTLE || !before.finished.load(Ordering::Acquire));
        *last = Some((Instant::now(), flags.clone()));
        close
    };
    let copy = app.session.scratch();
    let (tx, rx) = std::sync::mpsc::channel();
    #[cfg(test)]
    let gate = GATE.with(|g| g.borrow().clone());
    let shared = flags.clone();
    let started = std::thread::Builder::new().name("scan-preview".into()).spawn(move || {
        let flags = shared;
        let _finished = Finished(flags.clone());
        let gone = || flags.superseded.load(Ordering::Acquire);
        if settle {
            let start = Instant::now();
            while start.elapsed() < SETTLE && !gone() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if gone() {
            return;
        }
        let _turn = lane.working.lock().unwrap_or_else(PoisonError::into_inner);
        if gone() {
            return;
        }
        flags.worked.store(true, Ordering::Release);
        WORKING_FOR.with(|f| *f.borrow_mut() = Some(flags.clone()));
        let made = work(&copy);
        #[cfg(test)]
        if let Some(g) = gate {
            g.wait();
        }
        if gone() {
            return;
        }
        if tx.send(made).is_ok() {
            flags.delivered.store(true, Ordering::Release);
        }
    });
    if started.is_err() {
        // No worker: the next preview of this kind need not wait for this one.
        flags.finished.store(true, Ordering::Release);
        return None;
    }
    Some(Job { key, done: std::sync::Mutex::new(rx), flags })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn<K, T: Send + 'static, F: FnOnce(&Session) -> T + Send + 'static>(_: &SolveApp, _: K, _: F) -> Option<Job<K, T>> {
    None
}

/// The note a dialog shows while a preview is worked out, and the frames to come back for it.
pub(crate) fn refining_note(ui: &mut egui::Ui, id: &'static str) {
    crate::ui_kit::text(ui, solidcraft_ui_text::tr("ui.scan_refining"), crate::ui_kit::Text::Hint(id));
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
}

/// [`refining_note`] in a tool body.
#[cfg_attr(not(test), allow(dead_code, reason = "for the panels still drawn with the kit, as each is ported"))]
pub(crate) fn refining(host: &mut impl crate::dialogs::tool_body::ToolBody, id: &'static str) {
    host.show([crate::tool_form::Field::hint(id, tr!("ui.scan_refining"))]);
    host.request_frame_after(std::time::Duration::from_millis(100));
}

/// What a dialog's preview is for `key`: worked out here on a small scan (as before), else begun
/// beside the window and kept in `pending`. `Some` when the result is to hand (worked out here, or
/// handed back by the worker); `None` while the worker works on it, the dialog drawing its last
/// result meanwhile. A job for other values is let go. Each place that calls this passes a `work`
/// of its own type, so each kind of preview has its own lane.
pub(crate) fn fetch<K, T, F>(app: &SolveApp, pending: &mut Option<Arc<Job<K, T>>>, key: &K, work: F) -> Option<T>
where
    K: PartialEq + Clone,
    T: Send + 'static,
    F: Fn(&Session) -> T + Clone + Send + 'static,
{
    if beside_window(app) {
        if let Some(job) = pending.clone() {
            match job.poll() {
                Poll::Working if job.key == *key => return None,
                Poll::Done(made) if job.key == *key => {
                    *pending = None;
                    return Some(made);
                }
                _ => *pending = None,
            }
        }
        if let Some(job) = spawn(app, key.clone(), work.clone()) {
            *pending = Some(Arc::new(job));
            return None;
        }
    }
    // A small scan, or no thread to work on: here.
    *pending = None;
    Some(work(&app.session))
}
