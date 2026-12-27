//! Faces pulled out of a Free Form's open edges, one edge or a whole run of them at once: each
//! edge gets a face, and faces out of edges that meet share a side. Pulled by an offset they are
//! fitted to the scan as Add Face fits one ([`network::with_face`]); pulled straight on they go on
//! the way the surface runs at the edge and leave the scan alone, to reach past it for a trim.

use std::collections::HashMap;

use cad_values::Vec3;
use solidcraft_geom::bspline::NurbsSurface;
use solidcraft_geom::prelude::*;

use crate::curve::Projector;
use crate::merge::unit_knots;
use crate::network::{self, Joins, NetworkError, Side};
use crate::surface::clamped_knots;
use crate::surface_edit::points;
use crate::symmetric::{self, MirrorPlane};

/// An open edge: a face and its side.
pub type Edge = (usize, Side);

/// How far and which way edges are pulled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    /// Every end of every edge moved by this, then put on the scan.
    By(Vec3),
    /// Straight on from the surface by this length, off the scan or not.
    Straight(f64),
}

/// What pulling made: the faces, those added (their places among them, without mirror images),
/// and whether the mirror image was kept, when one was asked for.
#[derive(Clone, Debug)]
pub struct Pulled {
    pub faces: Vec<NurbsSurface>,
    pub added: Vec<usize>,
    pub mirrored: bool,
    /// How far the faces added are from the scan they follow, root mean square and largest, when
    /// that was measured ([`Follow::off`]).
    pub off: Option<(f64, f64)>,
}

/// The scan as faces pulled out of an edge follow it, or a new face from its corners: a place is
/// put on it by going out to the place from the edge or corner a step at a time, each step staying
/// on scan that faces about as it did at the last. The scan's nearest place alone would jump to the
/// other side of a thin wall, where a long pull or a wide face round a curve cuts the corner by
/// more than half the wall.
#[derive(Debug)]
pub struct Follow<'a> {
    on: &'a Projector,
    /// Places along the edges, or the corners, and the way the scan faces there.
    from: Vec<(Vec3, Vec3)>,
}

/// Steps from the edge out to a place, and places along each edge to go out from.
const FOLLOW_STEPS: usize = 8;
const FOLLOW_PLACES: usize = 8;

impl<'a> Follow<'a> {
    pub fn new(on: &'a Projector, faces: &[NurbsSurface], edges: &[Edge]) -> Follow<'a> {
        let from = edges
            .iter()
            .filter_map(|&(f, side)| Some((faces.get(f)?, side)))
            .flat_map(|(face, side)| {
                // The face may face into the part: the scan under it says which way is out.
                let sign = if crate::free_form::facing_score(face, &|p| on.normal(p)) < 0 { -1.0 } else { 1.0 };
                (0..=FOLLOW_PLACES).filter_map(move |k| {
                    let t = k as f64 / FOLLOW_PLACES as f64;
                    let p = side.at(face, t)?;
                    let way = network::normal_along(face, side, t)? * sign;
                    Some((p, on.nearest_facing(p, way).map_or(way, |(_, m)| (way + m).normalized().unwrap_or(way))))
                })
            })
            .collect();
        Follow { on, from }
    }

    /// The scan as a face over `corners` follows it: each clicked on the side of it the face is for.
    pub fn from_corners(on: &'a Projector, corners: [Vec3; 4]) -> Follow<'a> {
        Follow { on, from: corners.into_iter().filter_map(|c| Some((c, on.normal(c)?))).collect() }
    }

    /// How far `faces` are from the scan on the side the edges are on, root mean square and
    /// largest, looked at from places spread evenly across them: the other side of a thin wall
    /// under them does not count.
    pub fn off<'f>(&self, faces: impl IntoIterator<Item = &'f NurbsSurface>) -> Option<(f64, f64)> {
        measured(faces, |p| self.place(p, None, f64::INFINITY))
    }

    /// How far `face` is from the scan under it ([`Follow::under`], within `reach`), root mean square
    /// and largest; `None` with none under it.
    pub fn off_under(&self, face: Option<&NurbsSurface>, reach: f64) -> Option<(f64, f64)> {
        measured(face, |p| self.under(p, None, reach))
    }

    /// `p` put on the scan no farther than `reach`: along `along` where that line meets the scan,
    /// else at its nearest place, on the side the edges are on.
    pub fn place(&self, p: Vec3, along: Option<Vec3>, reach: f64) -> Option<Vec3> {
        let way = self.way_at(p)?;
        along
            .and_then(|d| self.on.along_facing(p, d, way))
            .or_else(|| self.on.nearest_facing(p, way).map(|(q, _)| (q, q.dist(p))))
            .filter(|(_, d)| *d <= reach)
            .map(|(q, _)| q)
    }

    /// `p` put on the scan under it, no farther than `reach`, for a face that may lie over a hole in
    /// the scan: as [`Follow::place`], but `None` where the scan's nearest place is off to one side (the
    /// rim of the hole) and not under it.
    pub fn under(&self, p: Vec3, along: Option<Vec3>, reach: f64) -> Option<Vec3> {
        let way = self.way_at(p)?;
        let (q, d) = match along {
            Some(d) => self.on.along_facing(p, d, way)?,
            None => {
                let (q, normal) = self.on.nearest_facing(p, way)?;
                let to = q - p;
                (to.len() <= 1e-6 || to.dot(normal).abs() >= UNDER * to.len()).then(|| (q, to.len()))?
            }
        };
        (d <= reach).then_some(q)
    }

    /// The way the scan faces at `p`, gone out to from the edge nearest it.
    fn way_at(&self, p: Vec3) -> Option<Vec3> {
        let &(from, mut way) = self.from.iter().min_by(|a, b| a.0.dist(p).total_cmp(&b.0.dist(p)))?;
        for k in 1..FOLLOW_STEPS {
            let (_, m) = self.on.nearest_facing(from + (p - from) * (k as f64 / FOLLOW_STEPS as f64), way)?;
            way = (way + m).normalized().unwrap_or(way);
        }
        Some(way)
    }
}

/// How far places spread evenly across `faces` are from where `on` puts them, root mean square and
/// largest; `None` when it puts none.
fn measured<'f>(faces: impl IntoIterator<Item = &'f NurbsSurface>, on: impl Fn(Vec3) -> Option<Vec3>) -> Option<(f64, f64)> {
    const PLACES: usize = 16;
    let (mut squares, mut n, mut max) = (0.0, 0usize, 0.0f64);
    for face in faces {
        let [[u0, u1], [v0, v1]] = face.domain();
        for k in 0..(PLACES + 1) * (PLACES + 1) {
            let (i, j) = ((k % (PLACES + 1)) as f64 / PLACES as f64, (k / (PLACES + 1)) as f64 / PLACES as f64);
            let Ok(p) = face.eval(u0 + (u1 - u0) * i, v0 + (v1 - v0) * j) else { continue };
            if let Some(q) = on(p) {
                let d = p.dist(q);
                squares += d * d;
                n += 1;
                max = max.max(d);
            }
        }
    }
    (n > 0).then(|| ((squares / n as f64).sqrt(), max))
}

/// The least cosine between the way to a place's nearest scan and the way the scan faces there for
/// the scan to be under the place ([`Follow::under`]).
const UNDER: f64 = 0.9;

/// The points across the faces pulled out of `edges`: as many as the faces they come from have
/// that way (the most of them), so faces side by side share their sides point for point.
pub fn rows(faces: &[NurbsSurface], edges: &[Edge]) -> usize {
    edges
        .iter()
        .filter_map(|&(f, side)| {
            let count = faces.get(f)?.count();
            Some(match side {
                Side::FirstRow | Side::LastRow => count[1],
                Side::FirstColumn | Side::LastColumn => count[0],
            })
        })
        .max()
        .unwrap_or(crate::free_form::LEAST_POINTS)
        .clamp(crate::free_form::LEAST_POINTS, crate::free_form::MOST_POINTS)
}

/// The open edge of `faces` nearest `p`, and how far off it is.
pub fn edge_near(faces: &[NurbsSurface], joins: &Joins, p: Vec3) -> Option<(Edge, f64)> {
    const SAMPLES: usize = 24;
    joins
        .open
        .iter()
        .filter_map(|&(f, side)| {
            let face = faces.get(f)?;
            let on: Vec<Vec3> = (0..=SAMPLES).filter_map(|j| side.at(face, j as f64 / SAMPLES as f64)).collect();
            let off = on
                .windows(2)
                .filter_map(|w| {
                    let [a, b] = w else { return None };
                    let ab = *b - *a;
                    let long = ab.dot(ab);
                    let t = if long > 0.0 { ((p - *a).dot(ab) / long).clamp(0.0, 1.0) } else { 0.0 };
                    Some((*a + ab * t).dist(p))
                })
                .fold(f64::INFINITY, f64::min);
            off.is_finite().then_some(((f, side), off))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Along `edge`, each point's step out from the point next to it inside the face.
fn steps(faces: &[NurbsSurface], edge: Edge) -> Option<Vec<Vec3>> {
    let face = faces.get(edge.0)?;
    let (net, [nu, _]) = (points(face), face.count());
    edge.1
        .indices(face.count())
        .into_iter()
        .map(|k| {
            let inside = match edge.1 {
                Side::FirstRow => k.checked_add(nu),
                Side::LastRow => k.checked_sub(nu),
                Side::FirstColumn => k.checked_add(1),
                Side::LastColumn => k.checked_sub(1),
            }?;
            Some(*net.get(k)? - *net.get(inside)?)
        })
        .collect()
}

/// The way out of the surface at the middle of `edge`, a unit vector.
pub fn outward(faces: &[NurbsSurface], edge: Edge) -> Option<Vec3> {
    let steps = steps(faces, edge)?;
    steps.iter().fold(Vec3::ZERO, |sum, s| sum + *s).normalized()
}

/// The step out at each network point on `edges`: where two of them meet, the mean of the two.
fn steps_of(faces: &[NurbsSurface], joins: &Joins, edges: &[Edge]) -> Option<HashMap<usize, Vec3>> {
    let mut sums: HashMap<usize, (Vec3, f64)> = HashMap::new();
    for &(f, side) in edges {
        for (p, s) in joins.side(faces, f, side).into_iter().zip(steps(faces, (f, side))?) {
            let sum = sums.entry(p).or_insert((Vec3::ZERO, 0.0));
            *sum = (sum.0 + s, sum.1 + 1.0);
        }
    }
    Some(sums.into_iter().map(|(p, (s, n))| (p, s / n)).collect())
}

/// How long the steps out are along `edges`, on the average.
fn step_length(faces: &[NurbsSurface], edges: &[Edge]) -> Option<f64> {
    let (mut sum, mut n) = (0.0, 0.0);
    for &e in edges {
        for s in steps(faces, e)? {
            sum += s.len();
            n += 1.0;
        }
    }
    let mean: f64 = sum / n;
    (mean.is_finite() && mean > 0.0).then_some(mean)
}

/// The face going straight on from `edge` by `length`: its first row the edge. Each line across it
/// is straight, starts the way the surface runs there and is `length` long, so the far edge runs
/// evenly along this one. The first step of each is in proportion to the surface's own there
/// (`mean` the average one), which makes the two tangent all along the edge, not only at points.
fn straight_face(
    faces: &[NurbsSurface],
    joins: &Joins,
    steps: &HashMap<usize, Vec3>,
    edge: Edge,
    rows: usize,
    length: f64,
    mean: f64,
) -> Option<NurbsSurface> {
    let places = network::network_points(faces, joins);
    let ids = joins.side(faces, edge.0, edge.1);
    // Each point of the edge, the way out there, and how far along it the first row is.
    let first = 1.0 / (rows.max(4) - 1) as f64;
    let ends: Vec<(Vec3, Vec3, f64)> = ids
        .iter()
        .map(|p| {
            let step = steps.get(p)?;
            Some((*places.get(*p)?, step.normalized()? * length, (first * step.len() / mean).min(0.5)))
        })
        .collect::<Option<_>>()?;
    net_face(faces, edge, ends.len(), rows, |k, t| {
        let (from, out, near) = ends[k];
        let along = if t <= 0.0 { 0.0 } else { near + (1.0 - near) * (t - first) / (1.0 - first) };
        from + out * along
    })
}

/// A face of `m` × `rows` points, `at(k, t)` the place `t` of the way out from point `k` of `edge`,
/// facing the way the face it comes from does.
fn net_face(faces: &[NurbsSurface], edge: Edge, m: usize, rows: usize, at: impl Fn(usize, f64) -> Vec3) -> Option<NurbsSurface> {
    if m < 4 || rows < 4 {
        return None;
    }
    let mut net: Vec<Vec3> = (0..rows).flat_map(|r| (0..m).map(move |k| (r, k))).map(|(r, k)| at(k, r as f64 / (rows - 1) as f64)).collect();
    // On the edge's own knots, so the two are one curve and not only the same points.
    let knots = |turned: bool| faces.get(edge.0).map(|f| unit_knots(f, edge.1.along(), turned));
    let make = |net: &[Vec3], u: Vec<f64>| NurbsSurface::new([3, 3], [u, clamped_knots(rows)], net, &vec![1.0; net.len()]).ok();
    let made = make(&net, knots(false)?)?;
    let (from, new) = (network::side_normal(faces.get(edge.0)?, edge.1), network::side_normal(&made, Side::FirstRow));
    if from.zip(new).is_some_and(|(a, b)| a.dot(b) < 0.0) {
        net.chunks_mut(m).for_each(<[Vec3]>::reverse);
        return make(&net, knots(true)?);
    }
    Some(made)
}

/// Where the ends of `edges` go when pulled by `delta`: on the scan, or as far as they were taken
/// where there is none near. An end two edges share goes to one place.
fn far_ends(
    faces: &[NurbsSurface],
    joins: &Joins,
    edges: &[Edge],
    delta: Vec3,
    snap: &impl Fn(&[Vec3], Option<Vec3>) -> Vec<Option<Vec3>>,
) -> HashMap<usize, Vec3> {
    let places = network::network_points(faces, joins);
    let mut far = HashMap::new();
    for &(f, side) in edges {
        let ids = joins.side(faces, f, side);
        for p in [ids.first(), ids.last()].into_iter().flatten() {
            if let Some(from) = places.get(*p) {
                far.entry(*p).or_insert_with(|| {
                    let to = *from + delta;
                    snap(&[to], None).first().copied().flatten().unwrap_or(to)
                });
            }
        }
    }
    far
}

/// The faces pulling `edges` would add, quickly and not fitted, to show while a drag goes: pulled
/// by an offset, straight across from each edge with their points on the scan; straight on, as
/// they will be. Empty when there is nothing to show.
pub fn draft(
    faces: &[NurbsSurface],
    joins: &Joins,
    edges: &[Edge],
    pull: Pull,
    snap: impl Fn(&[Vec3], Option<Vec3>) -> Vec<Option<Vec3>>,
) -> Vec<NurbsSurface> {
    let rows = rows(faces, edges);
    match pull {
        Pull::Straight(length) => {
            if !(length.is_finite() && length > 0.0) {
                return Vec::new();
            }
            let Some((mean, steps)) = step_length(faces, edges).zip(steps_of(faces, joins, edges)) else { return Vec::new() };
            edges.iter().filter_map(|e| straight_face(faces, joins, &steps, *e, rows, length, mean)).collect()
        }
        Pull::By(delta) => {
            if !delta.is_finite() || delta.len() < 1e-6 {
                return Vec::new();
            }
            let far = far_ends(faces, joins, edges, delta, &snap);
            let places = network::network_points(faces, joins);
            edges
                .iter()
                .filter_map(|&(f, side)| {
                    let ids = joins.side(faces, f, side);
                    let edge: Vec<Vec3> = ids.iter().filter_map(|p| places.get(*p).copied()).collect();
                    let (a, b) = (*far.get(ids.first()?)?, *far.get(ids.last()?)?);
                    let m = edge.len();
                    net_face(faces, (f, side), m, rows, |k, t| {
                        let out = a + (b - a) * (k as f64 / (m - 1).max(1) as f64);
                        let p = edge[k] + (out - edge[k]) * t;
                        if t > 0.0 { snap(&[p], None).first().copied().flatten().unwrap_or(p) } else { p }
                    })
                })
                .collect()
        }
    }
}

/// `faces` with a face pulled out of each of `edges` (open ones), and with `mirror` (a plane they
/// are a mirror image in, and how near it a point is put onto it) each one's mirror image too. An
/// edge that a mirror image or a face before it has closed by then is left as it is.
pub fn pulled(
    faces: &[NurbsSurface],
    edges: &[Edge],
    pull: Pull,
    mirror: Option<(MirrorPlane, f64)>,
    snap: impl Fn(&[Vec3], Option<Vec3>) -> Vec<Option<Vec3>>,
) -> Result<Pulled, NetworkError> {
    let mut joins = network::joins(faces)?;
    if edges.is_empty() || edges.iter().any(|e| !joins.open.contains(e)) {
        return Err(NetworkError::NotOpen);
    }
    let rows = rows(faces, edges);
    let ends: Vec<Option<[usize; 2]>> = edges
        .iter()
        .map(|&(f, side)| {
            let ids = joins.side(faces, f, side);
            Some([*ids.first()?, *ids.last()?])
        })
        .collect();
    let (mut far, mean) = match pull {
        Pull::By(delta) if delta.is_finite() && delta.len() > 1e-9 => (far_ends(faces, &joins, edges, delta, &snap), 0.0),
        Pull::Straight(length) if length.is_finite() && length > 0.0 => (HashMap::new(), step_length(faces, edges).ok_or(NetworkError::Failed)?),
        _ => return Err(NetworkError::Failed),
    };
    let mut out = Pulled { faces: faces.to_vec(), added: Vec::new(), mirrored: mirror.is_some(), off: None };
    for (&edge, ends) in edges.iter().zip(ends) {
        if !out.added.is_empty() {
            joins = network::joins(&out.faces)?;
        }
        if !joins.open.contains(&edge) {
            continue;
        }
        if out.faces.len() >= network::MOST_FACES {
            return Err(NetworkError::TooManyFaces);
        }
        let new = out.faces.len();
        let [a, b] = ends.ok_or(NetworkError::TooShort)?;
        let made = match pull {
            Pull::By(_) => {
                let to = far.get(&a).copied().zip(far.get(&b).copied()).ok_or(NetworkError::Failed)?;
                network::with_face(&out.faces, &joins, edge.0, edge.1, [to.0, to.1], rows, &snap)?
            }
            Pull::Straight(length) => {
                let steps = steps_of(&out.faces, &joins, edges).ok_or(NetworkError::Failed)?;
                let face = straight_face(&out.faces, &joins, &steps, edge, rows, length, mean).ok_or(NetworkError::TooShort)?;
                if network::flattest_corner(&face) < network::FLAT_DEGREES {
                    return Err(NetworkError::FlatCorner);
                }
                let mut all = out.faces.clone();
                all.push(face);
                all
            }
        };
        out.faces = match mirror.filter(|_| out.mirrored) {
            Some((plane, gap)) => {
                match symmetric::with_twin_face_after(&out.faces, &made, plane, gap).or_else(|| symmetric::with_twin_face(&made, plane, new, gap)) {
                    Some(both) => both,
                    None => {
                        out.mirrored = false;
                        made
                    }
                }
            }
            None => made,
        };
        out.added.push(new);
        // Its far corners as they ended up: the next face's go exactly there, and share the side.
        if let Some(face) = out.faces.get(new) {
            let net = points(face);
            let row = Side::LastRow.indices(face.count());
            let corners: Vec<Vec3> = [row.first(), row.last()].into_iter().flatten().filter_map(|k| net.get(*k).copied()).collect();
            for p in [a, b] {
                if let Some(to) = far.get_mut(&p)
                    && let Some(corner) = corners.iter().min_by(|x, y| x.dist(*to).total_cmp(&y.dist(*to)))
                {
                    *to = *corner;
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use cad_geom::det::DetMath as _;

    use super::*;
    use crate::Scan;
    use crate::curve::Projector;

    fn dome(x: f64, y: f64) -> f64 {
        10.0 - 0.002 * ((x - 60.0).det_powi(2) + 2.0 * (y - 30.0).det_powi(2))
    }

    /// A grid mesh of the dome over 120 × 60, 1 mm squares.
    fn scan() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let positions =
            (0..=60u32).flat_map(|j| (0..=120u32).map(move |i| (f64::from(i), f64::from(j)))).map(|(x, y)| Vec3::new(x, y, dome(x, y))).collect();
        let triangles =
            (0..60u32).flat_map(|j| (0..120u32).map(move |i| j * 121 + i)).flat_map(|k| [[k, k + 1, k + 122], [k, k + 122, k + 121]]).collect();
        (positions, triangles)
    }

    fn snapper(on: &Projector) -> impl Fn(&[Vec3], Option<Vec3>) -> Vec<Option<Vec3>> + '_ {
        |ps: &[Vec3], along: Option<Vec3>| ps.iter().map(|p| along.and_then(|d| on.along(*p, d)).or_else(|| on.nearest(*p)).map(|(q, _)| q)).collect()
    }

    /// The open edges whose middle is near x = `x`, by y.
    fn edges_at(faces: &[NurbsSurface], x: f64) -> Vec<Edge> {
        let joins = network::joins(faces).unwrap();
        let mut found: Vec<(f64, Edge)> =
            joins.open.iter().filter_map(|e| e.1.at(&faces[e.0], 0.5).filter(|p| (p.x - x).abs() < 1.5).map(|p| (p.y, *e))).collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|(_, e)| e).collect()
    }

    /// Two faces side by side in y, 10 to 30 in x: the run of edges along x = 30 is two edges long.
    fn two_faces(on: &Projector) -> Vec<NurbsSurface> {
        let first = one_face(on);
        let joins = network::joins(&first).unwrap();
        let up = *joins.open.iter().find(|e| e.1.at(&first[e.0], 0.5).is_some_and(|p| (p.y - 30.0).abs() < 1.5)).unwrap();
        pulled(&first, &[up], Pull::By(Vec3::new(0.0, 20.0, 0.0)), None, snapper(on)).unwrap().faces
    }

    /// One face, 10 to 30 in x and in y.
    fn one_face(on: &Projector) -> Vec<NurbsSurface> {
        let corners = [Vec3::new(10.0, 10.0, 0.0), Vec3::new(30.0, 10.0, 0.0), Vec3::new(30.0, 30.0, 0.0), Vec3::new(10.0, 30.0, 0.0)];
        let fitting = crate::free_form::Fitting { count: 5, ..Default::default() };
        vec![crate::free_form::fitted(corners, &fitting, snapper(on)).unwrap().surface]
    }

    /// A run of two edges pulled 20 mm: two faces that share a side, on the scan and tangent to
    /// the faces they come from; the corner where the four meet is a grid's, not a red one.
    #[test]
    fn a_run_of_edges_is_pulled_out_as_faces_that_share_their_sides() {
        let (positions, triangles) = scan();
        let scan = Scan::new(&positions, &triangles);
        let on = Projector::new(&scan);
        let faces = two_faces(&on);
        let run = edges_at(&faces, 30.0);
        assert_eq!((faces.len(), run.len()), (2, 2));
        let made = pulled(&faces, &run, Pull::By(Vec3::new(20.0, 0.0, 0.0)), None, snapper(&on)).unwrap();
        assert_eq!((made.faces.len(), made.added.as_slice()), (4, &[2, 3][..]));
        let joins = network::joins(&made.faces).unwrap();
        assert_eq!((joins.seams.len(), joins.open.len(), joins.irregular().count()), (4, 8, 0), "two by two, one shared corner inside");
        assert!(network::worst_kink(&made.faces, &joins) < 0.5, "tangent: {}", network::worst_kink(&made.faces, &joins));
        for f in &made.added {
            let far = Side::LastRow.at(&made.faces[*f], 0.5).unwrap();
            assert!((far.x - 50.0).abs() < 1.5, "out to x = 50: {far:?}");
            for (u, v) in [(0.2, 0.3), (0.5, 0.5), (0.8, 0.9)] {
                let [[u0, u1], [v0, v1]] = made.faces[*f].domain();
                let p = made.faces[*f].eval(u0 + (u1 - u0) * u, v0 + (v1 - v0) * v).unwrap();
                assert!((p.z - dome(p.x, p.y)).abs() < 0.05, "on the scan: {p:?}");
            }
        }
        // The far edges are open, so the run can be pulled again.
        assert_eq!(edges_at(&made.faces, 50.0).len(), 2);
    }

    /// The outside (radius 100) and the inside (97) of a tube scanned over a third of a turn, each
    /// facing out of the wall, 2 mm squares: `n` across and 30 up.
    fn thin_tube() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let (n, h) = (100u32, 30u32);
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        for (radius, out) in [(100.0, true), (97.0, false)] {
            let first = positions.len() as u32;
            for j in 0..=h {
                for i in 0..=n {
                    let a = 0.02 * f64::from(i);
                    positions.push(Vec3::new(radius * a.det_cos(), radius * a.det_sin(), 2.0 * f64::from(j)));
                }
            }
            for k in (0..h).flat_map(|j| (0..n).map(move |i| first + j * (n + 1) + i)) {
                for [a, b, c] in [[k, k + 1, k + n + 2], [k, k + n + 2, k + n + 1]] {
                    triangles.push(if out { [a, b, c] } else { [a, c, b] });
                }
            }
        }
        (positions, triangles)
    }

    /// A face on the outside of a 3 mm wall pulled 60 mm round it in one go stays on the outside,
    /// though a straight line that long runs 4.6 mm under it, nearer the inside; from the face of
    /// the inside it stays inside. (A wheel's barrel, 2026-12-24.)
    #[test]
    fn a_long_pull_round_a_thin_wall_stays_on_its_side() {
        let (positions, triangles) = thin_tube();
        let scan = Scan::new(&positions, &triangles);
        let on = Projector::new(&scan);
        for radius in [100.0, 97.0] {
            let at = |a: f64, z: f64| Vec3::new(radius * a.det_cos(), radius * a.det_sin(), z);
            let corners = [at(0.2, 15.0), at(0.4, 15.0), at(0.4, 45.0), at(0.2, 45.0)];
            let fitting = crate::free_form::Fitting { count: 5, ..Default::default() };
            let faces = vec![crate::free_form::fitted(corners, &fitting, snapper(&on)).unwrap().surface];
            let joins = network::joins(&faces).unwrap();
            let (edge, _) = edge_near(&faces, &joins, at(0.4, 30.0)).unwrap();
            let by = at(1.0, 30.0) - at(0.4, 30.0);
            let follow = Follow::new(&on, &faces, &[edge]);
            let snap = |ps: &[Vec3], along: Option<Vec3>| ps.iter().map(|p| follow.place(*p, along, f64::INFINITY)).collect::<Vec<_>>();
            let shown = draft(&faces, &joins, &[edge], Pull::By(by), snap);
            let made = pulled(&faces, &[edge], Pull::By(by), None, snap).unwrap();
            let (rms, max) = follow.off([&made.faces[1]]).unwrap();
            assert!(rms < 0.1 && max < 0.1, "measured on its own side: {rms}, {max}");
            for (face, most) in [(&shown[0], 0.6), (&made.faces[1], 0.1)] {
                let [[u0, u1], [v0, v1]] = face.domain();
                for k in 0..=80 {
                    let (i, j) = (k % 9, k / 9);
                    let p = face.eval(u0 + (u1 - u0) * f64::from(i) / 8.0, v0 + (v1 - v0) * f64::from(j) / 8.0).unwrap();
                    let r = Vec3::new(p.x, p.y, 0.0).len();
                    assert!((r - radius).abs() < most, "at {r}, wanted {radius}: {p:?}");
                }
            }
        }
    }

    /// The scan coloured under a face on a thin wall is the side the face lies on, though the search
    /// reaches the other side too, and that has more triangles.
    #[test]
    fn a_face_on_a_thin_wall_is_coloured_on_its_own_side() {
        let (positions, mut triangles) = thin_tube();
        // Every inside triangle in three, round its middle.
        let mut positions = positions;
        let inside = triangles.split_off(triangles.len() / 2);
        for [a, b, c] in inside {
            let m = positions.len() as u32;
            positions.push((positions[a as usize] + positions[b as usize] + positions[c as usize]) / 3.0);
            triangles.extend([[a, b, m], [b, c, m], [c, a, m]]);
        }
        let scan = Scan::new(&positions, &triangles);
        let on = Projector::new(&scan);
        for radius in [100.0, 97.0] {
            let at = |a: f64, z: f64| Vec3::new(radius * a.det_cos(), radius * a.det_sin(), z);
            let corners = [at(0.2, 15.0), at(0.8, 15.0), at(0.8, 45.0), at(0.2, 45.0)];
            let fitting = crate::free_form::Fitting { count: 6, ..Default::default() };
            let follow = |p: Vec3| on.nearest_facing(p, Vec3::new(p.x, p.y, 0.0) * (radius - 98.0)).map(|(q, _)| q);
            let face = crate::free_form::fitted(corners, &fitting, |ps, _| ps.iter().map(|p| follow(*p)).collect()).unwrap().surface;
            let mut shade = network::shade(&scan, std::slice::from_ref(&face), 10.0, 40_000);
            let mut values = Vec::new();
            network::shade_values(&mut shade, std::slice::from_ref(&face), None, &mut values);
            let worst = values.iter().fold(0.0f32, |w, v| w.max(v.abs()));
            assert!(values.len() > 200 && worst < 0.2, "radius {radius}: {} points, {worst} mm off", values.len());
            let covered = crate::surface_edit::covered(&scan, &face, 10.0, 40_000);
            let off = covered.iter().map(|p| (Vec3::new(p.x, p.y, 0.0).len() - radius).abs()).fold(0.0, f64::max);
            assert!(covered.len() > 200 && off < 0.2, "covered, radius {radius}: {} points, {off} mm off", covered.len());
        }
    }

    /// Going on round a square corner of a part is still the same side of it.
    #[test]
    fn the_scan_is_followed_round_a_corner() {
        // The top (z 0) and the side (x 40) of a block, 2 mm squares.
        let mut positions = Vec::new();
        for i in 0..=40u32 {
            for j in 0..=20u32 {
                let along = 2.0 * f64::from(i);
                let (x, z) = if along <= 40.0 { (along, 0.0) } else { (40.0, 40.0 - along) };
                positions.push(Vec3::new(x, 2.0 * f64::from(j), z));
            }
        }
        let triangles: Vec<[u32; 3]> =
            (0..40u32).flat_map(|i| (0..20u32).map(move |j| i * 21 + j)).flat_map(|k| [[k, k + 21, k + 22], [k, k + 22, k + 1]]).collect();
        let scan = Scan::new(&positions, &triangles);
        let on = Projector::new(&scan);
        let corners = [Vec3::new(10.0, 10.0, 0.0), Vec3::new(30.0, 10.0, 0.0), Vec3::new(30.0, 30.0, 0.0), Vec3::new(10.0, 30.0, 0.0)];
        let faces =
            vec![crate::free_form::fitted(corners, &crate::free_form::Fitting { count: 5, ..Default::default() }, snapper(&on)).unwrap().surface];
        let joins = network::joins(&faces).unwrap();
        let (edge, _) = edge_near(&faces, &joins, Vec3::new(30.0, 20.0, 0.0)).unwrap();
        let q = Follow::new(&on, &faces, &[edge]).place(Vec3::new(41.0, 20.0, -20.0), None, f64::INFINITY).unwrap();
        assert!(q.dist(Vec3::new(40.0, 20.0, -20.0)) < 1e-6, "on the side: {q:?}");
    }

    /// Straight on: each line across a new face is straight, as long as asked, and
    /// tangent to the surface at the edge, though the dome falls away under it.
    #[test]
    fn straight_on_keeps_the_slope_and_leaves_the_scan() {
        let (positions, triangles) = scan();
        let scan = Scan::new(&positions, &triangles);
        let on = Projector::new(&scan);
        let faces = two_faces(&on);
        let run = edges_at(&faces, 30.0);
        let made = pulled(&faces, &run, Pull::Straight(40.0), None, |ps: &[Vec3], _: Option<Vec3>| vec![None; ps.len()]).unwrap();
        let joins = network::joins(&made.faces).unwrap();
        assert_eq!((made.added.len(), joins.seams.len()), (2, 4));
        assert!(network::worst_kink(&made.faces, &joins) < 0.05, "tangent: {}", network::worst_kink(&made.faces, &joins));
        for f in &made.added {
            let net = points(&made.faces[*f]);
            let [m, rows] = made.faces[*f].count();
            for k in 0..m {
                let (a, b) = (net[k], net[(rows - 1) * m + k]);
                for r in 1..rows - 1 {
                    let p = net[r * m + k];
                    assert!((p - a).cross(b - a).len() < 1e-9 * (b - a).dot(b - a).max(1.0), "straight across");
                }
                assert!((a.dist(b) - 40.0).abs() < 1e-9, "40 mm long: {}", a.dist(b));
            }
            // The dome's slope at x = 30 is 0.12: straight on it is 40 · 0.12 up, the dome's top
            // at x = 70 is 0.0072 · 40 … lower by 0.002 · 40² = 3.2.
            let far = Side::LastRow.at(&made.faces[*f], 0.5).unwrap();
            assert!((far.z - dome(far.x, far.y) - 3.2).abs() < 0.5, "off the scan by its fall: {far:?}");
        }
        // The draft shown while dragging is what is made.
        let shown = draft(&faces, &network::joins(&faces).unwrap(), &run, Pull::Straight(40.0), |ps: &[Vec3], _: Option<Vec3>| vec![None; ps.len()]);
        assert_eq!(shown.len(), 2);
        assert!(points(&shown[0]).iter().zip(points(&made.faces[2])).all(|(a, b)| a.dist(b) < 1e-9));
    }

    /// With a mirror plane each face's image comes too, and an edge its image closes is skipped.
    #[test]
    fn a_mirror_image_is_pulled_out_too() {
        let (positions, triangles) = scan();
        let scan = Scan::new(&positions, &triangles);
        let on = Projector::new(&scan);
        let faces = one_face(&on);
        let plane = MirrorPlane::new(Vec3::new(0.0, 30.0, 0.0), Vec3::Y).unwrap();
        let (faces, _, _) = symmetric::mirrored(&faces, plane, 1.0).unwrap();
        let run = edges_at(&faces, 30.0);
        let whole = pulled(&faces, &run, Pull::By(Vec3::new(20.0, 0.0, 0.0)), Some((plane, 1.0)), snapper(&on)).unwrap();
        assert!(whole.mirrored);
        assert_eq!((faces.len(), whole.faces.len(), whole.added.len()), (2, 4, 1), "one pulled, one its image");
        let joins = network::joins(&whole.faces).unwrap();
        assert!(symmetric::pairs_of(&whole.faces, &joins, plane, 1e-6).is_ok(), "still a mirror image");
        assert_eq!(joins.irregular().count(), 0);
    }

    /// Nothing asked, nowhere to go, an edge that is shared, and junk are refused, not a crash.
    #[test]
    fn what_cannot_be_pulled_is_refused() {
        let (positions, triangles) = scan();
        let scan = Scan::new(&positions, &triangles);
        let on = Projector::new(&scan);
        let faces = two_faces(&on);
        let run = edges_at(&faces, 30.0);
        let seam = network::joins(&faces).unwrap().seams[0];
        let none = |ps: &[Vec3], _: Option<Vec3>| vec![None; ps.len()];
        for (edges, pull) in [
            (&run[..0], Pull::Straight(5.0)),
            (&[(seam.a, seam.a_side)][..], Pull::Straight(5.0)),
            (&[(99, Side::FirstRow)][..], Pull::Straight(5.0)),
            (&run[..], Pull::Straight(0.0)),
            (&run[..], Pull::Straight(f64::NAN)),
            (&run[..], Pull::By(Vec3::ZERO)),
            (&run[..], Pull::By(Vec3::new(f64::INFINITY, 0.0, 0.0))),
        ] {
            assert!(pulled(&faces, edges, pull, None, none).is_err(), "{edges:?} {pull:?}");
            let joins = network::joins(&faces).unwrap();
            let _ = draft(&faces, &joins, edges, pull, none);
        }
    }
}
