//! Welding a mesh's points: the fork's threaded weld, in shares of the points by their hash.

use super::*;

/// Exactly coincident vertices merged, first come first: the positions kept and every triangle's
/// corners in them (a degenerate triangle too). A design keeps an imported mesh welded so (an STL
/// file gives every triangle its own three corners); [`mesh_body`] merges the same way, so the
/// body is the same either way.
pub fn weld_exact(positions: &[Vec3], triangles: &[[u32; 3]]) -> Result<(Vec<Vec3>, Vec<[u32; 3]>)> {
    weld(|i| positions.get(i).copied().unwrap_or(Vec3::ZERO), positions.len(), triangles)
}

/// [`weld_exact`] of `count` points read through `point` (the `i`th): for a file whose points are
/// another type, so that no copy of every corner is made first (an STL of 92 million triangles
/// gave 276 million corners, 6.6 GB as `Vec3`, before welding took them to 46 million).
pub fn weld_exact_with(point: impl Fn(usize) -> Vec3 + Sync, count: usize, triangles: &[[u32; 3]]) -> Result<(Vec<Vec3>, Vec<[u32; 3]>)> {
    weld(point, count, triangles)
}

/// A vertex's coordinates bit for bit, -0 as 0: the key exactly coincident vertices share.
pub(super) fn bits(p: Vec3) -> [u64; 3] {
    [(p.x + 0.0).to_bits(), (p.y + 0.0).to_bits(), (p.z + 0.0).to_bits()]
}

/// [`weld_exact`] of `count` points (`point(i)` the `i`th): each point's first copy kept, in
/// order, and every triangle's corners in the points kept. The points are shared among threads
/// by their hash, each finding the copies among its own (a scan's 14 million points took over a
/// second in one table); a stored scan, already welded, has none, and its points are kept as
/// they are. Each point's slot says the point it copies, then where that one is kept.
pub(super) fn weld(point: impl Fn(usize) -> Vec3 + Sync, count: usize, triangles: &[[u32; 3]]) -> Result<(Vec<Vec3>, Vec<[u32; 3]>)> {
    weld_mapped(&point, count, triangles).map(|(points, triangles, _)| (points, triangles))
}

/// [`weld`], with where each point went (`None`: nothing was merged, each stays where it is).
#[allow(clippy::type_complexity)]
pub(super) fn weld_mapped(
    point: &(impl Fn(usize) -> Vec3 + Sync),
    count: usize,
    triangles: &[[u32; 3]],
) -> Result<(Vec<Vec3>, Vec<[u32; 3]>, Option<Vec<u32>>)> {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    if u32::try_from(count).is_err() {
        return Err(KernelError::Invalid("too many vertices".into()));
    }
    let first: Vec<AtomicU32> = (0..count as u32).map(AtomicU32::new).collect();
    let copied = AtomicBool::new(false);
    let shard_of = |p: Vec3| {
        let [x, y, z] = bits(p);
        (x ^ y.rotate_left(21) ^ z.rotate_left(42)).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (64 - WELD_SHARDS.trailing_zeros())
    };
    let find = |&shard: &u64| {
        let mut seen: HashMap<[u64; 3], u32> = HashMap::new();
        for i in 0..count {
            let p = point(i);
            if shard_of(p) != shard {
                continue;
            }
            let at = *seen.entry(bits(p)).or_insert(i as u32);
            if at as usize != i {
                if let Some(slot) = first.get(i) {
                    slot.store(at, Relaxed);
                }
                copied.store(true, Relaxed);
            }
        }
    };
    let shards: Vec<u64> = (0..WELD_SHARDS).collect();
    for (shard, done) in shards.iter().zip(crate::par::map("mesh weld", &shards, true, |s| {
        find(s);
        Ok(())
    })) {
        if done.is_err() {
            find(shard);
        }
    }
    if !copied.load(Relaxed) {
        let n = count as u32;
        let triangles =
            triangles.iter().map(|t| if t.iter().all(|&i| i < n) { Ok(*t) } else { Err(missing_vertex()) }).collect::<Result<Vec<_>>>()?;
        return Ok(((0..count).map(point).collect(), triangles, None));
    }
    // Each point's slot to where its first copy is kept (an earlier point's slot already says).
    let mut kept = Vec::new();
    for (i, slot) in first.iter().enumerate() {
        let at = slot.load(Relaxed) as usize;
        let place = if at == i {
            kept.push(point(i));
            (kept.len() - 1) as u32
        } else {
            first.get(at).map_or(0, |s| s.load(Relaxed))
        };
        slot.store(place, Relaxed);
    }
    let corner = |i: u32| first.get(i as usize).map(|s| s.load(Relaxed)).ok_or_else(missing_vertex);
    let triangles = triangles.iter().map(|t| Ok([corner(t[0])?, corner(t[1])?, corner(t[2])?])).collect::<Result<Vec<_>>>()?;
    let remap = first.iter().map(|s| s.load(Relaxed)).collect();
    Ok((kept, triangles, Some(remap)))
}

/// How many threads' shares [`weld`] cuts the points into (a power of two: the top bits of the
/// hash pick the share).
pub(super) const WELD_SHARDS: u64 = 32;
const _: () = assert!(WELD_SHARDS.is_power_of_two());
