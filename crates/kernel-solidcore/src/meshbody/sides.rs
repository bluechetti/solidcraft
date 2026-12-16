//! A mesh's sides: every side by its ends, sorted, for the shared sides, closed meshes and one winding.

use super::*;

/// The top bit of a side's place in [`sorted_sides`]: set when the side runs from its lower end.
/// The place itself, `3 * triangle + k`, stays below it.
pub(super) const FROM_LOWER: u32 = 1 << 31;
const _: () = assert!(3 * MAX_TRIANGLES < FROM_LOWER as usize);

/// Every side of every triangle by its ends, lower first, with where it is (`3 * triangle + k`,
/// side `k` running from corner `k` to the next, with [`FROM_LOWER`] when it runs from the lower
/// end); sorted, so the sides that triangles share lie next to one another. A sort of 12 bytes a
/// side rather than a map of the triangles at each side, whose small lists took gigabytes for a
/// 28-million-triangle scan.
pub(super) fn sorted_sides(triangles: &[[u32; 3]]) -> Vec<(u32, u32, u32)> {
    let mut sides = Vec::with_capacity(triangles.len().saturating_mul(3));
    for (i, t) in triangles.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if let Ok(at) = u32::try_from(3 * i + k)
                && at < FROM_LOWER
            {
                sides.push((a.min(b), a.max(b), if a < b { at | FROM_LOWER } else { at }));
            }
        }
    }
    crate::par::sort_unstable(&mut sides);
    sides
}

/// Wind every connected piece one way: a triangle that runs a side in the same direction as
/// its neighbour is turned over (files with stray inverted facets). Sides shared by more than
/// two triangles are left alone. Says whether the mesh is closed as it is then wound: every side
/// shared by exactly two triangles that run it opposite ways (`is_closed`, told from the sides
/// already paired here: a sort of a scan's sides takes a good part of its import).
pub(super) fn unify_winding(m: &mut TriMesh) -> bool {
    let n = m.triangles.len();
    // The side across each side: the other triangle's, where exactly two triangles share it.
    let mut across = vec![u32::MAX; n.saturating_mul(3)];
    let mut in_pairs = n > 0;
    for group in sorted_sides(&m.triangles).chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
        in_pairs &= group.len() == 2;
        if let [(_, _, s), (_, _, r)] = group {
            let (s, r) = (s & !FROM_LOWER, r & !FROM_LOWER);
            if let Some(x) = across.get_mut(s as usize) {
                *x = r;
            }
            if let Some(x) = across.get_mut(r as usize) {
                *x = s;
            }
        }
    }
    // Each piece walked from its first triangle, which keeps its winding: a neighbour that runs
    // the side they share the way the triangle it was reached from runs it is turned over. The
    // turns are kept aside and made at the end, so `across` still names the file's sides.
    let side = |t: &[u32; 3], k: usize| (t[k], t[(k + 1) % 3]);
    let mut turned = vec![false; n];
    let mut done = vec![false; n];
    let mut piece: Vec<u32> = Vec::new();
    for start in 0..n {
        if done.get(start).copied().unwrap_or(true) {
            continue;
        }
        if let Some(d) = done.get_mut(start) {
            *d = true;
        }
        let mut stack = vec![start];
        piece.clear();
        while let Some(i) = stack.pop() {
            piece.push(i as u32);
            let (Some(t), Some(&flip)) = (m.triangles.get(i).copied(), turned.get(i)) else { continue };
            // The sides in the order the triangle runs them as it is now.
            let order = if flip { [2, 1, 0] } else { [0, 1, 2] };
            for k in order {
                let Some(&s) = across.get(3 * i + k) else { continue };
                let (j, kj) = (s as usize / 3, s as usize % 3);
                if s == u32::MAX || done.get(j).copied().unwrap_or(true) {
                    continue;
                }
                let Some(u) = m.triangles.get(j) else { continue };
                if let Some(d) = done.get_mut(j) {
                    *d = true;
                }
                if let Some(x) = turned.get_mut(j) {
                    *x = flip ^ (side(&t, k) == side(u, kj));
                }
                stack.push(j);
            }
        }
        // The winding that keeps the most of the file's triangles on the piece (upstream's
        // `orient_like_source`, v0.58.0): a cavity whose first triangle was the stray one is
        // not turned inside out. An even split keeps the first triangle's.
        let turns = piece.iter().filter(|&&i| turned.get(i as usize).copied().unwrap_or(false)).count();
        if turns > piece.len() / 2 {
            for &i in &piece {
                if let Some(x) = turned.get_mut(i as usize) {
                    *x = !*x;
                }
            }
        }
    }
    // The ends of side `s` in the order its triangle runs them once turned.
    let runs = |s: usize| {
        let (a, b) = m.triangles.get(s / 3).map_or((u32::MAX, u32::MAX), |t| side(t, s % 3));
        if turned.get(s / 3).copied().unwrap_or(false) { (b, a) } else { (a, b) }
    };
    let closed = in_pairs
        && across.iter().enumerate().all(|(s, &r)| {
            let ((a, b), (c, d)) = (runs(s), runs(r as usize));
            r != u32::MAX && (a, b) == (d, c)
        });
    for (i, (t, turn)) in m.triangles.iter_mut().zip(turned).enumerate() {
        if turn {
            t.swap(1, 2);
            if let Some(n) = m.corner_normals.get_mut(i) {
                n.swap(1, 2);
            }
        }
    }
    closed
}

/// Distinct undirected triangle sides.
pub(crate) fn edge_count(triangles: &[[u32; 3]]) -> usize {
    sorted_sides(triangles).chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)).count()
}

/// Every triangle side is shared by exactly two triangles in opposite directions: what
/// [`Body::is_closed_mesh`] keeps, worked out afresh to check it.
#[cfg(test)]
pub(super) fn is_closed(triangles: &[[u32; 3]]) -> bool {
    sorted_sides(triangles).chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)).all(|g| matches!(g, [(_, _, p), (_, _, q)] if (p ^ q) & FROM_LOWER != 0))
}
