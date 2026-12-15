//! Triangle mesh simplification, for drawing a large mesh coarser where it is small on screen
//! (display levels of detail): solidcore's ([`cad_geom::simplify`]), with a scan's size on top.
//! Display only: nothing measured, exported or picked reads a simplified mesh.
//!
//! A mesh of up to twice [`PIECE`] triangles is simplified whole, by solidcore. A scan of millions
//! of triangles is simplified in pieces instead, side by side on several threads, so neither its
//! time nor its memory grows with the whole of it: each level is cut from the one before into
//! pieces of about [`PIECE`] triangles, each piece simplified by solidcore with its open sides held
//! still (so the pieces still meet exactly, [`cad_geom::simplify::piece`]), and the pieces joined
//! again where they meet. The next level is cut elsewhere, so the sides held still in one are
//! simplified in the next. [`clustered`] makes a coarser copy in one pass, for a small picture.

use cad_geom::hash::{BitsMap, BitsSet};
use cad_values::Vec3;

pub use cad_geom::simplify::Level;

/// Most triangles [`levels`] simplifies (more: no levels), as many as a mesh body holds. More than
/// solidcore's own limit ([`cad_geom::simplify::MAX_TRIANGLES`]), which holds for one piece: a
/// mesh past that is always simplified in pieces.
pub const MAX_TRIANGLES: usize = 250_000_000;

/// Most triangles simplified as one piece: a mesh of more than twice as many is simplified in
/// pieces of about this many (memory and time per piece, not per scan).
const PIECE: usize = 250_000;
/// Most threads that simplify pieces side by side (each holds its piece's working copy).
const MAX_WORKERS: usize = 16;

/// The mesh (`positions`, and `triangles` indexing them; corners at the same position are one
/// vertex) simplified to each of `targets` triangles in turn (largest first), one [`Level`] per
/// target reached; see [`cad_geom::simplify::levels`]. A mesh of more than twice [`PIECE`]
/// triangles is simplified in pieces (see the module's notes); each level's error then adds the
/// error of the level it was made from, to stay an upper bound. An empty or oversized mesh
/// ([`MAX_TRIANGLES`]) has no levels.
pub fn levels(positions: &[Vec3], triangles: &[[u32; 3]], targets: &[usize]) -> Vec<Level> {
    levels_in_pieces(positions, triangles, targets, PIECE, workers(), cad_geom::simplify::levels)
}

/// [`levels`] of a mesh body's own indexed triangles: whole, solidcore's entry point that keeps the
/// facets' vertex order ([`cad_geom::simplify::levels_from_indexed_facets`]); in pieces, as
/// [`levels`].
pub fn levels_from_indexed_facets(positions: &[Vec3], triangles: &[[u32; 3]], targets: &[usize]) -> Vec<Level> {
    levels_in_pieces(positions, triangles, targets, PIECE, workers(), cad_geom::simplify::levels_from_indexed_facets)
}

/// How many threads simplify pieces side by side.
fn workers() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from).min(MAX_WORKERS)
}

/// A coarse copy of a mesh for a small picture: the vertices in each cube of side `cell` merged
/// into one at their mean, and the triangles left with two corners in one cube dropped (vertex
/// clustering, Rossignac and Borrel, "Multi-resolution 3D approximations for rendering complex
/// scenes", 1993). One pass, so a scan of tens of millions of triangles that a picture shows a
/// few hundred pixels across is drawn from about as many triangles as it covers cubes, not its
/// own. Each triangle kept comes with the index of the first one it stands for (for its face's
/// colour). Triangles with an index out of range or a point not finite are left out.
pub fn clustered(positions: &[Vec3], triangles: &[[u32; 3]], cell: f64) -> (Vec<Vec3>, Vec<[u32; 3]>, Vec<u32>) {
    let mut out = (Vec::new(), Vec::new(), Vec::new());
    if !(cell.is_finite() && cell > 0.0) {
        return out;
    }
    let mut cells: BitsMap<[u64; 3], u32> = BitsMap::default();
    let mut sums: Vec<(Vec3, f64)> = Vec::new();
    // Each vertex's cube's place in `sums` (u32::MAX: a point not finite).
    let at: Vec<u32> = positions
        .iter()
        .map(|p| {
            if !p.is_finite() {
                return u32::MAX;
            }
            let key = [p.x, p.y, p.z].map(|v| ((v / cell).floor() as i64).cast_unsigned());
            let next = u32::try_from(sums.len()).unwrap_or(u32::MAX);
            let i = *cells.entry(key).or_insert(next);
            if i == next {
                sums.push((Vec3::ZERO, 0.0));
            }
            if let Some((sum, n)) = sums.get_mut(i as usize) {
                *sum += *p;
                *n += 1.0;
            }
            i
        })
        .collect();
    drop(cells);
    let mut seen: BitsSet<[u32; 3]> = BitsSet::default();
    let corner = |i: u32| at.get(i as usize).copied().filter(|i| *i != u32::MAX);
    for (k, t) in triangles.iter().enumerate() {
        let (Some(a), Some(b), Some(c)) = (corner(t[0]), corner(t[1]), corner(t[2])) else { continue };
        if a == b || b == c || c == a {
            continue;
        }
        // The same three cubes in any turn are one triangle.
        let start = if a < b && a < c {
            0
        } else if b < c {
            1
        } else {
            2
        };
        let turned = [[a, b, c], [b, c, a], [c, a, b]][start];
        if seen.insert(turned) {
            out.1.push([a, b, c]);
            out.2.push(u32::try_from(k).unwrap_or(u32::MAX));
        }
    }
    out.0 = sums.into_iter().map(|(sum, n)| sum * (1.0 / n.max(1.0))).collect();
    out
}

/// [`levels`], in pieces of about `piece` triangles on up to `workers` threads; `whole` for a mesh
/// small enough for one piece.
fn levels_in_pieces(
    positions: &[Vec3],
    triangles: &[[u32; 3]],
    targets: &[usize],
    piece: usize,
    workers: usize,
    whole: fn(&[Vec3], &[[u32; 3]], &[usize]) -> Vec<Level>,
) -> Vec<Level> {
    if triangles.is_empty() || triangles.len() > MAX_TRIANGLES {
        return Vec::new();
    }
    if triangles.len() <= 2 * piece.max(1) {
        return whole(positions, triangles, targets);
    }
    let mut out: Vec<Level> = Vec::new();
    let mut previous = triangles.len();
    for (k, &target) in targets.iter().enumerate() {
        if target >= previous {
            continue;
        }
        let (from_positions, from_triangles) = match out.last() {
            Some(l) => (l.positions.as_slice(), l.triangles.as_slice()),
            None => (positions, triangles),
        };
        let keep = target as f64 / from_triangles.len().max(1) as f64;
        // Every other level cut a third of the way through, not half: its cuts fall elsewhere.
        let cut = if k % 2 == 0 { 0.5 } else { 1.0 / 3.0 };
        let Some(mut level) = in_pieces(from_positions, from_triangles, keep, piece, workers, cut) else { break };
        if level.triangles.len() * 5 > previous * 4 {
            break;
        }
        previous = level.triangles.len();
        level.error += out.last().map_or(0.0, |l| l.error);
        out.push(level);
    }
    out
}

/// The next level of a mesh too large for one piece: `keep` of its triangles, simplified piece by
/// piece on up to `workers` threads and joined where the pieces meet. `None` when no piece could be
/// simplified.
fn in_pieces(positions: &[Vec3], triangles: &[[u32; 3]], keep: f64, piece: usize, workers: usize, cut: f64) -> Option<Level> {
    let centre = |t: &[u32; 3]| {
        let mut c = [0.0f32; 3];
        for i in t {
            let p = positions.get(*i as usize).copied().unwrap_or(Vec3::ZERO);
            c[0] += p.x as f32 / 3.0;
            c[1] += p.y as f32 / 3.0;
            c[2] += p.z as f32 / 3.0;
        }
        c
    };
    let centres: Vec<[f32; 3]> = triangles.iter().map(centre).collect();
    let mut order: Vec<u32> = (0..u32::try_from(triangles.len()).ok()?).collect();
    // Small enough for one piece: simplified whole, its open sides free as ever.
    let ranges = if triangles.len() <= 2 * piece.max(1) {
        std::iter::once(0..order.len()).collect()
    } else {
        cut_into_pieces(&centres, &mut order, piece, cut)
    };
    let hold = ranges.len() > 1;
    drop(centres);
    let simplify = |r: &std::ops::Range<usize>| -> Option<(Level, Vec<bool>)> {
        let mine = order.get(r.clone())?;
        // The piece's own vertices, numbered as its triangles first reach them (solidcore's
        // simplifier keeps them while it works, to measure its error against).
        let mut number: BitsMap<u32, u32> = BitsMap::default();
        let mut points = Vec::with_capacity(mine.len() / 2 + 3);
        let mut local = Vec::with_capacity(mine.len());
        for &t in mine {
            let tri = triangles.get(t as usize)?;
            let mut corners = [0u32; 3];
            for (corner, &i) in corners.iter_mut().zip(tri) {
                let next = u32::try_from(points.len()).ok()?;
                *corner = *number.entry(i).or_insert_with(|| {
                    points.push(positions.get(i as usize).copied().unwrap_or(Vec3::new(f64::NAN, 0.0, 0.0)));
                    next
                });
            }
            local.push(corners);
        }
        drop(number);
        cad_geom::simplify::piece(&points, &local, keep, hold)
    };
    let made = each_on_threads(&ranges, workers, simplify);
    let mut out = Level::default();
    // Held vertices meet their twins in the pieces round them at the same place: one vertex.
    let mut seam: BitsMap<[u64; 3], u32> = BitsMap::default();
    let mut any = false;
    for (level, held) in made.into_iter().flatten() {
        any = true;
        out.error = out.error.max(level.error);
        let mut index = Vec::with_capacity(level.positions.len());
        for (k, p) in level.positions.iter().enumerate() {
            // None held (a piece simplified whole): `held` is empty.
            let h = held.get(k).copied().unwrap_or(false);
            let next = u32::try_from(out.positions.len()).ok()?;
            let mut add = || {
                out.positions.push(*p);
                next
            };
            index.push(if h {
                *seam.entry([(p.x + 0.0).to_bits(), (p.y + 0.0).to_bits(), (p.z + 0.0).to_bits()]).or_insert_with(add)
            } else {
                add()
            });
        }
        out.triangles.extend(
            level.triangles.iter().filter_map(|t| Some([*index.get(t[0] as usize)?, *index.get(t[1] as usize)?, *index.get(t[2] as usize)?])),
        );
    }
    any.then_some(out)
}

/// The triangles (`order`, indices into `centres`) cut into pieces of at most `piece` (ranges of
/// `order`): the longest side of a piece's centres' box cut `cut` of the way through them, until
/// every piece is small enough.
fn cut_into_pieces(centres: &[[f32; 3]], order: &mut [u32], piece: usize, cut: f64) -> Vec<std::ops::Range<usize>> {
    let at = |i: u32, axis: usize| centres.get(i as usize).map_or(0.0, |c| c[axis]);
    let mut done = Vec::new();
    let mut todo = Vec::new();
    todo.push(0..order.len());
    while let Some(r) = todo.pop() {
        let Some(part) = order.get_mut(r.clone()) else { continue };
        if part.len() <= piece.max(1) {
            done.push(r);
            continue;
        }
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for &i in part.iter() {
            for k in 0..3 {
                lo[k] = lo[k].min(at(i, k));
                hi[k] = hi[k].max(at(i, k));
            }
        }
        let axis = (0..3).max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b]))).unwrap_or(0);
        let mid = ((part.len() as f64 * cut) as usize).clamp(1, part.len() - 1);
        part.select_nth_unstable_by(mid, |&a, &b| at(a, axis).total_cmp(&at(b, axis)).then(a.cmp(&b)));
        todo.push(r.start + mid..r.end);
        todo.push(r.start..r.start + mid);
    }
    done.sort_by_key(|r| r.start);
    done
}

/// `f` over `items` on up to `workers` threads, each taking the next item, results in item order
/// (`None` where a thread could not start or `f` gave none); on the calling thread where threads
/// cannot start (the browser).
fn each_on_threads<T: Sync, R: Send>(items: &[T], workers: usize, f: impl Fn(&T) -> Option<R> + Sync) -> Vec<Option<R>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(i) else { break };
            done.push((i, f(item)));
        }
        done
    };
    let mut out: Vec<Option<R>> = std::iter::repeat_with(|| None).take(items.len()).collect();
    std::thread::scope(|scope| {
        let helpers: Vec<_> = (1..workers.min(items.len()))
            .filter_map(|k| std::thread::Builder::new().name(format!("mesh-lod-{k}")).spawn_scoped(scope, work).ok())
            .collect();
        let mut all = work();
        for h in helpers {
            if let Ok(done) = h.join() {
                all.extend(done);
            }
        }
        for (i, r) in all {
            if let Some(slot) = out.get_mut(i) {
                *slot = r;
            }
        }
    });
    out
}

#[cfg(test)]
#[path = "simplify_tests.rs"]
mod tests;
