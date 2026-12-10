//! Where to cut a body back to its scan: a flat face of the scan that lies inside the body built
//! from it, with the body's material standing over it (a slab the scan does not have, a step the
//! body fills). Read from a piece of the scan the body does not explain: the plane most of the
//! piece lies on, the scan's triangles on that plane as far as the body stands over them, and
//! their outline in the plane, to cut the body away over.
//!
//! The outline is grown a little where the face ends at an edge the scan turns down at or stops
//! at (so the cut leaves the body's own wall there cleanly, with no sliver along it), and held
//! where a step of the scan rises from the face (the cut stops at the step's foot).

use cad_geom::det::DetMath as _;
use std::collections::{HashMap, HashSet};

use solidcore_record::{Plane, Vec2, Vec3};
use solidcraft_geom::prelude::*;

use crate::selection::Topology;

/// Triangles facing within 15° of the way the face faces (this is its cosine) are of the face.
const SAME_FACING: f64 = 0.9659;
/// The flat face is at least this share of the piece's area; the rest are the steps rising from it.
const LEAST_SHARE: f64 = 0.5;
/// At most this share of the piece's area may lie behind the face: more, and the piece is not a
/// face with the steps that rise from it.
const MOST_BEHIND: f64 = 0.1;
/// This many of the piece's triangles, spread through it, are tried for the way the face faces.
const FACINGS_TRIED: usize = 64;
/// A ring of the outline smaller than this many margins squared is noise, left out.
const LEAST_RING_MARGINS: f64 = 4.0;
/// Places on the face given back to measure how far the body stands over it, at most.
const SAMPLES: usize = 24;

/// A flat face of the scan the body stands over.
#[derive(Clone, Debug)]
pub struct Face {
    /// Its plane: through its middle, `x` crossed with `y` the way it faces.
    pub plane: Plane,
    /// The way it faces: out of the scan's material, toward where the body stands over it.
    pub normal: Vec3,
    /// The scan's triangles on it that the body stands over, in order.
    pub triangles: Vec<usize>,
    /// Their area, mm².
    pub area: f64,
    /// The share of the piece's area that is the face (the rest: the steps rising from it).
    pub share: f64,
    /// Their outline in the plane, each ring closed: grown by the margin along edges the scan
    /// turns down at or stops at, held along the feet of steps.
    pub rings: Vec<Vec<Vec2>>,
    /// Places on the face, spread over it.
    pub samples: Vec<Vec3>,
}

/// The flat face a `piece` of the scan (triangle numbers) lies on, as far as the body stands
/// over it. `over` says of each point given whether it is in the body's material; `margin` is
/// how far the outline is grown past edges with nothing rising from them. An error says why the
/// piece is no such face.
pub fn face(topology: &Topology, piece: &[usize], tolerance: f64, margin: f64, over: &dyn Fn(&[Vec3]) -> Vec<bool>) -> Result<Face, String> {
    let total: f64 = piece.iter().map(|&t| topology.area(t)).sum();
    if piece.is_empty() || !(total > 0.0) || !(tolerance > 0.0) {
        return Err("no piece of the scan is selected to cut back to".into());
    }
    // The way most of it faces: of some of its triangles' normals, the one most of its area faces along.
    let step = piece.len().div_ceil(FACINGS_TRIED).max(1);
    let facing = piece
        .iter()
        .step_by(step)
        .map(|&t| topology.normal(t))
        .filter(|n| n.len2() > 0.0)
        .map(|n| (piece.iter().filter(|&&t| topology.normal(t).dot(n) >= SAME_FACING).map(|&t| topology.area(t)).sum::<f64>(), n))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, n)| n)
        .ok_or_else(|| "the piece has no area".to_string())?;
    let alike: Vec<usize> = piece.iter().copied().filter(|&t| topology.normal(t).dot(facing) >= SAME_FACING).collect();
    let normal = alike
        .iter()
        .fold(Vec3::ZERO, |sum, &t| sum + topology.normal(t) * topology.area(t))
        .normalized()
        .ok_or_else(|| "the piece faces no way".to_string())?;
    // Its level along that way: the middle of those triangles' heights, by area.
    let mut heights: Vec<(f64, f64)> = alike.iter().map(|&t| (topology.middle(t).dot(normal), topology.area(t))).collect();
    heights.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = 0.5 * heights.iter().map(|h| h.1).sum::<f64>();
    let (mut level, mut run) = (heights.first().map_or(0.0, |h| h.0), 0.0);
    for (height, area) in &heights {
        run += area;
        level = *height;
        if run >= half {
            break;
        }
    }
    let on_face = |t: usize| topology.normal(t).dot(normal) >= SAME_FACING && (topology.middle(t).dot(normal) - level).abs() <= tolerance;
    let flat: Vec<usize> = piece.iter().copied().filter(|&t| on_face(t)).collect();
    let share = flat.iter().map(|&t| topology.area(t)).sum::<f64>() / total;
    if share < LEAST_SHARE {
        return Err(format!("the piece is not a flat face of the scan: {:.0} % of it lies on one plane", 100.0 * share));
    }
    let behind: f64 = piece.iter().filter(|&&t| topology.middle(t).dot(normal) - level < -tolerance).map(|&t| topology.area(t)).sum();
    if behind > MOST_BEHIND * total {
        return Err(format!(
            "the piece is not one flat face with the steps that rise from it: {:.0} % of it lies behind the face",
            100.0 * behind / total
        ));
    }
    // The face as far as the body stands over it: grown from the piece across the scan's
    // triangles on the same plane, each asked a little off the face whether the body is there.
    let lift = normal * (1.5 * tolerance);
    let mut held: HashSet<usize> = flat.iter().copied().collect();
    let mut seen: HashSet<usize> = held.clone();
    let mut rim: Vec<usize> = flat;
    while !rim.is_empty() {
        let mut asked: Vec<usize> = Vec::new();
        for &t in &rim {
            let Some((_, _, across)) = topology.sides(t) else { continue };
            for n in across.into_iter().flatten() {
                if on_face(n) && seen.insert(n) {
                    asked.push(n);
                }
            }
        }
        let points: Vec<Vec3> = asked.iter().map(|&t| topology.middle(t) + lift).collect();
        let stands = if points.is_empty() { Vec::new() } else { over(&points) };
        rim = asked.into_iter().zip(stands).filter(|(_, stands)| *stands).map(|(t, _)| t).collect();
        held.extend(rim.iter().copied());
    }
    let mut triangles: Vec<usize> = held.iter().copied().collect();
    triangles.sort_unstable();
    let area: f64 = triangles.iter().map(|&t| topology.area(t)).sum();
    let middle = triangles.iter().fold(Vec3::ZERO, |sum, &t| sum + topology.middle(t) * topology.area(t)) / area.max(f64::MIN_POSITIVE);
    let origin = middle - normal * (middle.dot(normal) - level);
    let x = normal.any_perp().normalized().ok_or_else(|| "the face has no direction across it".to_string())?;
    let y = normal.cross(x);
    let flat_of = |p: Vec3| Vec2::new((p - origin).dot(x), (p - origin).dot(y));
    // Its outline: the sides of the held triangles that no other held triangle runs back along,
    // each with whether a step rises from it there (the triangle across lies above the face).
    // Sides are paired off by their two corners, one each way, and not by the scan's own record
    // of which triangle lies across which: where three triangles share an edge, or two run the
    // same way along it, that record is not the same from both sides, and a walk round sides
    // chosen by it stops short (a scan cut even has such edges all over a face). Paired off
    // this way, as many sides enter each corner as leave it, whatever the mesh.
    let mut kept: HashMap<(u32, u32), Vec<bool>> = HashMap::new();
    let mut places: HashMap<u32, Vec2> = HashMap::new();
    for &t in &triangles {
        let Some((ids, at, across)) = topology.sides(t) else { continue };
        for k in 0..3 {
            let (a, b) = (ids[k], ids[(k + 1) % 3]);
            if a == b {
                continue;
            }
            if kept.get_mut(&(b, a)).and_then(Vec::pop).is_some() {
                continue;
            }
            let rises = across[k].is_some_and(|n| !held.contains(&n) && (topology.middle(n) - origin).dot(normal) > 0.5 * tolerance);
            kept.entry((a, b)).or_default().push(rises);
            places.insert(a, flat_of(at[k]));
            places.insert(b, flat_of(at[(k + 1) % 3]));
        }
    }
    let mut next: HashMap<u32, Vec<(u32, bool)>> = HashMap::new();
    let mut ordered: Vec<(&(u32, u32), &Vec<bool>)> = kept.iter().collect();
    ordered.sort_unstable_by_key(|(side, _)| **side);
    for ((a, b), rises) in ordered {
        next.entry(*a).or_default().extend(rises.iter().map(|rises| (*b, *rises)));
    }
    let sides: usize = next.values().map(Vec::len).sum();
    let mut starts: Vec<u32> = next.keys().copied().collect();
    starts.sort_unstable();
    // The sides chained into rings, the face on their left. Where the face touches itself at a
    // point, more than one side leaves it: the walk takes the first one clockwise from the way
    // it came, which is the next side round the same part of the face, so that each ring goes
    // round one part and none is left half walked (a scan's face has such points all along its
    // edge, a triangle hanging on by a corner).
    let place = |v: u32| places.get(&v).copied().unwrap_or(Vec2::ZERO);
    let mut walked: Vec<(Vec<Vec2>, Vec<bool>)> = Vec::new();
    for start in starts {
        while let Some((first, rises)) = next.get_mut(&start).and_then(Vec::pop) {
            let (mut ring, mut risers) = (vec![start], vec![rises]);
            let (mut from, mut at, mut guard) = (start, first, 0usize);
            while at != start && guard <= sides {
                let back = (place(from) - place(at)).angle();
                let Some(leaving) = next.get_mut(&at).filter(|l| !l.is_empty()) else { break };
                let turn = |to: u32| {
                    let clockwise = (back - (place(to) - place(at)).angle()).rem_euclid(std::f64::consts::TAU);
                    if clockwise < 1e-12 { std::f64::consts::TAU } else { clockwise }
                };
                let pick = (0..leaving.len()).min_by(|&a, &b| turn(leaving[a].0).total_cmp(&turn(leaving[b].0))).unwrap_or(0);
                let (to, rises) = leaving.swap_remove(pick);
                ring.push(at);
                risers.push(rises);
                (from, at) = (at, to);
                guard += 1;
            }
            if at == start && ring.len() >= 3 {
                walked.push((ring.into_iter().map(place).collect(), risers));
            }
        }
    }
    // Largest first: the first that goes counter-clockwise is the face's own outline, and must
    // be cut along; a smaller ring whose grown outline will not come out simple is left out (a
    // hole left out is cut over, where there is nothing over the face to cut; an island left out
    // is not cut).
    walked.sort_by(|a, b| enclosed(&b.0).abs().total_cmp(&enclosed(&a.0).abs()));
    let mut rings: Vec<Vec<Vec2>> = Vec::new();
    let mut outline = false;
    for (points, risers) in &walked {
        if enclosed(points).abs() < (LEAST_RING_MARGINS * margin).det_powi(2) {
            continue;
        }
        let main = !outline && enclosed(points) > 0.0;
        // Thinned coarser, up to five times, until the grown ring does not cross itself.
        let simple = (0..6)
            .map(|k| grown(points, risers, tolerance * 1.6f64.det_powi(k), margin))
            .find(|ring| ring.len() >= 3 && !crate::wall_outline::crosses_itself(ring));
        match simple {
            Some(ring) => {
                outline |= main;
                rings.push(ring);
            }
            None if main => return Err("the face's outline crosses itself however it is thinned".into()),
            None => {}
        }
    }
    if !outline {
        let areas: Vec<String> = walked.iter().take(4).map(|(points, _)| format!("{:.1}", enclosed(points))).collect();
        return Err(format!(
            "the face the body stands over has no outline to cut along ({} mm² of it in {} triangles; {} rings of its edge closed out of {sides} sides, the largest enclosing {} mm²)",
            area.round(),
            triangles.len(),
            walked.len(),
            if areas.is_empty() { "nothing".to_owned() } else { areas.join(", ") }
        ));
    }
    rings.sort_by(|a, b| enclosed(b).abs().total_cmp(&enclosed(a).abs()));
    let every = triangles.len().div_ceil(SAMPLES).max(1);
    let samples = triangles.iter().step_by(every).map(|&t| topology.middle(t)).collect();
    Ok(Face { plane: Plane { origin, x, y }, normal, triangles, area, share, rings, samples })
}

/// The area a ring encloses, above 0 counter-clockwise.
fn enclosed(ring: &[Vec2]) -> f64 {
    let n = ring.len();
    (0..n).map(|k| ring[k].cross(ring[(k + 1) % n])).sum::<f64>() / 2.0
}

/// A ring of the face's outline (the face on its left: counter-clockwise round it, clockwise round
/// a hole in it), thinned to its corners and grown: `rises[k]` says a step rises from the side
/// from point `k` to the next. A corner between two sides with no step is moved out by `margin`
/// square to both; one between a step and a side with none is moved out along the step's foot, so
/// the foot runs on straight past the edge; one between two steps stays. Thinned within `within`.
fn grown(points: &[Vec2], rises: &[bool], within: f64, margin: f64) -> Vec<Vec2> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    // Thinned within the larger of `within` and a side of the scan's triangles: the outline
    // steps in and out by a triangle along the face's edge.
    let mut lengths: Vec<f64> = (0..n).map(|k| points[k].dist(points[(k + 1) % n])).collect();
    lengths.sort_by(f64::total_cmp);
    let eps = within.max(lengths[n / 2]);
    let far = (0..n).max_by(|&a, &b| points[a].dist(points[0]).total_cmp(&points[b].dist(points[0]))).unwrap_or(0);
    let at = |k: usize| points[k % n];
    let mut keep = vec![false; n + 1];
    (keep[0], keep[far], keep[n]) = (true, true, true);
    let mut spans = vec![(0usize, far), (far, n)];
    while let Some((i, j)) = spans.pop() {
        if j <= i + 1 {
            continue;
        }
        let (a, b) = (at(i), at(j));
        let along = b - a;
        let length = along.len();
        let off = |k: usize| if length > 1e-12 { ((at(k) - a).cross(along) / length).abs() } else { at(k).dist(a) };
        let Some(worst) = (i + 1..j).max_by(|&p, &q| off(p).total_cmp(&off(q))) else { continue };
        if off(worst) > eps {
            keep[worst] = true;
            spans.push((i, worst));
            spans.push((worst, j));
        }
    }
    let kept: Vec<usize> = (0..n).filter(|&k| keep[k]).collect();
    let m = kept.len();
    if m < 3 {
        return Vec::new();
    }
    // Each kept side runs from kept[k] to the next kept point; a step rises from it if one rises
    // from any of the sides it stands for.
    let risen: Vec<bool> = (0..m)
        .map(|k| {
            let (from, to) = (kept[k], if k + 1 < m { kept[k + 1] } else { n });
            (from..to).any(|side| rises[side % n])
        })
        .collect();
    let corner = |k: usize| points[kept[k % m]];
    let way = |k: usize| (corner(k + 1) - corner(k)).normalized();
    // Out of the face, across a side going `d`: to its right.
    let out = |d: Vec2| Vec2::new(d.y, -d.x);
    (0..m)
        .map(|k| {
            let before = (k + m - 1) % m;
            let (Some(d_in), Some(d_out)) = (way(before), way(k)) else { return corner(k) };
            let moved = match (risen[before], risen[k]) {
                (true, true) => Vec2::ZERO,
                (false, false) => {
                    let across = (out(d_in) + out(d_out)).normalized().unwrap_or_else(|| out(d_out));
                    across * (margin / across.dot(out(d_out)).max(0.5))
                }
                // Along the step's foot, the way that leaves the face across the other side.
                (foot_before, _) => {
                    let (foot, free) = if foot_before { (d_in, out(d_out)) } else { (d_out, out(d_in)) };
                    let lean = foot.dot(free);
                    if lean.abs() < 0.2 { Vec2::ZERO } else { foot * (lean.signum() * margin / lean.abs().max(0.5)) }
                }
            };
            corner(k) + moved
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Scan;

    /// A flat grid of triangles over `x0..x1` by `y0..y1` at height `z` facing up, `cell` across.
    fn sheet(x: (f64, f64), y: (f64, f64), z: f64, cell: f64, positions: &mut Vec<Vec3>, triangles: &mut Vec<[u32; 3]>) {
        let (nx, ny) = (((x.1 - x.0) / cell).round() as u32, ((y.1 - y.0) / cell).round() as u32);
        let base = positions.len() as u32;
        for j in 0..=ny {
            for i in 0..=nx {
                positions.push(Vec3::new(x.0 + cell * f64::from(i), y.0 + cell * f64::from(j), z));
            }
        }
        let at = |i: u32, j: u32| base + j * (nx + 1) + i;
        for j in 0..ny {
            for i in 0..nx {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
    }

    /// An upright wall along Y at `x`, from `z0` up to `z1`, over `y0..y1`, facing +X.
    fn wall(x: f64, y: (f64, f64), z: (f64, f64), cell: f64, positions: &mut Vec<Vec3>, triangles: &mut Vec<[u32; 3]>) {
        let (ny, nz) = (((y.1 - y.0) / cell).round() as u32, ((z.1 - z.0) / cell).round() as u32);
        let base = positions.len() as u32;
        for k in 0..=nz {
            for j in 0..=ny {
                positions.push(Vec3::new(x, y.0 + cell * f64::from(j), z.0 + cell * f64::from(k)));
            }
        }
        let at = |j: u32, k: u32| base + k * (ny + 1) + j;
        for k in 0..nz {
            for j in 0..ny {
                triangles.push([at(j, k), at(j + 1, k), at(j + 1, k + 1)]);
                triangles.push([at(j, k), at(j + 1, k + 1), at(j, k + 1)]);
            }
        }
    }

    fn box_of(ring: &[Vec2]) -> (Vec2, Vec2) {
        ring.iter()
            .fold((ring[0], ring[0]), |(low, high), p| (Vec2::new(low.x.min(p.x), low.y.min(p.y)), Vec2::new(high.x.max(p.x), high.y.max(p.y))))
    }

    /// A block's top face 60 × 40 at z = 20, the body standing over all of it: the piece is the
    /// face less a band along its edges (which the body's walls explain), and the face read is
    /// the whole top, its outline grown a margin past every edge, since nothing rises from any.
    #[test]
    fn a_blocks_top_is_read_whole_and_grown_past_its_edges() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        sheet((0.0, 60.0), (0.0, 40.0), 20.0, 1.0, &mut positions, &mut triangles);
        let scan = Scan::new(&positions, &triangles);
        let topology = Topology::new(&scan);
        let piece: Vec<usize> = (0..topology.triangle_count())
            .filter(|&t| {
                let m = topology.middle(t);
                m.x > 1.0 && m.x < 59.0 && m.y > 1.0 && m.y < 39.0
            })
            .collect();
        let face = face(&topology, &piece, 0.1, 0.5, &|points| vec![true; points.len()]).unwrap();
        assert_eq!(face.triangles.len(), topology.triangle_count(), "the whole top");
        assert!((face.area - 2400.0).abs() < 1e-6 && (face.share - 1.0).abs() < 1e-9);
        assert!(face.normal.dot(Vec3::Z) > 0.999999, "{:?}", face.normal);
        assert!((face.plane.x.cross(face.plane.y) - face.normal).len() < 1e-9 && (face.plane.origin.z - 20.0).abs() < 1e-9);
        assert_eq!(face.rings.len(), 1);
        assert!((enclosed(&face.rings[0]) - 61.0 * 41.0).abs() < 1.0, "{}", enclosed(&face.rings[0]));
        assert_eq!(face.rings[0].len(), 4, "its four corners: {:?}", face.rings[0]);
        assert!(!face.samples.is_empty() && face.samples.iter().all(|p| (p.z - 20.0).abs() < 1e-9));
    }

    /// A step: a floor 20 × 20 at z = 0 with a wall rising 2 from its edge at x = 20 and the
    /// part's top going on beyond it at z = 2. The piece is the floor and the wall's lower part;
    /// the face read is the floor, its outline held at the wall's foot (x = 20) and grown a
    /// margin past the three edges nothing rises from. Where the body stands over only half the
    /// floor, the face ends there.
    #[test]
    fn a_steps_floor_is_held_at_the_foot_of_its_riser() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        sheet((0.0, 20.0), (0.0, 20.0), 0.0, 1.0, &mut positions, &mut triangles);
        let floor = triangles.len();
        wall(20.0, (0.0, 20.0), (0.0, 2.0), 1.0, &mut positions, &mut triangles);
        let risers = triangles.len();
        sheet((20.0, 30.0), (0.0, 20.0), 2.0, 1.0, &mut positions, &mut triangles);
        // The wall faces -X as built (+X by `wall`): turned, so it faces the floor's side.
        for t in &mut triangles[floor..risers] {
            t.swap(1, 2);
        }
        let scan = Scan::new(&positions, &triangles);
        let topology = Topology::new(&scan);
        let piece: Vec<usize> = (0..risers).filter(|&t| t >= floor || topology.middle(t).x > 1.0).collect();
        let read = face(&topology, &piece, 0.1, 0.5, &|points| vec![true; points.len()]).unwrap();
        assert_eq!(read.triangles.len(), floor, "the floor, not the wall or the top");
        assert!(read.share > 0.8 && read.share < 1.0, "{}", read.share);
        // The ring back in the scan's own X and Y.
        let world: Vec<Vec2> =
            read.rings[0].iter().map(|c| read.plane.origin + read.plane.x * c.x + read.plane.y * c.y).map(|p| Vec2::new(p.x, p.y)).collect();
        let (low, high) = box_of(&world);
        assert!((high.x - 20.0).abs() < 1e-6, "held at the wall's foot: {}", high.x);
        assert!(
            (low.x + 0.5).abs() < 1e-6 && (low.y + 0.5).abs() < 1e-6 && (high.y - 20.5).abs() < 1e-6,
            "grown past the open edges: {low:?} {high:?}"
        );
        // The body standing over the floor's first 10 mm only: the face ends there.
        let part: Vec<usize> = (0..floor).filter(|&t| topology.middle(t).x > 1.0 && topology.middle(t).y < 8.0).collect();
        let half = face(&topology, &part, 0.1, 0.5, &|points| points.iter().map(|p| p.y < 10.0).collect()).unwrap();
        assert!((half.area - 200.0).abs() < 1e-6, "{}", half.area);
    }

    /// A boss standing on the face: a top 60 × 40 with a 10 × 10 hole in it where the boss stands,
    /// the boss's walls rising 6 from the hole's edge. The face is the top round the boss: its
    /// outline is grown past the top's four edges and has a ring held at the boss's foot, so the
    /// cut leaves the boss standing.
    #[test]
    fn a_boss_on_the_face_is_left_standing() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        sheet((0.0, 60.0), (0.0, 40.0), 20.0, 1.0, &mut positions, &mut triangles);
        let middle = |t: &[u32; 3], positions: &[Vec3]| (positions[t[0] as usize] + positions[t[1] as usize] + positions[t[2] as usize]) / 3.0;
        triangles.retain(|t| {
            let m = middle(t, &positions);
            !(m.x > 25.0 && m.x < 35.0 && m.y > 15.0 && m.y < 25.0)
        });
        let top = triangles.len();
        // The boss's four walls, each facing out of the boss.
        wall(35.0, (15.0, 25.0), (20.0, 26.0), 1.0, &mut positions, &mut triangles);
        let turned = triangles.len();
        wall(25.0, (15.0, 25.0), (20.0, 26.0), 1.0, &mut positions, &mut triangles);
        for t in &mut triangles[turned..] {
            t.swap(1, 2);
        }
        for (y, flip) in [(15.0, false), (25.0, true)] {
            let base = positions.len() as u32;
            for k in 0..=6u32 {
                for i in 0..=10u32 {
                    positions.push(Vec3::new(25.0 + f64::from(i), y, 20.0 + f64::from(k)));
                }
            }
            for k in 0..6u32 {
                for i in 0..10u32 {
                    let at = |i: u32, k: u32| base + k * 11 + i;
                    let (a, b) = ([at(i, k), at(i + 1, k), at(i + 1, k + 1)], [at(i, k), at(i + 1, k + 1), at(i, k + 1)]);
                    triangles.extend(if flip { [[a[0], a[2], a[1]], [b[0], b[2], b[1]]] } else { [a, b] });
                }
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let topology = Topology::new(&scan);
        // The piece: the top less a band along its outer edges, and the walls' lowest 2 mm.
        let piece: Vec<usize> = (0..topology.triangle_count())
            .filter(|&t| {
                let m = topology.middle(t);
                if t < top { m.x > 1.0 && m.x < 59.0 && m.y > 1.0 && m.y < 39.0 } else { m.z < 22.0 }
            })
            .collect();
        let read = face(&topology, &piece, 0.1, 0.5, &|points| vec![true; points.len()]).unwrap();
        assert_eq!(read.triangles.len(), top, "the top round the boss");
        assert_eq!(read.rings.len(), 2, "{:?}", read.rings);
        assert!((enclosed(&read.rings[0]) - 61.0 * 41.0).abs() < 1.0, "grown past the top's edges: {}", enclosed(&read.rings[0]));
        assert!((enclosed(&read.rings[1]) + 100.0).abs() < 1e-6, "held at the boss's foot, round the other way: {}", enclosed(&read.rings[1]));
    }

    /// A piece that is a corner, a floor and the wall beside it in near equal parts, is no face to
    /// cut back to: whichever of the two most of it lies on, the other lies behind it, not rising
    /// from it. Two walls and a floor, a third each, are no face either: under half on one plane.
    #[test]
    fn a_corner_is_not_a_face() {
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        sheet((0.0, 10.0), (0.0, 10.0), 0.0, 1.0, &mut positions, &mut triangles);
        wall(10.0, (0.0, 10.0), (0.0, 12.0), 1.0, &mut positions, &mut triangles);
        let all = |positions: &[Vec3], triangles: &[[u32; 3]]| {
            let scan = Scan::new(positions, triangles);
            let topology = Topology::new(&scan);
            let piece: Vec<usize> = (0..topology.triangle_count()).collect();
            face(&topology, &piece, 0.1, 0.5, &|points| vec![true; points.len()]).unwrap_err()
        };
        let why = all(&positions, &triangles);
        assert!(why.contains("lies behind the face"), "{why}");
        // A second wall as large, across the first: no plane holds half of it.
        let base = positions.len() as u32;
        for k in 0..=12u32 {
            for i in 0..=10u32 {
                positions.push(Vec3::new(f64::from(i), 10.0, f64::from(k)));
            }
        }
        for k in 0..12u32 {
            for i in 0..10u32 {
                let at = |i: u32, k: u32| base + k * 11 + i;
                triangles.push([at(i, k), at(i + 1, k + 1), at(i + 1, k)]);
                triangles.push([at(i, k), at(i, k + 1), at(i + 1, k + 1)]);
            }
        }
        let why = all(&positions, &triangles);
        assert!(why.contains("not a flat face"), "{why}");
    }
}
