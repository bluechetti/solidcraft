//! Tidying a scan's open edges. A scanner reads worst where a pass ends: the rim is jagged
//! (triangles hanging on by one side), its last rows are the noisiest, and it wanders from side to
//! side of the line the part's edge runs along. Three steps, each on its own or together, in this
//! order:
//!
//! 1. **Ears**: a triangle with two or three open sides hangs on the scan by one side or a corner;
//!    it goes. Taking one off can leave another, so this is done up to [`EAR_PASSES`] times (a
//!    strip one triangle wide would otherwise be eaten from its end). A corner of the scan that is
//!    one triangle is such a triangle too, and goes: a corner cut by the size of one triangle.
//! 2. **Rows**: every triangle with a corner on the rim goes, as many times as asked.
//! 3. **Evening out**: each rim point slides towards the middle of its two neighbours along the
//!    rim and back again (Taubin's two steps, so the rim does not shrink), in the surface (the part
//!    of the step along the surface's direction at the point is left out), never farther from the
//!    scan as it was than the distance allowed, and never turning a triangle over.
//!
//! Rows and evening out work on each piece's outer rim only, unless the holes' edges are asked for
//! too: a drilled hole's edge is what the hole tools read. What is a rim and what a hole is as
//! [`crate::holes::survey`] says it.

use std::collections::{HashMap, HashSet};

use solidcore_record::Vec3;
use solidcraft_geom::compare::TriangleTree;
use solidcraft_geom::prelude::*;

use crate::{Scan, holes, welded};

/// How often ears are looked for again after some were taken off.
pub const EAR_PASSES: usize = 3;
/// The most rows that may be taken off.
pub const MOST_ROWS: u32 = 20;
/// How many times the rim is evened out (a step in and a step back each time).
const EVEN_PASSES: usize = 10;
const TAUBIN_IN: f64 = 0.5;
const TAUBIN_BACK: f64 = -0.53;

/// What to tidy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Take off triangles hanging on the edge by one side or a corner.
    pub ears: bool,
    /// How many rows of triangles to take off the rim (at most [`MOST_ROWS`]).
    pub rows: u32,
    /// The farthest a rim point may end up from the scan as it was, evening the rim out, in mm
    /// (0: the rim's points stay where they are).
    pub even: f64,
    /// The edges of holes too (rows and evening out; ears are taken off everywhere).
    pub holes: bool,
}

/// A scan with its edges tidied.
#[derive(Clone, Debug, PartialEq)]
pub struct Tidied {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// Triangles taken off as ears, and with the rows.
    pub ears: usize,
    pub trimmed: usize,
    /// Rim points moved, and the farthest any of them now lies from the scan as it was (mm).
    pub moved: usize,
    pub farthest: f64,
}

impl Tidied {
    pub fn changed(&self) -> bool {
        self.ears + self.trimmed + self.moved > 0
    }
}

fn pair(a: u32, b: u32) -> u64 {
    (u64::from(a.min(b)) << 32) | u64::from(a.max(b))
}

/// How many triangles each edge has.
fn edge_counts(triangles: &[[u32; 3]]) -> HashMap<u64, u32> {
    let mut counts: HashMap<u64, u32> = HashMap::with_capacity(triangles.len() * 3 / 2);
    for &[a, b, c] in triangles {
        for key in [pair(a, b), pair(b, c), pair(c, a)] {
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    counts
}

/// Takes the ears off, up to [`EAR_PASSES`] times; how many went.
fn take_ears(triangles: &mut Vec<[u32; 3]>) -> usize {
    let before = triangles.len();
    for _ in 0..EAR_PASSES {
        let counts = edge_counts(triangles);
        let open = |a: u32, b: u32| counts.get(&pair(a, b)).copied() == Some(1);
        let kept = triangles.len();
        triangles.retain(|&[a, b, c]| usize::from(open(a, b)) + usize::from(open(b, c)) + usize::from(open(c, a)) < 2);
        if triangles.len() == kept {
            break;
        }
    }
    before - triangles.len()
}

/// The rings to work on: the rims, and the holes when asked.
fn rings(positions: &[Vec3], triangles: &[[u32; 3]], weld: &[u32], with_holes: bool) -> Vec<holes::Ring> {
    let survey = holes::survey_with(&Scan::new(positions, triangles), weld);
    survey.rings.into_iter().filter(|r| r.rim || with_holes).collect()
}

/// The scan's edges tidied as `settings` say. `None` when it has no triangles or nothing is asked.
pub fn tidy(scan: &Scan, settings: Settings) -> Option<Tidied> {
    let even = if settings.even.is_finite() { settings.even.max(0.0) } else { 0.0 };
    let rows = settings.rows.min(MOST_ROWS);
    if scan.triangle_count() == 0 || !(settings.ears || rows > 0 || even > 0.0) {
        return None;
    }
    // Points at one place are one point, so a seam the file wrote is not an open edge.
    let weld = welded(scan.positions);
    let mut triangles: Vec<[u32; 3]> = (0..scan.triangle_count())
        .filter(|&t| scan.corners(t).is_some())
        .filter_map(|t| scan.triangles.get(t).map(|tri| tri.map(|i| weld[i as usize])))
        .filter(|[a, b, c]| a != b && b != c && c != a)
        .collect();
    if triangles.is_empty() {
        return None;
    }
    let mut positions = scan.positions.to_vec();
    // Every point is its own representative from here on.
    let own: Vec<u32> = (0..positions.len() as u32).collect();
    let mut ears = if settings.ears { take_ears(&mut triangles) } else { 0 };
    let mut trimmed = 0;
    for _ in 0..rows {
        let on_rim: HashSet<u32> = rings(&positions, &triangles, &own, settings.holes).into_iter().flat_map(|r| r.points).collect();
        if on_rim.is_empty() {
            break;
        }
        let before = triangles.len();
        triangles.retain(|t| !t.iter().any(|v| on_rim.contains(v)));
        trimmed += before - triangles.len();
        // A row gone can leave ears where the rim turned a corner.
        if settings.ears {
            ears += take_ears(&mut triangles);
        }
    }
    let (mut moved, mut farthest) = (0, 0.0f64);
    if even > 0.0 && !triangles.is_empty() {
        let tree = TriangleTree::of(scan.positions, scan.triangles);
        let chosen = rings(&positions, &triangles, &own, settings.holes);
        (moved, farthest) = even_out(&mut positions, &triangles, &chosen, &tree, even);
    }
    // Only the points still used, in the order the scan has them.
    let mut index = vec![u32::MAX; positions.len()];
    for v in triangles.iter().flatten() {
        index[*v as usize] = 0;
    }
    let mut kept = Vec::new();
    for (v, slot) in index.iter_mut().enumerate() {
        if *slot == 0 {
            *slot = kept.len() as u32;
            kept.push(positions[v]);
        }
    }
    for v in triangles.iter_mut().flatten() {
        *v = index[*v as usize];
    }
    Some(Tidied { positions: kept, triangles, ears, trimmed, moved, farthest })
}

/// Evens the rings out in place; how many points moved and the farthest any is from `tree`.
fn even_out(positions: &mut [Vec3], triangles: &[[u32; 3]], rings: &[holes::Ring], tree: &TriangleTree, most: f64) -> (usize, f64) {
    let mut incident: HashMap<u32, Vec<usize>> = HashMap::new();
    let on_ring: HashSet<u32> = rings.iter().flat_map(|r| r.points.iter().copied()).collect();
    for (t, tri) in triangles.iter().enumerate() {
        for v in tri {
            if on_ring.contains(v) {
                incident.entry(*v).or_default().push(t);
            }
        }
    }
    let was: HashMap<u32, Vec3> = on_ring.iter().map(|&v| (v, positions[v as usize])).collect();
    let normal_of = |positions: &[Vec3], t: usize| {
        let [a, b, c] = triangles[t].map(|i| positions[i as usize]);
        (b - a).cross(c - a)
    };
    // The surface's direction at each rim point, by its triangles' areas, as the scan lies now.
    let normals: HashMap<u32, Vec3> =
        incident.iter().filter_map(|(&v, ts)| ts.iter().fold(Vec3::ZERO, |s, &t| s + normal_of(positions, t)).normalized().map(|n| (v, n))).collect();
    let faced: HashMap<usize, Vec3> = incident.values().flatten().map(|&t| (t, normal_of(positions, t))).collect();
    for _ in 0..EVEN_PASSES {
        for factor in [TAUBIN_IN, TAUBIN_BACK] {
            for ring in rings {
                let n = ring.points.len();
                // A point the rim passes twice (a pinch) stays.
                let steps: Vec<Option<Vec3>> = (0..n)
                    .map(|k| {
                        let v = ring.points[k];
                        let normal = normals.get(&v)?;
                        let (p, before, after) =
                            (positions[v as usize], positions[ring.points[(k + n - 1) % n] as usize], positions[ring.points[(k + 1) % n] as usize]);
                        let step = ((before + after) / 2.0 - p) * factor;
                        Some(step - *normal * step.dot(*normal))
                    })
                    .collect();
                for (k, step) in steps.into_iter().enumerate() {
                    let v = ring.points[k];
                    let (Some(step), Some(&start)) = (step, was.get(&v)) else { continue };
                    let from = positions[v as usize];
                    // Held to the scan as it was: a step that would pass the distance is halved
                    // until it does not (three times, then left out).
                    let mut scale = 1.0;
                    let mut to = None;
                    for _ in 0..4 {
                        let q = from + step * scale;
                        let near = tree.nearest(q).is_some_and(|(d, _)| d <= most) && q.dist(start) <= 4.0 * most.max(start.dist(from));
                        if near && q.is_finite() {
                            to = Some(q);
                            break;
                        }
                        scale *= 0.5;
                    }
                    let Some(q) = to else { continue };
                    positions[v as usize] = q;
                    // No triangle may turn over or shrink to nothing.
                    let folds = incident.get(&v).is_some_and(|ts| {
                        ts.iter().any(|&t| {
                            let (now, first) = (normal_of(positions, t), faced.get(&t).copied().unwrap_or(Vec3::ZERO));
                            let (ln, lf) = (now.len(), first.len());
                            !(ln > 0.05 * lf) || now.dot(first) < 0.3 * ln * lf
                        })
                    });
                    if folds {
                        positions[v as usize] = from;
                    }
                }
            }
        }
    }
    let mut moved = 0;
    let mut farthest = 0.0f64;
    for (&v, &start) in &was {
        let now = positions[v as usize];
        if now.dist(start) > 1e-12 {
            moved += 1;
            farthest = farthest.max(tree.nearest(now).map_or(0.0, |(d, _)| d));
        }
    }
    (moved, farthest)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat sheet of `n` × `n` squares of side 1, each cut along the diagonal from its low corner.
    fn sheet(n: u32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let at = |i: u32, j: u32| i * (n + 1) + j;
        let positions = (0..=n).flat_map(|i| (0..=n).map(move |j| Vec3::new(f64::from(i), f64::from(j), 0.0))).collect();
        let mut triangles = Vec::new();
        for i in 0..n {
            for j in 0..n {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        (positions, triangles)
    }

    fn open_edges(triangles: &[[u32; 3]]) -> usize {
        edge_counts(triangles).values().filter(|&&n| n == 1).count()
    }

    const NONE: Settings = Settings { ears: false, rows: 0, even: 0.0, holes: false };

    /// A sheet with a triangle hanging off its side by one edge and another by a corner: both go
    /// as ears, with the two corners of the sheet that are one triangle each, and nothing else.
    #[test]
    fn ears_go_and_a_corner_of_one_triangle_with_them() {
        let (mut positions, mut triangles) = sheet(6);
        let whole = triangles.len();
        let clean = tidy(&Scan::new(&positions, &triangles), Settings { ears: true, ..NONE }).unwrap();
        assert_eq!((clean.ears, clean.triangles.len(), clean.positions.len()), (2, whole - 2, 47), "the corners at (6, 0) and (0, 6)");
        // By one side: beyond the edge x = 6, on the edge from (6, 2) to (6, 3).
        let at = |i: u32, j: u32| i * 7 + j;
        positions.push(Vec3::new(7.0, 2.5, 0.0));
        triangles.push([at(6, 2), positions.len() as u32 - 1, at(6, 3)]);
        // By a corner: at (0, 0), two points beyond it.
        positions.push(Vec3::new(-1.0, 0.0, 0.0));
        positions.push(Vec3::new(0.0, -1.0, 0.0));
        triangles.push([at(0, 0), positions.len() as u32 - 2, positions.len() as u32 - 1]);
        let done = tidy(&Scan::new(&positions, &triangles), Settings { ears: true, ..NONE }).unwrap();
        assert_eq!((done.ears, done.trimmed, done.moved, done.triangles.len()), (4, 0, 0, whole - 2));
        assert_eq!(done.positions, clean.positions, "the points of the ears go with them");
        assert!(tidy(&Scan::new(&positions, &triangles), NONE).is_none(), "nothing asked");
    }

    /// Two rows off a 10 × 10 sheet leave the 6 × 6 middle; a hole in the sheet is left alone
    /// unless the holes are asked for too.
    #[test]
    fn rows_come_off_the_rim_and_off_a_hole_only_when_asked() {
        let (positions, triangles) = sheet(10);
        let done = tidy(&Scan::new(&positions, &triangles), Settings { rows: 2, ..NONE }).unwrap();
        assert_eq!((done.triangles.len(), done.trimmed, done.ears), (72, 128, 0));
        let inside = |p: &Vec3| (2.0..=8.0).contains(&p.x) && (2.0..=8.0).contains(&p.y);
        assert!(done.positions.len() == 49 && done.positions.iter().all(inside));
        // A hole: the two triangles of the square at (5, 5) taken out of a larger sheet.
        let (positions, mut triangles) = sheet(12);
        let middle = |t: &[u32; 3]| t.iter().map(|&v| positions[v as usize]).fold(Vec3::ZERO, |s, p| s + p) / 3.0;
        triangles.retain(|t| !(middle(t).x > 5.0 && middle(t).x < 6.0 && middle(t).y > 5.0 && middle(t).y < 6.0));
        let rim_only = tidy(&Scan::new(&positions, &triangles), Settings { rows: 1, ..NONE }).unwrap();
        assert_eq!(rim_only.triangles.len(), 2 * 100 - 2, "the 10 × 10 middle, less the hole");
        let both = tidy(&Scan::new(&positions, &triangles), Settings { rows: 1, holes: true, ..NONE }).unwrap();
        // Of the eight squares round it, the two that meet it at a corner off their diagonal lose one.
        assert_eq!(both.triangles.len(), 2 * 100 - 2 - 14, "and the triangles at the hole's corners");
    }

    /// A sheet whose edge at y = 0 zigzags by ±0.2 is evened out: the edge's points come nearer
    /// the line, none ends farther than the 0.15 allowed from the sheet as it was, the points
    /// inside stay, and no triangle is lost or turned over. A dome's rim stays on the dome.
    #[test]
    fn a_zigzag_rim_is_evened_out_within_the_distance_allowed() {
        let n = 20u32;
        let (mut positions, triangles) = sheet(n);
        for i in 1..n {
            positions[(i * (n + 1)) as usize].y = if i % 2 == 0 { 0.2 } else { -0.2 };
        }
        let scan = Scan::new(&positions, &triangles);
        let done = tidy(&scan, Settings { even: 0.15, ..NONE }).unwrap();
        assert_eq!((done.triangles.len(), done.ears, done.trimmed), (triangles.len(), 0, 0));
        assert!(done.moved >= (n - 1) as usize && done.farthest <= 0.15, "{} {}", done.moved, done.farthest);
        let rough = |points: &[Vec3]| (2..n - 1).map(|i| points[(i * (n + 1)) as usize].y.abs()).fold(0.0, f64::max);
        assert!(rough(&done.positions) < 0.5 * rough(&positions), "{} from {}", rough(&done.positions), rough(&positions));
        let up = |points: &[Vec3], t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| points[i as usize]);
            (b - a).cross(c - a).z
        };
        assert!(done.triangles.iter().all(|t| up(&done.positions, t) > 0.0), "none turned over");
        let inner =
            |k: usize| !(k.is_multiple_of(n as usize + 1) || k % (n as usize + 1) == n as usize || k <= n as usize || k >= (n * (n + 1)) as usize);
        assert!((0..positions.len()).filter(|&k| inner(k)).all(|k| positions[k] == done.positions[k]), "the points inside stay");
        assert_eq!(open_edges(&done.triangles), open_edges(&triangles));

        // A dome z = 8 − 0.02 r² over the same squares, its rim's points pushed about along the rim.
        let (mut positions, triangles) = sheet(n);
        for p in &mut positions {
            let (x, y) = (p.x - 10.0, p.y - 10.0);
            p.z = 8.0 - 0.02 * (x * x + y * y);
        }
        let done = tidy(&Scan::new(&positions, &triangles), Settings { even: 0.05, ..NONE }).unwrap();
        assert!(done.farthest <= 0.05, "{}", done.farthest);
        assert!(done.positions.iter().zip(&positions).all(|(now, was)| now.dist(*was) <= 0.2), "the rim slides, it does not leave");
    }
}
