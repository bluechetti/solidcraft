//! A coarse mesh made even: its triangles near equal-sided, each about as large as the detail
//! under it asks, after Botsch and Kobbelt's remeshing with a size at every vertex (Dunyach and
//! others' adaptive form). Rounds of four steps: sides longer than four thirds of the size there
//! are split, sides shorter than four fifths of it collapsed, sides flipped where that evens the
//! number of triangles round their ends, and every vertex moved toward the middle of those round
//! it along the surface and put back on the scan. A side where the mesh turns sharply is a
//! crease: it is not flipped, its ends move only along it, and a collapse keeps them on it.
//!
//! A reduction by error alone leaves triangles of every shape (needles along a ridge, a crumple
//! of small ones round a feature too small for the triangles it has), and patches laid on them
//! are as badly shaped. This keeps the reduction's sizes and gives them shape.

use cad_geom::det::DetMath as _;
use std::collections::HashSet;

use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;

/// A side is a crease where its two triangles' normals lean less than this toward each other (a
/// cosine: 40°).
const CREASE: f64 = 0.766;
/// A triangle may turn no more than this (a cosine: 60°) when a vertex of it moves, unless it
/// then faces as the scan under it does, within the same.
const TURNED: f64 = 0.5;
/// The scan turns sharply between two places a step apart when its normals there lean less than
/// this toward each other (a cosine: 30°).
const JUMP: f64 = 0.866;
/// The steps the scan's normal is read at between two triangles' middles.
const STEPS: usize = 8;
/// A side shorter than this share of the size asked at its ends is no crease.
const SMALL: f64 = 0.5;
/// How much a vertex's size may grow along a side, a share of the side's length.
const GRADE: f64 = 0.35;
/// A crease's vertex stands at a bend when its two sides along the crease turn from a straight
/// line by more than this (a cosine: 25°).
const BEND: f64 = 0.906;
/// The same for a rim's vertex (a cosine: 45°).
const RIM_BEND: f64 = 0.707;
/// A rim's vertex this share of its size or less off the line between its neighbours along the
/// rim is a jag of the scan's ragged rim, not a bend.
const RIM_OFF: f64 = 0.15;
/// How far a vertex moves toward the middle of those round it each round.
const STEP: f64 = 0.5;

/// A mesh being made even: triangles gone are left in place, dead.
struct Mesh<'a> {
    pos: &'a mut Vec<Vec3>,
    size: Vec<f64>,
    tris: Vec<[u32; 3]>,
    alive: Vec<bool>,
    /// Each vertex's live triangles.
    at: Vec<Vec<u32>>,
    /// The scan's normal nearest a point.
    facing: &'a (dyn Fn(Vec3) -> Option<Vec3> + Sync),
    /// Whether a side that turns sharply in the mesh is one the scan turns sharply at, as found
    /// this round.
    abrupt: std::cell::RefCell<std::collections::HashMap<(u32, u32), bool>>,
}

fn key(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

impl Mesh<'_> {
    fn corners(&self, t: u32) -> [Vec3; 3] {
        self.tris[t as usize].map(|v| self.pos[v as usize])
    }

    fn normal(&self, t: u32) -> Option<Vec3> {
        let [a, b, c] = self.corners(t);
        (b - a).cross(c - a).normalized()
    }

    /// The live triangles on the side `a`–`b`.
    fn on_side(&self, a: u32, b: u32) -> Vec<u32> {
        self.at[a as usize].iter().copied().filter(|&t| self.tris[t as usize].contains(&b)).collect()
    }

    fn neighbours(&self, v: u32) -> Vec<u32> {
        let mut out: Vec<u32> = self.at[v as usize].iter().flat_map(|&t| self.tris[t as usize]).filter(|&x| x != v).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Whether the side is a crease or a rim: one triangle on it, or two that turn sharply where
    /// the scan itself does. A coarse mesh turns as much across any side on a rounded part of
    /// the scan, which is no crease: the scan's normal is read along the way from one triangle's
    /// middle to the other's, and a crease is where it jumps ([`JUMP`]) rather than comes round.
    /// Nor is a side shorter than [`SMALL`] of the size asked there: a crumple round something
    /// too small for the triangles the mesh may have, which they pass over.
    fn sharp(&self, a: u32, b: u32) -> bool {
        let on = self.on_side(a, b);
        let [s, t] = on.as_slice() else { return true };
        match (self.normal(*s), self.normal(*t)) {
            (Some(m), Some(n)) if m.dot(n) >= CREASE => return false,
            (Some(_), Some(_)) => {}
            _ => return true,
        }
        let ideal = (self.size[a as usize] + self.size[b as usize]) / 2.0;
        if self.pos[a as usize].dist(self.pos[b as usize]) < SMALL * ideal {
            return false;
        }
        if let Some(known) = self.abrupt.borrow().get(&key(a, b)) {
            return *known;
        }
        let middle = |t: u32| {
            let [p, q, r] = self.corners(t);
            (p + q + r) / 3.0
        };
        let (from, to) = (middle(*s), middle(*t));
        let along: Vec<Vec3> = (0..=STEPS).filter_map(|k| (self.facing)(from + (to - from) * (k as f64 / STEPS as f64))).collect();
        let abrupt = along.len() <= STEPS || along.windows(2).any(|w| w[0].dot(w[1]) < JUMP);
        self.abrupt.borrow_mut().insert(key(a, b), abrupt);
        abrupt
    }

    /// The sharp sides at `v`: none on smooth surface, two along a crease or a rim, any other
    /// number at a corner or in a crumple.
    fn sharp_at(&self, v: u32) -> Vec<u32> {
        self.neighbours(v).into_iter().filter(|&w| self.sharp(v, w)).collect()
    }

    /// Whether `v`, with the two sharp sides to `own`, stands at a bend of its crease or rim: the
    /// two turn from a straight line by more than [`BEND`] (a rim's by more than [`RIM_BEND`]: a
    /// sheet's corner). Not on a crease where both are shorter than [`SMALL`] of the size asked
    /// there, nor on a rim where the vertex is within [`RIM_OFF`] of the line between them.
    fn bends(&self, v: u32, own: &[u32]) -> bool {
        let [x, y] = own else { return true };
        let (p, size) = (self.pos[v as usize], self.size[v as usize]);
        let (u, w) = (self.pos[*x as usize] - p, self.pos[*y as usize] - p);
        let rim = self.rim(v);
        if rim {
            // A rim gives way by no more than [`RIM_OFF`] of the size asked there: a jag that far
            // off the line between its neighbours goes; a spike or a strip's end stays, or the
            // scan under it would be left bare.
            let off = (w - u).normalized().map_or(u.len(), |along| (u - along * u.dot(along)).len());
            if off <= RIM_OFF * size {
                return false;
            }
        } else if u.len() < SMALL * size && w.len() < SMALL * size {
            return false;
        }
        let (Some(u), Some(w)) = (u.normalized(), w.normalized()) else { return true };
        -u.dot(w) < if rim { RIM_BEND } else { BEND }
    }

    fn rim(&self, v: u32) -> bool {
        self.neighbours(v).into_iter().any(|w| self.on_side(v, w).len() == 1)
    }

    fn vertex_normal(&self, v: u32) -> Option<Vec3> {
        self.at[v as usize]
            .iter()
            .map(|&t| {
                let [a, b, c] = self.corners(t);
                (b - a).cross(c - a)
            })
            .fold(Vec3::ZERO, |sum, n| sum + n)
            .normalized()
    }

    fn add(&mut self, t: [u32; 3]) {
        let id = self.tris.len() as u32;
        self.tris.push(t);
        self.alive.push(true);
        for v in t {
            self.at[v as usize].push(id);
        }
    }

    fn kill(&mut self, t: u32) {
        self.alive[t as usize] = false;
        for v in self.tris[t as usize] {
            self.at[v as usize].retain(|&x| x != t);
        }
    }

    fn sides(&self) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = self
            .tris
            .iter()
            .zip(&self.alive)
            .filter(|(_, live)| **live)
            .flat_map(|(t, _)| [key(t[0], t[1]), key(t[1], t[2]), key(t[2], t[0])])
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    fn live(&self) -> usize {
        self.alive.iter().filter(|a| **a).count()
    }

    /// Would moving `v` to `p` turn or flatten any of its triangles (those in `but` aside)?
    fn turns(&self, v: u32, p: Vec3, but: &[u32]) -> bool {
        self.at[v as usize].iter().filter(|t| !but.contains(t)).any(|&t| {
            let before = self.corners(t);
            let after = self.tris[t as usize].map(|x| if x == v { p } else { self.pos[x as usize] });
            let (m, n) = ((before[1] - before[0]).cross(before[2] - before[0]), (after[1] - after[0]).cross(after[2] - after[0]));
            match (m.normalized(), n.normalized()) {
                (Some(m), Some(n)) if m.dot(n) >= TURNED => false,
                // Turned, but to face as the scan does there: a crumple laid flat.
                (Some(_), Some(n)) => !(self.facing)((after[0] + after[1] + after[2]) / 3.0).is_some_and(|f| f.dot(n) >= TURNED),
                // A triangle with no area before may gain some; one that loses its area may not.
                (None, Some(_)) => false,
                _ => true,
            }
        })
    }

    /// The side `a`–`b` split at its middle, put on the scan.
    fn split(&mut self, a: u32, b: u32, project: &(dyn Fn(Vec3, Vec3) -> Option<Vec3> + Sync)) {
        let on = self.on_side(a, b);
        if on.is_empty() || on.len() > 2 {
            return;
        }
        let middle = (self.pos[a as usize] + self.pos[b as usize]) / 2.0;
        let normal = on.iter().filter_map(|&t| self.normal(t)).fold(Vec3::ZERO, |sum, n| sum + n).normalized();
        let p = normal.and_then(|n| project(middle, n)).unwrap_or(middle);
        let m = self.pos.len() as u32;
        self.pos.push(p);
        self.size.push((self.size[a as usize] + self.size[b as usize]) / 2.0);
        self.at.push(Vec::new());
        for t in on {
            let tri = self.tris[t as usize];
            let Some(i) = (0..3).find(|&i| tri[i] != a && tri[i] != b) else { continue };
            let (c, x, y) = (tri[i], tri[(i + 1) % 3], tri[(i + 2) % 3]);
            self.kill(t);
            self.add([c, x, m]);
            self.add([c, m, y]);
        }
    }

    /// The side `a`–`b` collapsed, where that keeps the mesh a surface and its creases and rims
    /// where they are. Whether it was.
    fn collapse(&mut self, a: u32, b: u32) -> bool {
        let on = self.on_side(a, b);
        if on.is_empty() || on.len() > 2 {
            return false;
        }
        // The ends' own sharp sides say which may move: one on smooth surface anywhere, one on
        // a crease or rim along it only (the side collapsed is then that crease), a corner not.
        let (sa, sb) = (self.sharp_at(a), self.sharp_at(b));
        let along = self.sharp(a, b);
        let free = |v: u32, own: &Vec<u32>| own.is_empty() || (own.len() == 2 && along && !self.bends(v, own));
        let (keep, gone, p) = match (free(a, &sa), free(b, &sb)) {
            (true, true) if sa.is_empty() == sb.is_empty() => (b, a, (self.pos[a as usize] + self.pos[b as usize]) / 2.0),
            // A smooth end goes to one on a crease, never the other way.
            (true, true) if sa.is_empty() => (b, a, self.pos[b as usize]),
            (true, true) => (a, b, self.pos[a as usize]),
            (true, false) => (b, a, self.pos[b as usize]),
            (false, true) => (a, b, self.pos[a as usize]),
            (false, false) => return false,
        };
        // A rim's side goes only as a rim's side: an inner side between two rims would pinch.
        if on.len() == 2 && self.rim(a) && self.rim(b) {
            return false;
        }
        // A piece's last triangles stay: a small piece lying apart is still part of the scan.
        if self.at[gone as usize].iter().all(|t| on.contains(t)) || self.at[keep as usize].iter().all(|t| on.contains(t)) {
            return false;
        }
        // The two ends share only the corners across the side, or the surface would pinch.
        let (na, nb) = (self.neighbours(a), self.neighbours(b));
        if na.iter().filter(|v| nb.contains(v)).count() != on.len() {
            return false;
        }
        if self.turns(gone, p, &on) || self.turns(keep, p, &on) {
            return false;
        }
        // No side left longer than a split would take.
        let reach = |v: &u32| p.dist(self.pos[*v as usize]) > 4.0 / 3.0 * (self.size[keep as usize] + self.size[*v as usize]) / 2.0;
        if na.iter().chain(&nb).filter(|v| **v != a && **v != b).any(reach) {
            return false;
        }
        for &t in &on {
            self.kill(t);
        }
        for t in self.at[gone as usize].clone() {
            let tri = self.tris[t as usize].map(|v| if v == gone { keep } else { v });
            self.kill(t);
            self.add(tri);
        }
        self.pos[keep as usize] = p;
        self.size[keep as usize] = (self.size[a as usize] + self.size[b as usize]) / 2.0;
        true
    }

    /// The side `a`–`b` flipped to join the corners across it, where that evens the number of
    /// triangles round the four and the surface is smooth there.
    fn flip(&mut self, a: u32, b: u32) {
        let on = self.on_side(a, b);
        let [s, t] = on.as_slice() else { return };
        if self.sharp(a, b) {
            return;
        }
        let across = |t: u32| self.tris[t as usize].into_iter().find(|&v| v != a && v != b);
        let (Some(c), Some(d)) = (across(*s), across(*t)) else { return };
        if c == d || !self.on_side(c, d).is_empty() {
            return;
        }
        let want = |v: u32| if self.rim(v) { 4i64 } else { 6 };
        let off = |v: u32, by: i64| (self.at[v as usize].len() as i64 + by - want(v)).abs();
        if off(a, -1) + off(b, -1) + off(c, 1) + off(d, 1) >= off(a, 0) + off(b, 0) + off(c, 0) + off(d, 0) {
            return;
        }
        // `s` runs a, b, c in its own order or b, a, c: the new pair keeps that turn.
        let tri = self.tris[*s as usize];
        let Some(i) = (0..3).find(|&i| tri[i] == c) else { return };
        let (x, y) = (tri[(i + 1) % 3], tri[(i + 2) % 3]);
        let (new1, new2) = ([c, x, d], [c, d, y]);
        let Some(normal) = self.normal(*s).zip(self.normal(*t)).and_then(|(m, n)| (m + n).normalized()) else { return };
        let sound = |tri: [u32; 3]| {
            let [p, q, r] = tri.map(|v| self.pos[v as usize]);
            let n = (q - p).cross(r - p);
            let longest = p.dist(q).max(q.dist(r)).max(r.dist(p));
            // Upright, and no flatter than a tenth as high as it is long.
            n.normalized().is_some_and(|u| u.dot(normal) > TURNED) && n.len() > 0.1 * longest * longest
        };
        if !sound(new1) || !sound(new2) {
            return;
        }
        self.kill(*s);
        self.kill(*t);
        self.add(new1);
        self.add(new2);
    }

    /// Every vertex moved toward the middle of those round it, along the surface (along its
    /// crease, on one), and put on the scan. Rims and corners stay.
    fn relax(&mut self, project: &(dyn Fn(Vec3, Vec3) -> Option<Vec3> + Sync)) {
        for v in 0..self.pos.len() as u32 {
            if self.at[v as usize].is_empty() {
                continue;
            }
            let p = self.pos[v as usize];
            let sharp = self.sharp_at(v);
            let target = match sharp.as_slice() {
                [] => {
                    let Some(normal) = self.vertex_normal(v) else { continue };
                    // The middle of the triangles round it, each by its area over its size squared:
                    // toward where the mesh is too coarse for its size.
                    let (mut sum, mut weight) = (Vec3::ZERO, 0.0);
                    for &t in &self.at[v as usize] {
                        let [a, b, c] = self.corners(t);
                        let size = self.tris[t as usize].iter().map(|&x| self.size[x as usize]).sum::<f64>() / 3.0;
                        let w = (b - a).cross(c - a).len() / (size * size).max(f64::MIN_POSITIVE);
                        sum += (a + b + c) / 3.0 * w;
                        weight += w;
                    }
                    if !(weight > 0.0) {
                        continue;
                    }
                    let step = sum / weight - p;
                    let along = p + (step - normal * step.dot(normal)) * STEP;
                    project(along, normal).unwrap_or(along)
                }
                // Along its crease: toward the middle of its two ends on it, by the part of the way
                // that lies along the line between them (the rest would flatten a curved crease).
                [x, y] if !self.bends(v, &sharp) => {
                    let (a, b) = (self.pos[*x as usize], self.pos[*y as usize]);
                    let Some(along) = (b - a).normalized() else { continue };
                    p + along * (((a + b) / 2.0 - p).dot(along) * STEP)
                }
                _ => continue,
            };
            if target.is_finite() && !self.turns(v, target, &[]) {
                self.pos[v as usize] = target;
            }
        }
    }
}

/// Each vertex's size from the mesh as it is: the side of an equal-sided triangle as large as
/// the triangles round it, no smaller than `least`, and growing no faster than [`GRADE`] along a
/// side (so the triangles change size gradually).
fn sizes(pos: &[Vec3], tris: &[[u32; 3]], least: f64) -> Vec<f64> {
    let (mut area, mut count) = (vec![0.0f64; pos.len()], vec![0usize; pos.len()]);
    for t in tris {
        let [a, b, c] = t.map(|v| pos[v as usize]);
        let whole = (b - a).cross(c - a).len() / 2.0;
        for &v in t {
            area[v as usize] += whole;
            count[v as usize] += 1;
        }
    }
    let mut size: Vec<f64> =
        area.iter().zip(&count).map(|(a, n)| if *n > 0 { (a / *n as f64 * 4.0 / 3f64.sqrt()).sqrt().max(least) } else { least }).collect();
    let mut sides: Vec<(u32, u32)> = tris.iter().flat_map(|t| [key(t[0], t[1]), key(t[1], t[2]), key(t[2], t[0])]).collect();
    sides.sort_unstable();
    sides.dedup();
    for _ in 0..8 {
        let mut changed = false;
        for &(a, b) in &sides {
            let d = GRADE * pos[a as usize].dist(pos[b as usize]);
            let (sa, sb) = (size[a as usize], size[b as usize]);
            if sa > sb + d {
                size[a as usize] = sb + d;
                changed = true;
            } else if sb > sa + d {
                size[b as usize] = sa + d;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    size
}

/// A triangle is degenerate with an angle under this (2°), or one over what is left of a
/// straight angle after it: a patch laid on it has a corner the kernel's check calls flat.
const DEGENERATE: f64 = 0.035;

impl Mesh<'_> {
    /// The side `a`–`b` collapsed whatever creases or rims its ends are on, onto the end on a rim
    /// (else the one on more creases, else their middle), where that keeps the mesh a surface and
    /// turns no triangle. For a side far shorter than those round it: the crease moves by its
    /// length. Whether it was.
    fn collapse_any(&mut self, a: u32, b: u32) -> bool {
        let on = self.on_side(a, b);
        if on.is_empty() || on.len() > 2 || (on.len() == 2 && self.rim(a) && self.rim(b)) {
            return false;
        }
        let weight = |v: u32| if self.rim(v) { usize::MAX } else { self.sharp_at(v).len() };
        let (wa, wb) = (weight(a), weight(b));
        let (keep, gone, p) = match wa.cmp(&wb) {
            std::cmp::Ordering::Greater => (a, b, self.pos[a as usize]),
            std::cmp::Ordering::Less => (b, a, self.pos[b as usize]),
            std::cmp::Ordering::Equal => (b, a, (self.pos[a as usize] + self.pos[b as usize]) / 2.0),
        };
        if self.at[gone as usize].iter().all(|t| on.contains(t)) || self.at[keep as usize].iter().all(|t| on.contains(t)) {
            return false;
        }
        let (na, nb) = (self.neighbours(a), self.neighbours(b));
        if na.iter().filter(|v| nb.contains(v)).count() != on.len() {
            return false;
        }
        if self.turns(gone, p, &on) || self.turns(keep, p, &on) {
            return false;
        }
        for &t in &on {
            self.kill(t);
        }
        for t in self.at[gone as usize].clone() {
            let tri = self.tris[t as usize].map(|v| if v == gone { keep } else { v });
            self.kill(t);
            self.add(tri);
        }
        self.pos[keep as usize] = p;
        true
    }

    /// The side `a`–`b`, the long side of the flat triangle `flat`, flipped to join the corners
    /// across it, where the two new triangles stand as the triangle beside `flat` does. Whether
    /// it was.
    fn flip_any(&mut self, a: u32, b: u32, flat: u32) -> bool {
        let on = self.on_side(a, b);
        let [s, t] = on.as_slice() else { return false };
        let beside = if *s == flat { *t } else { *s };
        let across = |t: u32| self.tris[t as usize].into_iter().find(|&v| v != a && v != b);
        let (Some(c), Some(d)) = (across(*s), across(*t)) else { return false };
        if c == d || !self.on_side(c, d).is_empty() {
            return false;
        }
        let tri = self.tris[*s as usize];
        let Some(i) = (0..3).find(|&i| tri[i] == c) else { return false };
        let (x, y) = (tri[(i + 1) % 3], tri[(i + 2) % 3]);
        let (new1, new2) = ([c, x, d], [c, d, y]);
        let Some(normal) = self.normal(beside) else { return false };
        let sound = |tri: [u32; 3]| {
            let [p, q, r] = tri.map(|v| self.pos[v as usize]);
            let n = (q - p).cross(r - p);
            let longest = p.dist(q).max(q.dist(r)).max(r.dist(p));
            n.normalized().is_some_and(|u| u.dot(normal) > TURNED) && n.len() > 2.0 * DEGENERATE * longest * longest
        };
        if !sound(new1) || !sound(new2) {
            return false;
        }
        self.kill(*s);
        self.kill(*t);
        self.add(new1);
        self.add(new2);
        true
    }
}

/// The degenerate triangles of `triangles` mended ([`DEGENERATE`]): a needle's short side
/// collapsed, a flat triangle's long side flipped (the triangle taken away, on a rim), whatever
/// creases or rims they are on. How many were. `facing` is the scan's normal nearest a point.
///
/// A few triangles of a coarse mesh stay a hundredth the size of those round them because their
/// vertices are on a crease or a rim, which nothing else moves; the patches on them have corners
/// under 2° or over 178° (about 50 of the own scan's 30,000 to 50,000), and the body fails the
/// kernel's check for them.
pub(crate) fn without_degenerate(positions: &mut Vec<Vec3>, triangles: &mut Vec<[u32; 3]>, facing: &(dyn Fn(Vec3) -> Option<Vec3> + Sync)) -> usize {
    let sound = |t: &[u32; 3]| t.iter().all(|&v| (v as usize) < positions.len()) && t[0] != t[1] && t[1] != t[2] && t[2] != t[0];
    if triangles.is_empty() || !triangles.iter().all(sound) {
        return 0;
    }
    let size = sizes(positions, triangles, 0.0);
    let mut at = vec![Vec::new(); positions.len()];
    for (k, t) in triangles.iter().enumerate() {
        for &v in t {
            at[v as usize].push(k as u32);
        }
    }
    let mut mesh =
        Mesh { pos: positions, size, alive: vec![true; triangles.len()], tris: std::mem::take(triangles), at, facing, abrupt: Default::default() };
    let mut mended = 0;
    for _ in 0..3 {
        let before = mended;
        for t in 0..mesh.tris.len() as u32 {
            if !mesh.alive[t as usize] {
                continue;
            }
            let tri = mesh.tris[t as usize];
            let p = mesh.corners(t);
            let angle = |i: usize| {
                let (u, w) = (p[(i + 1) % 3] - p[i], p[(i + 2) % 3] - p[i]);
                u.normalized().zip(w.normalized()).map_or(0.0, |(u, w)| u.dot(w).clamp(-1.0, 1.0).det_acos())
            };
            let angles = [angle(0), angle(1), angle(2)];
            let Some(widest) = (0..3).max_by(|&i, &j| angles[i].total_cmp(&angles[j])) else { continue };
            let Some(least) = (0..3).min_by(|&i, &j| angles[i].total_cmp(&angles[j])) else { continue };
            let done = if angles[widest] > std::f64::consts::PI - 2.0 * DEGENERATE {
                // Flat: the side across its widest corner.
                let (a, b) = (tri[(widest + 1) % 3], tri[(widest + 2) % 3]);
                match mesh.on_side(a, b).len() {
                    2 => mesh.flip_any(a, b, t),
                    // On a rim: the triangle goes, unless its third corner is on the rim too.
                    1 if !mesh.rim(tri[widest]) && mesh.at[tri[widest] as usize].len() > 1 => {
                        mesh.kill(t);
                        true
                    }
                    _ => false,
                }
            } else if angles[least] < DEGENERATE {
                // A needle: the side across its sharpest corner.
                mesh.collapse_any(tri[(least + 1) % 3], tri[(least + 2) % 3])
            } else {
                false
            };
            mended += usize::from(done);
        }
        if mended == before {
            break;
        }
    }
    *triangles = mesh.tris.iter().zip(&mesh.alive).filter(|(_, live)| **live).map(|(t, _)| *t).collect();
    mended
}

/// `positions` and `triangles` (a surface: no side of more than two triangles) made even over
/// `rounds`, no triangle asked smaller than a side of `least`, into about `most` triangles: the
/// sizes the mesh has are all scaled to ask for that many.
/// `project` puts a point on the scan given the surface's normal there, or says it has none;
/// `facing` is the scan's normal nearest a point.
pub(crate) fn even(
    positions: &mut Vec<Vec3>,
    triangles: &mut Vec<[u32; 3]>,
    least: f64,
    most: usize,
    rounds: usize,
    project: &(dyn Fn(Vec3, Vec3) -> Option<Vec3> + Sync),
    facing: &(dyn Fn(Vec3) -> Option<Vec3> + Sync),
) {
    let sound = |t: &[u32; 3]| t.iter().all(|&v| (v as usize) < positions.len()) && t[0] != t[1] && t[1] != t[2] && t[2] != t[0];
    if triangles.is_empty() || !triangles.iter().all(sound) {
        return;
    }
    let mut size = sizes(positions, triangles, least);
    // The sizes all scaled so the triangles they ask for are no more than `most`.
    let asked: f64 = triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|v| positions[v as usize]);
            let own = t.iter().map(|&v| size[v as usize]).sum::<f64>() / 3.0;
            (b - a).cross(c - a).len() / 2.0 / (3f64.sqrt() / 4.0 * own * own)
        })
        .sum();
    if asked > 0.0 && most > 0 {
        let scale = (asked / most as f64).sqrt();
        size.iter_mut().for_each(|s| *s = (*s * scale).max(least));
    }
    let mut at = vec![Vec::new(); positions.len()];
    for (k, t) in triangles.iter().enumerate() {
        for &v in t {
            at[v as usize].push(k as u32);
        }
    }
    let mut mesh =
        Mesh { pos: positions, size, alive: vec![true; triangles.len()], tris: std::mem::take(triangles), at, facing, abrupt: Default::default() };
    let most_live = 8 * most.max(mesh.tris.len());
    let ideal = |mesh: &Mesh, a: u32, b: u32| (mesh.size[a as usize] + mesh.size[b as usize]) / 2.0;
    for _ in 0..rounds {
        mesh.abrupt.borrow_mut().clear();
        // The longest first, so a long side is halved before its halves are looked at.
        let mut long: Vec<(f64, u32, u32)> = mesh
            .sides()
            .into_iter()
            .map(|(a, b)| (mesh.pos[a as usize].dist(mesh.pos[b as usize]) / ideal(&mesh, a, b), a, b))
            .filter(|(r, _, _)| *r > 4.0 / 3.0)
            .collect();
        long.sort_by(|x, y| y.0.total_cmp(&x.0));
        for (_, a, b) in long {
            // Needles are split before their short sides can go: many more triangles on the way
            // than at the end, but not without end.
            if mesh.live() >= most_live {
                break;
            }
            mesh.split(a, b, project);
        }
        let mut short: Vec<(f64, u32, u32)> = mesh
            .sides()
            .into_iter()
            .map(|(a, b)| (mesh.pos[a as usize].dist(mesh.pos[b as usize]) / ideal(&mesh, a, b), a, b))
            .filter(|(r, _, _)| *r < 4.0 / 5.0)
            .collect();
        short.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut gone: HashSet<u32> = HashSet::new();
        for (_, a, b) in short {
            // A side an earlier collapse changed is looked at again next round.
            if gone.contains(&a) || gone.contains(&b) {
                continue;
            }
            if mesh.pos[a as usize].dist(mesh.pos[b as usize]) < 4.0 / 5.0 * ideal(&mesh, a, b) && mesh.collapse(a, b) {
                gone.extend([a, b]);
            }
        }
        for (a, b) in mesh.sides() {
            mesh.flip(a, b);
        }
        mesh.relax(project);
    }
    *triangles = mesh.tris.iter().zip(&mesh.alive).filter(|(_, live)| **live).map(|(t, _)| *t).collect();
}

/// The holes of `triangles` no wider than `widest` closed: each rim that runs round a hole (not
/// round the outside of its piece) with no two of its vertices farther apart than that, covered
/// by triangles to a vertex at its middle (by one triangle, a rim of three). How many were
/// closed. A hole smaller than the triangles the mesh is to have cannot be kept by them: its rim
/// alone takes a ring of slivers.
pub(crate) fn close_small_holes(positions: &mut Vec<Vec3>, triangles: &mut Vec<[u32; 3]>, widest: f64) -> usize {
    use std::collections::HashMap;
    if !(widest > 0.0) || triangles.iter().flatten().any(|&v| v as usize >= positions.len()) {
        return 0;
    }
    // Each rim side as its triangle runs it, and the pieces of the mesh with their areas.
    let mut uses: HashMap<(u32, u32), usize> = HashMap::new();
    for t in triangles.iter() {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *uses.entry(key(a, b)).or_insert(0) += 1;
        }
    }
    let mut piece = crate::UnionFind::new(positions.len());
    let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
    for t in triangles.iter() {
        piece.join(t[0] as usize, t[1] as usize);
        piece.join(t[1] as usize, t[2] as usize);
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if uses.get(&key(a, b)) == Some(&1) {
                next.entry(a).or_default().push(b);
            }
        }
    }
    let mut area: HashMap<usize, f64> = HashMap::new();
    for t in triangles.iter() {
        let [a, b, c] = t.map(|v| positions[v as usize]);
        *area.entry(piece.find(t[0] as usize)).or_insert(0.0) += (b - a).cross(c - a).len() / 2.0;
    }
    // The rims, each walked once; one through a vertex two rims share is left alone.
    let mut starts: Vec<u32> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut walked: HashSet<u32> = HashSet::new();
    let mut closed = 0;
    for start in starts {
        if walked.contains(&start) {
            continue;
        }
        let mut rim = vec![start];
        let mut simple = true;
        let mut at = start;
        loop {
            walked.insert(at);
            let Some([to]) = next.get(&at).map(Vec::as_slice) else {
                simple = false;
                break;
            };
            if *to == start {
                break;
            }
            if walked.contains(to) || rim.len() > positions.len() {
                simple = false;
                break;
            }
            rim.push(*to);
            at = *to;
        }
        if !simple || rim.len() < 3 {
            continue;
        }
        let points: Vec<Vec3> = rim.iter().map(|&v| positions[v as usize]).collect();
        let wide = points.iter().enumerate().any(|(i, p)| points[i + 1..].iter().any(|q| p.dist(*q) > widest));
        if wide {
            continue;
        }
        let middle = points.iter().fold(Vec3::ZERO, |sum, p| sum + *p) / points.len() as f64;
        let cover: f64 = (0..points.len()).map(|i| (points[i] - middle).cross(points[(i + 1) % points.len()] - middle).len() / 2.0).sum();
        // Round the outside of a small piece the rim's cover is as large as the piece itself.
        if area.get(&piece.find(start as usize)).is_none_or(|whole| *whole < 4.0 * cover) {
            continue;
        }
        if let [a, b, c] = rim.as_slice() {
            triangles.push([*c, *b, *a]);
        } else {
            let m = positions.len() as u32;
            positions.push(middle);
            for i in 0..rim.len() {
                triangles.push([rim[(i + 1) % rim.len()], rim[i], m]);
            }
        }
        closed += 1;
    }
    closed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smallest_angle(t: [Vec3; 3]) -> f64 {
        (0..3)
            .map(|i| {
                let (a, b, c) = (t[i], t[(i + 1) % 3], t[(i + 2) % 3]);
                ((b - a).normalized().zip((c - a).normalized())).map_or(0.0, |(u, v)| u.dot(v).clamp(-1.0, 1.0).det_acos())
            })
            .fold(f64::INFINITY, f64::min)
    }

    fn sides_by_count(triangles: &[[u32; 3]]) -> std::collections::HashMap<(u32, u32), usize> {
        let mut out = std::collections::HashMap::new();
        for t in triangles {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *out.entry(key(a, b)).or_insert(0) += 1;
            }
        }
        out
    }

    /// A flat sheet meshed in needles (a hundred long thin strips) comes out in near
    /// equal-sided triangles, still one sheet with the same rim and area.
    #[test]
    fn a_sheet_of_needles_is_made_even() {
        let (nx, ny) = (100usize, 4usize);
        let mut positions = Vec::new();
        for j in 0..=ny {
            for i in 0..=nx {
                positions.push(Vec3::new(i as f64, j as f64 * 25.0, 0.0));
            }
        }
        let at = |i: usize, j: usize| (j * (nx + 1) + i) as u32;
        let mut triangles = Vec::new();
        for j in 0..ny {
            for i in 0..nx {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        let needles = triangles.iter().filter(|t| smallest_angle(t.map(|v| positions[v as usize])) < 0.2).count();
        assert_eq!(needles, triangles.len(), "every triangle a needle to begin with");
        even(&mut positions, &mut triangles, 0.0, 900, 8, &|p, _| Some(Vec3::new(p.x, p.y, 0.0)), &|_| Some(Vec3::new(0.0, 0.0, 1.0)));
        let area: f64 = triangles.iter().map(|t| t.map(|v| positions[v as usize])).map(|[a, b, c]| (b - a).cross(c - a).len() / 2.0).sum();
        assert!((area - 10_000.0).abs() < 1e-6, "the sheet's area kept: {area}");
        let counts = sides_by_count(&triangles);
        assert!(counts.values().all(|n| *n <= 2), "still a surface");
        let poor = triangles.iter().filter(|t| smallest_angle(t.map(|v| positions[v as usize])) < 0.35).count();
        assert!(poor * 20 < triangles.len(), "{poor} of {} triangles with an angle under 20°", triangles.len());
        assert!(triangles.iter().all(|t| t.map(|v| positions[v as usize]).iter().all(|p| p.z == 0.0)));
    }

    /// A square with a needle in it (two vertices a hundredth of a side apart, one on a crease
    /// the test says is there) and a flat triangle: both are mended, the square still whole.
    #[test]
    fn a_needle_and_a_flat_triangle_are_mended() {
        let p = |x: f64, y: f64| Vec3::new(x, y, 0.0);
        // A fan round the middle, with an extra vertex 0.01 from it and one almost on a side.
        let mut positions = vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(0.0, 10.0), p(5.0, 5.0), p(5.0, 5.01), p(7.5, 2.501)];
        let mut triangles = vec![[0, 1, 4], [1, 6, 4], [1, 2, 6], [6, 2, 4], [2, 5, 4], [2, 3, 5], [3, 4, 5], [3, 0, 4]];
        let area = |positions: &[Vec3], triangles: &[[u32; 3]]| -> f64 {
            triangles.iter().map(|t| t.map(|v| positions[v as usize])).map(|[a, b, c]| (b - a).cross(c - a).z / 2.0).sum()
        };
        assert!((area(&positions, &triangles) - 100.0).abs() < 1e-9);
        let mended = without_degenerate(&mut positions, &mut triangles, &|_| Some(Vec3::new(0.0, 0.0, 1.0)));
        assert!(mended >= 2, "{mended}");
        assert!((area(&positions, &triangles) - 100.0).abs() < 1e-9, "the square whole");
        assert!(triangles.iter().all(|t| smallest_angle(t.map(|v| positions[v as usize])) > 0.035), "{triangles:?}");
        assert!(sides_by_count(&triangles).values().all(|c| *c <= 2));
    }

    /// A sheet with a small hole and a large one: the small one is closed, the large one and the
    /// sheet's own rim are not, and a small piece lying apart is not covered over.
    #[test]
    fn only_holes_smaller_than_asked_are_closed() {
        let n = 30usize;
        let mut positions = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                positions.push(Vec3::new(i as f64, j as f64, 0.0));
            }
        }
        let at = |i: usize, j: usize| (j * (n + 1) + i) as u32;
        let mut triangles = Vec::new();
        for j in 0..n {
            for i in 0..n {
                // A hole of one cell at (5, 5); one of 8 x 8 cells from (15, 15).
                if (i, j) == (5, 5) || ((15..23).contains(&i) && (15..23).contains(&j)) {
                    continue;
                }
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        // A piece of one triangle apart from the sheet.
        let base = positions.len() as u32;
        positions.extend([Vec3::new(50.0, 0.0, 0.0), Vec3::new(51.0, 0.0, 0.0), Vec3::new(50.0, 1.0, 0.0)]);
        triangles.push([base, base + 1, base + 2]);
        let area = |positions: &[Vec3], triangles: &[[u32; 3]]| -> f64 {
            triangles.iter().map(|t| t.map(|v| positions[v as usize])).map(|[a, b, c]| (b - a).cross(c - a).z / 2.0).sum()
        };
        let before = area(&positions, &triangles);
        assert_eq!(close_small_holes(&mut positions, &mut triangles, 3.0), 1);
        // The cell's area gained, the new triangles facing as the sheet does (signed area).
        assert!((area(&positions, &triangles) - before - 1.0).abs() < 1e-9);
        assert!(sides_by_count(&triangles).values().all(|c| *c <= 2));
        assert_eq!(close_small_holes(&mut positions, &mut triangles, 3.0), 0, "nothing left to close");
    }

    /// A roof (two flat sides meeting at a ridge) keeps its ridge: after the mesh is made even
    /// every vertex still lies on one of the two sides, and those that were on the ridge on it.
    #[test]
    fn a_crease_is_kept() {
        let (nx, ny) = (40usize, 8usize);
        let height = |y: f64| 40.0 - (y - 40.0).abs();
        let mut positions = Vec::new();
        for j in 0..=ny {
            for i in 0..=nx {
                let y = j as f64 * 10.0;
                positions.push(Vec3::new(i as f64 * 2.5, y, height(y)));
            }
        }
        let at = |i: usize, j: usize| (j * (nx + 1) + i) as u32;
        let mut triangles = Vec::new();
        for j in 0..ny {
            for i in 0..nx {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        even(&mut positions, &mut triangles, 0.0, 900, 8, &|p, _| Some(Vec3::new(p.x, p.y, height(p.y))), &|p| {
            Vec3::new(0.0, if p.y < 40.0 { -1.0 } else { 1.0 }, 1.0).normalized()
        });
        let used: HashSet<u32> = triangles.iter().flatten().copied().collect();
        assert!(used.iter().all(|&v| (positions[v as usize].z - height(positions[v as usize].y)).abs() < 1e-9), "every vertex on the roof");
        // No triangle spans the ridge: each lies on one side of it.
        for t in &triangles {
            let ys = t.map(|v| positions[v as usize].y);
            assert!(ys.iter().all(|y| *y <= 40.0 + 1e-9) || ys.iter().all(|y| *y >= 40.0 - 1e-9), "a triangle across the ridge: {ys:?}");
        }
        assert!(sides_by_count(&triangles).values().all(|n| *n <= 2));
    }
}
