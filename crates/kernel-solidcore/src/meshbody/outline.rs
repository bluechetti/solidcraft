//! A mesh body's outlines: its open edges and creases, drawn as runs of straight sides.

use super::*;

/// Display lines for an imported triangle mesh: open boundaries, non-manifold sides and
/// creases of at least 30 degrees, unless the creases are a scan's noise ([`noise_creases`]).
/// Worked out once, when the body is made ([`TriMesh::into_kept`]).
pub(crate) fn outlines(positions: &[Vec3], triangles: &[[u32; 3]]) -> Vec<Vec<Vec3>> {
    outlines_in(positions, triangles, OUTLINE_PIECE)
}

/// [`outlines`], the work cut into pieces of `piece` triangles or sides.
pub(super) fn outlines_in(positions: &[Vec3], triangles: &[[u32; 3]], piece: usize) -> Vec<Vec<Vec3>> {
    let piece = piece.max(1);
    let normal = |index: usize| {
        let t = triangles.get(index)?;
        let (a, b, c) = (positions.get(t[0] as usize)?, positions.get(t[1] as usize)?, positions.get(t[2] as usize)?);
        (*b - *a).cross(*c - *a).normalized()
    };
    // Which triangles have an area, worked out on the pool (a scan's tens of millions).
    let pieces: Vec<std::ops::Range<usize>> = (0..triangles.len()).step_by(piece).map(|s| s..(s + piece).min(triangles.len())).collect();
    let flat = |r: &std::ops::Range<usize>| -> Vec<bool> { r.clone().map(|i| normal(i).is_some()).collect() };
    let made = crate::par::map("mesh outlines", &pieces, true, |r| Ok(flat(r)));
    let has_area: Vec<bool> = pieces.iter().zip(made).flat_map(|(r, m)| m.unwrap_or_else(|_| flat(r))).collect();
    // One compact record per side, sorted for deterministic output, instead of a map of
    // separately allocated adjacency lists. Mesh imports already cap the triangle count.
    let mut sides = Vec::with_capacity(triangles.len().saturating_mul(3));
    for ((i, t), area) in triangles.iter().enumerate().zip(&has_area) {
        let Ok(triangle) = u32::try_from(i) else { continue };
        if *area {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                sides.push((a.min(b), a.max(b), triangle));
            }
        }
    }
    drop(has_area);
    crate::par::sort_unstable(&mut sides);
    let cos = 30f64.to_radians().det_cos();
    // Each outline side, in the sorted order, and whether it is a crease: runs of whole sides
    // tried on the pool, joined in order.
    let mut runs: Vec<&[(u32, u32, u32)]> = Vec::new();
    let mut rest = sides.as_slice();
    while !rest.is_empty() {
        let mut end = rest.len().min(piece);
        while end < rest.len() && rest.get(end - 1).map(|s| (s.0, s.1)) == rest.get(end).map(|s| (s.0, s.1)) {
            end += 1;
        }
        let (run, after) = rest.split_at(end);
        runs.push(run);
        rest = after;
    }
    let outlined = |run: &&[(u32, u32, u32)]| -> Vec<(u32, u32, bool)> {
        let mut outline = Vec::new();
        for side in run.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            let Some(&(a, b, _)) = side.first() else { continue };
            let (visible, crease) = match side {
                [(_, _, i), (_, _, j)] => (normal(*i as usize).zip(normal(*j as usize)).is_some_and(|(n, m)| n.dot(m) <= cos), true),
                _ => (true, false),
            };
            if visible && positions.get(a as usize).is_some() && positions.get(b as usize).is_some() {
                outline.push((a, b, crease));
            }
        }
        outline
    };
    let made = crate::par::map("mesh outlines", &runs, true, |run| Ok(outlined(run)));
    let outline: Vec<(u32, u32, bool)> = runs.iter().zip(made).flat_map(|(run, m)| m.unwrap_or_else(|_| outlined(run))).collect();
    drop(sides);
    let noise = noise_creases(positions.len(), &outline);
    let edges: Vec<(u32, u32)> = outline.iter().filter(|s| !(noise && s.2)).map(|&(a, b, _)| (a, b)).collect();
    straight_runs(positions, &edges)
}

/// Triangles (or sides) one task of [`outlines`] works through on the pool.
pub(super) const OUTLINE_PIECE: usize = 1 << 18;

/// The least creases a mesh has before they can be taken for noise: a small mesh keeps them all.
pub(super) const NOISE_CREASES: usize = 100;

/// Whether a mesh's creases are a scan's noise, not its edges: more than a tenth of them end
/// where no other outline meets. A part's creases run on into one another, round its faces, and
/// end at its corners or open edges (2% at most end loose in the CAD meshes measured, none in a
/// box or a faceted cylinder); a scan's noise is short creases scattered over it (16 to 58% end
/// loose in the scans measured), drawn as a speckle that hides its shape. `outline` is each
/// outline side with whether it is a crease; `vertices` is the mesh's count.
pub(super) fn noise_creases(vertices: usize, outline: &[(u32, u32, bool)]) -> bool {
    let creases = outline.iter().filter(|s| s.2).count();
    if creases < NOISE_CREASES {
        return false;
    }
    let mut meets = vec![0u8; vertices];
    for &(a, b, _) in outline {
        for v in [a, b] {
            if let Some(m) = meets.get_mut(v as usize) {
                *m = m.saturating_add(1);
            }
        }
    }
    let alone = |v: u32| meets.get(v as usize).is_some_and(|m| *m == 1);
    let loose = outline.iter().filter(|&&(a, b, crease)| crease && (alone(a) || alone(b))).count();
    loose * 10 > creases
}

/// The outline sides `sides` (vertex index pairs) as polylines: sides that run on straight
/// through a vertex no other outline side meets are one line. A mesh whose straight edges are
/// in pieces (a box exported at a grid's spacing) then has one outline per edge, as its CAD
/// model did, and a click on it measures the whole edge.
pub(super) fn straight_runs(positions: &[Vec3], sides: &[(u32, u32)]) -> Vec<Vec<Vec3>> {
    let mut at: std::collections::BTreeMap<u32, Vec<usize>> = std::collections::BTreeMap::new();
    for (i, &(a, b)) in sides.iter().enumerate() {
        at.entry(a).or_default().push(i);
        at.entry(b).or_default().push(i);
    }
    let point = |v: u32| positions.get(v as usize).copied().unwrap_or(Vec3::ZERO);
    let other = |i: usize, v: u32| sides.get(i).map_or(v, |&(a, b)| if a == v { b } else { a });
    // The side that continues `i` straight on through `v`, when `v` joins exactly two.
    let next = |i: usize, v: u32| -> Option<usize> {
        let [p, q] = at.get(&v)?.as_slice() else { return None };
        let j = if *p == i { *q } else { *p };
        let (into, out) = ((point(v) - point(other(i, v))).normalized()?, (point(other(j, v)) - point(v)).normalized()?);
        (into.dot(out) > 1.0 - 1e-9).then_some(j)
    };
    let mut used = vec![false; sides.len()];
    // Marks side `i` used; false when it already was.
    let mut take = |i: usize| used.get_mut(i).is_some_and(|u| !std::mem::replace(u, true));
    let mut runs = Vec::new();
    for (i, &(a, b)) in sides.iter().enumerate() {
        if !take(i) {
            continue;
        }
        let mut run = std::collections::VecDeque::from([a, b]);
        for (mut side, mut end, front) in [(i, b, false), (i, a, true)] {
            while let Some(j) = next(side, end).filter(|j| take(*j)) {
                end = other(j, end);
                side = j;
                if front {
                    run.push_front(end);
                } else {
                    run.push_back(end);
                }
            }
        }
        runs.push(run.into_iter().map(point).collect());
    }
    runs
}
