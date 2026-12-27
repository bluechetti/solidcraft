//! Fork: the volume a boolean's check (`ops::volumes_possible_kept`) compares, read off
//! SMLib's own result while the boolean still holds it. The check measured the result again from
//! its record: it made the result's SMLib form a second time to integrate its mass properties and
//! exact box (rim-whole on the Pro, 2026-12-14: 31 s over its 14 booleans, 16.8 s of it remaking
//! forms). Both are taken here off the result in hand, the box kept for the result as the full
//! measure kept it.
//!
//! The check's verdict stays the one the full measure gives: a volume read here decides only where
//! it is far from every bound the check compares against ([`decides`]); nearer, the check
//! measures as before. Volumes read here are kept apart from the body's own measured volume
//! ([`crate::Body::volume_at`]), so every measure a user or a later step reads is unchanged.

use std::sync::{Arc, Mutex, Weak};

use crate::Body;

/// The volume cell a body shares with its clones and rigid copies ([`Body`]'s `volume`).
type Cell = Mutex<Option<(u64, f64)>>;

thread_local! {
    /// The SMLib result of the boolean running on this thread, from [`keep`] to [`take`].
    static KEPT: std::cell::RefCell<Option<solidcraft_smlib::Brep>> = const { std::cell::RefCell::new(None) };
}

/// Results' volumes read here, by their bodies' volume cells: the result of one boolean is an
/// operand of the next one in a chain (a rim's spokes cut one after another), and its volume was
/// what the full measure left behind for it. A few at most are needed.
static READ: Mutex<Vec<(Weak<Cell>, f64)>> = Mutex::new(Vec::new());
const READ_MOST: usize = 16;

/// How near a bound, as a share of the operands' volumes together, a volume read here leaves the
/// verdict to the full measure. Read here and measured in full, a volume differs by about 1e-9 of
/// itself (rim-whole, 2026-12-14: 8.4e-10 at most), a thousandth of this.
const NEAR: f64 = 1e-6;

/// The SMLib boolean's result, kept for its volume until [`take`] (the boolean on this thread).
pub(crate) fn keep(result: solidcraft_smlib::Brep) {
    KEPT.with(|k| *k.borrow_mut() = Some(result));
}

/// What [`keep`] left on this thread, cleared: before a boolean, so nothing of another stays.
pub(crate) fn take() -> Option<solidcraft_smlib::Brep> {
    KEPT.with(|k| k.borrow_mut().take())
}

/// The full measure's volume of `body` where it was measured (a rough one, [`crate::body::ROUGH`],
/// does not count), else one read here for it.
pub(crate) fn known(body: &Body) -> Option<f64> {
    let cell = body.volume.as_ref()?;
    if let Some((0, v)) = cell.lock().ok().and_then(|c| *c) {
        return Some(v);
    }
    let read = READ.lock().ok()?;
    read.iter().find(|(w, _)| w.upgrade().is_some_and(|c| Arc::ptr_eq(&c, cell))).map(|(_, v)| *v)
}

fn remember(body: &Body, volume: f64) {
    let (Some(cell), Ok(mut read)) = (body.volume.as_ref(), READ.lock()) else { return };
    read.retain(|(w, _)| w.strong_count() > 0);
    if read.len() >= READ_MOST {
        read.remove(0);
    }
    read.push((Arc::downgrade(cell), volume));
}

/// The check's verdict from volumes in hand: `Some(wrong)` where the result's volume read off
/// `kept` and the operands' known volumes put it farther than [`NEAR`] from every bound, else
/// `None` (the check then measures in full, as before). An operand with no volume known yet is
/// measured in full here, as the check does.
pub(crate) fn decides(a: &Body, b: &Body, op: crate::BoolOp, r: &Body, kept: Option<&solidcraft_smlib::Brep>) -> Option<bool> {
    // Volume and exact box in one pass, as the full measure takes them: later steps ask the
    // result's box (a pattern's, an extrude's), and made apart it cost what this saves
    // (rim-whole, 2026-12-14: 16.6 s of boxes, each remaking the result's form).
    let (mass, bounds) = kept?.mass_properties_and_bounds(solidcraft_smlib::MEASURE_ACCURACY).ok()?;
    if let Some((lo, hi)) = bounds {
        r.remember_exact_bounds(solidcraft_geom::Aabb3 { min: crate::body::v3(lo), max: crate::body::v3(hi) });
    }
    let vr = Some(mass.volume).filter(|v| v.is_finite())?;
    let operand = |x: &Body| known(x).or_else(|| x.volume_at(0.0)).filter(|v| v.is_finite() && *v > 0.0);
    let (va, vb) = (operand(a)?, operand(b)?);
    let (slack, wrong, bounds) = crate::ops::volume_bounds(va, vb, op, Some(vr));
    if bounds.iter().any(|bound| (vr - bound).abs() <= NEAR * (va + vb)) || slack <= 0.0 {
        return None;
    }
    remember(r, vr);
    Some(wrong)
}
