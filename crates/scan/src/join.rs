//! Two open edges of a Free Form joined: by a new face between them ([`face_between`]), or by one
//! put on the other so that the two are one shared edge ([`edge_onto`]). A face between is fitted to
//! the scan where there is scan under it, and spans smoothly from edge to edge where there is none
//! (a hole in the scan). Edges of different numbers of points are given as many first, which leaves
//! the faces' shape as it was.

use cad_values::Vec3;
use solidcraft_geom::bspline::NurbsSurface;
use solidcraft_geom::prelude::*;

use crate::merge::unit_knots;
use crate::network::{self, Joins, NetworkError};
use crate::pattern::{self, PatternError};
use crate::pull::{self, Edge};
use crate::symmetric::{self, MirrorPlane};

/// Why two edges could not be joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinError {
    /// The two are one edge.
    SameEdge,
    /// They meet at a corner, so no four-sided face fits between them.
    ShareCorner,
    /// One lies on the other already.
    Closed,
    Pattern(PatternError),
}

impl std::fmt::Display for JoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JoinError::SameEdge => f.write_str("that is the same edge twice: choose two open edges"),
            JoinError::ShareCorner => {
                f.write_str("those edges meet at a corner, so no four-sided face fits between them: pull one of them out, or drop one on the other")
            }
            JoinError::Closed => f.write_str("those edges are in the same place already"),
            JoinError::Pattern(e) => e.fmt(f),
        }
    }
}

impl From<PatternError> for JoinError {
    fn from(e: PatternError) -> Self {
        JoinError::Pattern(e)
    }
}

impl From<NetworkError> for JoinError {
    fn from(e: NetworkError) -> Self {
        JoinError::Pattern(e.into())
    }
}

/// What joining made: the faces, the place among them of the face between (not its mirror image)
/// when one was made, the edges sewn (each by its ends), and whether the mirror image was kept,
/// when one was asked for.
#[derive(Clone, Debug)]
pub struct Joined {
    pub faces: Vec<NurbsSurface>,
    pub added: Option<usize>,
    pub sewn: Vec<(Vec3, Vec3)>,
    pub mirrored: bool,
}

/// How far from the straight way across between two edges the scan is still taken as what lies
/// between them, as a share of how far apart they are. A round part bulges by less (a half turn by
/// a half of it, a quarter turn by a fifth); the floor of a pocket the face is to span lies deeper.
pub const BETWEEN: f64 = 0.25;

/// The network points along `edge`, and where they are.
fn along(faces: &[NurbsSurface], joins: &Joins, places: &[Vec3], edge: Edge) -> Vec<(usize, Vec3)> {
    joins.side(faces, edge.0, edge.1).into_iter().filter_map(|p| Some((p, *places.get(p)?))).collect()
}

/// `b`'s points in the order that runs along beside `a`'s: the way round whose ends are nearer.
fn beside(a: &[(usize, Vec3)], mut b: Vec<(usize, Vec3)>) -> Vec<(usize, Vec3)> {
    if let (Some(a0), Some(a1), Some(b0), Some(b1)) = (a.first(), a.last(), b.first(), b.last())
        && a0.1.dist(b1.1) + a1.1.dist(b0.1) < a0.1.dist(b0.1) + a1.1.dist(b1.1)
    {
        b.reverse();
    }
    b
}

/// How far apart two open edges are: the mean distance of their ends, taken the way they run beside
/// each other.
pub fn apart(faces: &[NurbsSurface], a: Edge, b: Edge) -> Option<f64> {
    let ends = |(f, side): Edge| faces.get(f).and_then(|face| side.at(face, 0.0).zip(side.at(face, 1.0)));
    let ((a0, a1), (b0, b1)) = (ends(a)?, ends(b)?);
    Some(0.5 * (a0.dist(b0) + a1.dist(b1)).min(a0.dist(b1) + a1.dist(b0)))
}

/// The open edge that is `edge`'s mirror image in `plane`, if there is one.
fn twin(faces: &[NurbsSurface], joins: &Joins, plane: MirrorPlane, edge: Edge) -> Option<Edge> {
    let places = network::network_points(faces, joins);
    let tolerance = 10.0 * network::ends_tolerance(faces);
    let image: Vec<Vec3> = along(faces, joins, &places, edge).iter().map(|(_, p)| plane.reflect(*p)).collect();
    joins.open.iter().copied().find(|&e| {
        let there = along(faces, joins, &places, e);
        let same = |ahead: bool| {
            there.iter().enumerate().all(|(k, (_, p))| {
                let k = if ahead { k } else { there.len() - 1 - k };
                image.get(k).is_some_and(|q| q.dist(*p) <= tolerance)
            })
        };
        there.len() == image.len() && !there.is_empty() && (same(true) || same(false))
    })
}

/// The faces with `a` and `b` given as many points, how they join, and with a mirror image to keep
/// the two edges' twins (given as many points too).
type Matched = (Vec<NurbsSurface>, Joins, Option<(Edge, Edge)>);

fn matched(faces: &[NurbsSurface], a: Edge, b: Edge, mirror: Option<MirrorPlane>) -> Result<Matched, JoinError> {
    if a == b {
        return Err(JoinError::SameEdge);
    }
    let joins = network::joins(faces)?;
    if !joins.open.contains(&a) || !joins.open.contains(&b) {
        return Err(NetworkError::NotOpen.into());
    }
    let twins = mirror.and_then(|plane| twin(faces, &joins, plane, a).zip(twin(faces, &joins, plane, b)));
    let mut made = pattern::match_counts(faces, a, b)?;
    if let Some((ta, tb)) = twins {
        made = pattern::match_counts(&made, ta, tb)?;
    }
    let joins = network::joins(&made)?;
    Ok((made, joins, twins))
}

/// `faces` with a face between the open edges `a` and `b`, one with both of them, and with any open
/// side that runs from an end of one to an end of the other. It goes on smoothly from the faces it
/// joins where it meets them at a small angle, as Add Face's does ([`network::with_face`]), and is
/// put on the scan by `snap` where that finds any. With `mirror` (a plane, and how near it a point
/// is put onto it) its mirror image comes too, unless it is its own.
pub fn face_between(
    faces: &[NurbsSurface],
    a: Edge,
    b: Edge,
    mirror: Option<(MirrorPlane, f64)>,
    snap: impl Fn(&[Vec3], Option<Vec3>) -> Vec<Option<Vec3>>,
) -> Result<Joined, JoinError> {
    let (matched, joins, twins) = matched(faces, a, b, mirror.map(|m| m.0))?;
    let places = network::network_points(&matched, &joins);
    let from = along(&matched, &joins, &places, a);
    let to = beside(&from, along(&matched, &joins, &places, b));
    let (Some(a0), Some(a1), Some(b0), Some(b1)) = (from.first(), from.last(), to.first(), to.last()) else {
        return Err(NetworkError::TooShort.into());
    };
    let ends = [a0.0, a1.0];
    if ends == [b0.0, b1.0] {
        return Err(JoinError::Closed);
    }
    if ends.contains(&b0.0) || ends.contains(&b1.0) {
        return Err(JoinError::ShareCorner);
    }
    // As many points across as an open side between their ends has, to share it: else as the faces.
    let across = [(a0.0, b0.0), (a1.0, b1.0)].iter().find_map(|&(p, q)| {
        joins.open.iter().find_map(|&(f, side)| {
            let ids = joins.side(&matched, f, side);
            let ends = (*ids.first()?, *ids.last()?);
            (ends == (p, q) || ends == (q, p)).then_some(ids.len())
        })
    });
    let rows = across.unwrap_or_else(|| pull::rows(&matched, &[a, b]));
    let new = matched.len();
    let made = network::with_face(&matched, &joins, a.0, a.1, [b0.1, b1.1], rows, snap)?;
    let own_image = twins.is_some_and(|(ta, tb)| (ta, tb) == (b, a) || (ta, tb) == (a, b));
    let both = mirror.and_then(|(plane, gap)| {
        if own_image {
            return symmetric::made_exact(&made, plane, gap);
        }
        symmetric::with_twin_face_after(&matched, &made, plane, gap).or_else(|| symmetric::with_twin_face(&made, plane, new, gap))
    });
    Ok(Joined { mirrored: both.is_some(), faces: both.unwrap_or(made), added: Some(new), sewn: Vec::new() })
}

/// `faces` with the open edge `a` put on the open edge `b`, which stays: the two are one shared edge
/// from then on. The face `a` is on is stretched to reach over, its far side staying where it is,
/// and put on the scan by `snap` where that finds any. Other open edges whose ends then meet are
/// sewn too, as when a corner is dropped on another. With `mirror` (a plane, and how near it a
/// point is put onto it) the mirror image of `a` goes onto that of `b`; an edge dropped on its own
/// mirror image meets it on the plane.
pub fn edge_onto(
    faces: &[NurbsSurface],
    a: Edge,
    b: Edge,
    mirror: Option<(MirrorPlane, f64)>,
    snap: impl Fn(&[Vec3], Option<Vec3>) -> Vec<Option<Vec3>>,
) -> Result<Joined, JoinError> {
    let (matched, joins, twins) = matched(faces, a, b, mirror.map(|m| m.0))?;
    let places = network::network_points(&matched, &joins);
    let pairs = |a: Edge, b: Edge| {
        let from = along(&matched, &joins, &places, a);
        let to = beside(&from, along(&matched, &joins, &places, b));
        (from, to)
    };
    let (from, to) = pairs(a, b);
    let (Some(first), Some(last)) = (to.first(), to.last()) else { return Err(NetworkError::TooShort.into()) };
    if from.iter().zip(&to).all(|(p, q)| p.0 == q.0) {
        return Err(JoinError::Closed);
    }
    let onto_image = twins.is_some_and(|(ta, _)| ta == b);
    let mut moves: Vec<(usize, Vec3)> = Vec::new();
    let mut sewn = Vec::new();
    match (mirror, twins) {
        (Some((plane, _)), _) if onto_image => {
            for (p, q) in from.iter().zip(&to) {
                let middle = plane.onto((p.1 + q.1) * 0.5);
                moves.extend([(p.0, middle), (q.0, middle)]);
            }
            sewn.push((plane.onto((from[0].1 + first.1) * 0.5), plane.onto((from[from.len() - 1].1 + last.1) * 0.5)));
        }
        (Some(_), Some((ta, tb))) if (ta, tb) != (a, b) => {
            for (a, b) in [(a, b), (ta, tb)] {
                let (from, to) = pairs(a, b);
                moves.extend(from.iter().zip(&to).map(|(p, q)| (p.0, q.1)));
                sewn.extend(to.first().zip(to.last()).map(|(s, e)| (s.1, e.1)));
            }
        }
        _ => {
            moves.extend(from.iter().zip(&to).map(|(p, q)| (p.0, q.1)));
            sewn.push((first.1, last.1));
        }
    }
    // The faces whose edges move, and those edges; the edges they are put on stay.
    let mut moving: Vec<Edge> = vec![a];
    if onto_image {
        moving.push(b);
    } else {
        moving.extend(twins.map(|(ta, _)| ta).filter(|ta| *ta != a));
    }
    let stays: Vec<usize> = if onto_image {
        Vec::new()
    } else {
        std::iter::once(b).chain(twins.map(|(_, tb)| tb)).flat_map(|e| joins.side(&matched, e.0, e.1)).collect()
    };
    let moved = stretched(&matched, &joins, &places, &moving, &moves, &stays);
    let made = network::with_network_points(&matched, &joins, &moved).ok_or(NetworkError::Failed)?;
    // Sew what else now meets, reading the network from a corner put where it is.
    let after = network::joins(&made)?;
    let corner = after.corners.first().map(|c| c.point).ok_or(NetworkError::Failed)?;
    let at = *network::network_points(&made, &after).get(corner).ok_or(NetworkError::Failed)?;
    let welded = network::welded(&made, &after, corner, at).ok_or(NetworkError::Failed)?;
    sewn.extend(welded.sewn);
    let mut faces = welded.faces;
    let mut mirrored = mirror.is_some_and(|(plane, _)| twins.is_some() && symmetric::made_exact(&faces, plane, 1e-6).is_some());
    if let Some(on_scan) = settled(&faces, &moving, snap) {
        match mirror.filter(|_| mirrored) {
            Some((plane, gap)) => match symmetric::made_exact(&on_scan, plane, gap) {
                Some(exact) => faces = exact,
                None => mirrored = false,
            },
            None => faces = on_scan,
        }
    }
    Ok(Joined { faces, added: None, sewn, mirrored })
}

/// The network's points with those of the edges `moving` put where `moves` says and their faces
/// stretched after them: each row of a face goes by less the farther in it is, the side across from
/// the edge not at all. The points `stays` lists do not move.
fn stretched(faces: &[NurbsSurface], joins: &Joins, places: &[Vec3], moving: &[Edge], moves: &[(usize, Vec3)], stays: &[usize]) -> Vec<Vec3> {
    let mut out = places.to_vec();
    let by = |p: usize| moves.iter().find(|m| m.0 == p).zip(places.get(p)).map(|(m, from)| m.1 - *from);
    for &(f, side) in moving {
        let (Some(face), Some(ids)) = (faces.get(f), joins.of.get(f)) else { continue };
        let across = 1 - side.along().min(1);
        let shares = greville(face, across);
        let from_end = matches!(side, network::Side::LastRow | network::Side::LastColumn);
        let [nu, _] = face.count();
        // A point on both sides of a closed face is moved once.
        let mut done = std::collections::HashSet::new();
        let edge = joins.side(faces, f, side);
        for (k, &p) in ids.iter().enumerate() {
            let (i, j) = (k % nu, k / nu);
            let (on, row) = if across == 1 { (i, j) } else { (j, i) };
            let at = shares.get(row).copied().unwrap_or(0.0);
            let share = if from_end { at } else { 1.0 - at };
            if let (Some(d), Some(q), true) = (edge.get(on).and_then(|e| by(*e)), out.get_mut(p), done.insert(p)) {
                *q += d * share;
            }
        }
    }
    for &p in stays {
        if let (Some(q), Some(was)) = (out.get_mut(p), places.get(p)) {
            *q = *was;
        }
    }
    for &(p, to) in moves {
        if let Some(q) = out.get_mut(p) {
            *q = to;
        }
    }
    out
}

/// Where along `face`'s direction `d` each of its rows of points has the most say, 0 to 1: rows moved
/// by these shares stretch the surface evenly.
fn greville(face: &NurbsSurface, d: usize) -> Vec<f64> {
    let knots = unit_knots(face, d, false);
    let degree = face.degree().get(d).copied().unwrap_or(3).max(1);
    let count = face.count().get(d).copied().unwrap_or(0);
    (0..count).map(|i| knots.iter().skip(i + 1).take(degree).sum::<f64>() / degree as f64).collect()
}

/// The faces `moving` are of put on the scan by `snap`, between the edge moved and the side across
/// from it, which both stay. Where there is no scan they keep the shape they have. `None` when the
/// scan is met nowhere.
fn settled(faces: &[NurbsSurface], moving: &[Edge], snap: impl Fn(&[Vec3], Option<Vec3>) -> Vec<Option<Vec3>>) -> Option<Vec<NurbsSurface>> {
    const PLACES: usize = 12;
    const ROUNDS: usize = 3;
    let joins = network::joins(faces).ok()?;
    let mut free = vec![false; joins.len()];
    for p in moving.iter().filter_map(|(f, _)| joins.of.get(*f)).flatten() {
        *free.get_mut(*p)? = true;
    }
    for &(f, side) in moving {
        for p in joins.side(faces, f, side).into_iter().chain(joins.side(faces, f, side.opposite())) {
            *free.get_mut(p)? = false;
        }
    }
    let touched: Vec<usize> =
        (0..faces.len()).filter(|f| joins.of.get(*f).is_some_and(|ids| ids.iter().any(|p| free.get(*p).copied().unwrap_or(false)))).collect();
    let mut faces = faces.to_vec();
    let mut met = false;
    for _ in 0..ROUNDS {
        let mut goals = Vec::new();
        for &f in &touched {
            let face = faces.get(f)?;
            let [[u0, u1], [v0, v1]] = face.domain();
            let at = |k: usize| k as f64 / PLACES as f64;
            let on: Vec<(f64, f64, Vec3)> = (0..(PLACES + 1) * (PLACES + 1))
                .map(|k| (u0 + (u1 - u0) * at(k % (PLACES + 1)), v0 + (v1 - v0) * at(k / (PLACES + 1))))
                .filter_map(|(u, v)| Some((u, v, face.eval(u, v).ok()?)))
                .collect();
            let points: Vec<Vec3> = on.iter().map(|o| o.2).collect();
            for (&(u, v, p), to) in on.iter().zip(snap(&points, None)) {
                met |= to.is_some();
                goals.push(network::Goal { face: f, u, v, to: to.unwrap_or(p), weight: if to.is_some() { 1.0 } else { 0.1 } });
            }
        }
        if !met {
            return None;
        }
        let moves = network::Moves { free: &free, goals: &goals, tangent: 40.0, even: 1e-3, bend: 1e-4, also_smooth: &[] };
        faces = network::moved(&faces, &joins, &moves)?;
    }
    Some(faces)
}

#[cfg(test)]
mod tests {
    use cad_geom::det::DetMath as _;

    use super::*;
    use crate::Scan;
    use crate::curve::Projector;
    use crate::pull::Follow;

    fn dome(x: f64, y: f64) -> f64 {
        10.0 - 0.002 * ((x - 60.0).det_powi(2) + 2.0 * (y - 30.0).det_powi(2))
    }

    /// A grid mesh of the dome over 120 × 60, 1 mm squares, those `out` says left out.
    fn scan(out: impl Fn(f64, f64) -> bool) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let positions =
            (0..=60u32).flat_map(|j| (0..=120u32).map(move |i| (f64::from(i), f64::from(j)))).map(|(x, y)| Vec3::new(x, y, dome(x, y))).collect();
        let triangles = (0..60u32)
            .flat_map(|j| (0..120u32).map(move |i| (i, j)))
            .filter(|&(i, j)| !out(f64::from(i) + 0.5, f64::from(j) + 0.5))
            .map(|(i, j)| j * 121 + i)
            .flat_map(|k| [[k, k + 1, k + 122], [k, k + 122, k + 121]])
            .collect();
        (positions, triangles)
    }

    /// A face over x `x`, y `y`, `count` points each way.
    fn face(x: [f64; 2], y: [f64; 2], count: usize) -> NurbsSurface {
        let (positions, triangles) = scan(|_, _| false);
        let whole = Scan::new(&positions, &triangles);
        let on = Projector::new(&whole);
        let corners = [(x[0], y[0]), (x[1], y[0]), (x[1], y[1]), (x[0], y[1])].map(|(x, y)| Vec3::new(x, y, dome(x, y)));
        let fitting = crate::free_form::Fitting { count, ..Default::default() };
        crate::free_form::fitted(corners, &fitting, |ps, _| ps.iter().map(|p| on.nearest(*p).map(|(q, _)| q)).collect()).unwrap().surface
    }

    /// The open edge whose middle is nearest (`x`, `y`).
    fn edge(faces: &[NurbsSurface], x: f64, y: f64) -> Edge {
        pull::edge_near(faces, &network::joins(faces).unwrap(), Vec3::new(x, y, dome(x, y))).unwrap().0
    }

    fn join(
        faces: &[NurbsSurface],
        a: Edge,
        b: Edge,
        mirror: Option<(MirrorPlane, f64)>,
        out: impl Fn(f64, f64) -> bool,
    ) -> Result<Joined, JoinError> {
        let (positions, triangles) = scan(out);
        let scan = Scan::new(&positions, &triangles);
        let on = Projector::new(&scan);
        let follow = Follow::new(&on, faces, &[a, b]);
        let reach = BETWEEN * apart(faces, a, b).unwrap();
        face_between(faces, a, b, mirror, |ps, along| ps.iter().map(|p| follow.under(*p, along, reach)).collect())
    }

    fn nowhere(ps: &[Vec3], _: Option<Vec3>) -> Vec<Option<Vec3>> {
        vec![None; ps.len()]
    }

    fn on_dome(ps: &[Vec3], _: Option<Vec3>) -> Vec<Option<Vec3>> {
        ps.iter().map(|p| Some(Vec3::new(p.x, p.y, dome(p.x, p.y)))).collect()
    }

    /// The two sides of every seam are one curve, not only the same points.
    fn no_cracks(faces: &[NurbsSurface]) {
        for s in &network::joins(faces).unwrap().seams {
            for t in (0..=32).map(|k| f64::from(k) / 32.0) {
                let (p, q) = (s.a_side.at(&faces[s.a], t).unwrap(), s.b_side.at(&faces[s.b], if s.reversed { 1.0 - t } else { t }).unwrap());
                assert!(p.dist(q) < 1e-9, "{s:?} at {t}: {}", p.dist(q));
            }
        }
    }

    /// How far face `f` is from the dome at worst.
    fn off(f: &NurbsSurface) -> f64 {
        let [[u0, u1], [v0, v1]] = f.domain();
        (0..=100)
            .map(|k| f.eval(u0 + (u1 - u0) * f64::from(k % 11) / 10.0, v0 + (v1 - v0) * f64::from(k / 11) / 10.0).unwrap())
            .fold(0.0, |m, p| m.max((p.z - dome(p.x, p.y)).abs()))
    }

    /// Two faces 20 mm apart joined: one piece, tangent, on the scan; with the scan missing between
    /// them the face still spans about the dome's own shape in the middle, where the straight way across
    /// is 0.2 mm under it (20² × 0.002 / 4), and nowhere worse than that. Edges of 5 and 6 or 7
    /// points are matched and share one curve with it.
    #[test]
    fn a_face_between_two_edges_joins_them_over_scan_or_hole() {
        for (count, hole) in [(5, false), (6, false), (7, false), (5, true), (6, true), (7, true)] {
            let faces = vec![face([10.0, 30.0], [20.0, 40.0], 5), face([50.0, 70.0], [18.0, 42.0], count)];
            let (a, b) = (edge(&faces, 30.0, 30.0), edge(&faces, 50.0, 30.0));
            assert!((apart(&faces, a, b).unwrap() - 20.0).abs() < 0.5);
            let made = join(&faces, a, b, None, |x, _| hole && x > 31.0 && x < 49.0).unwrap();
            let joins = network::joins(&made.faces).unwrap();
            assert_eq!((made.faces.len(), made.added, joins.seams.len(), joins.open.len()), (3, Some(2), 2, 8), "{count} {hole}");
            assert!(network::connected(&made.faces, &joins));
            assert!(network::worst_kink(&made.faces, &joins) < 0.5, "{count} {hole}: {}", network::worst_kink(&made.faces, &joins));
            assert_eq!(joins.smooth.iter().map(|t| t.seam).collect::<std::collections::BTreeSet<_>>().len(), 2, "tangent to both");
            no_cracks(&made.faces);
            let new = &made.faces[2];
            assert!(off(new) < if hole { 0.2 } else { 0.03 }, "{count} {hole}: {}", off(new));
            let [[u0, u1], [v0, v1]] = new.domain();
            let middle = new.eval(0.5 * (u0 + u1), 0.5 * (v0 + v1)).unwrap();
            assert!((middle.z - dome(middle.x, middle.y)).abs() < 0.05, "{count} {hole}: {middle:?}");
        }
    }

    /// The last side of a ring of faces closed: the face between shares all four of its sides, those
    /// it was not asked to join too, though the far edge lies a little off the scan.
    #[test]
    fn a_face_between_shares_the_open_sides_between_its_ends() {
        let whole: Vec<NurbsSurface> = {
            let first = vec![face([10.0, 30.0], [10.0, 25.0], 5)];
            let (positions, triangles) = scan(|_, _| false);
            let s = Scan::new(&positions, &triangles);
            let on = Projector::new(&s);
            let snap = |ps: &[Vec3], along: Option<Vec3>| -> Vec<Option<Vec3>> {
                ps.iter().map(|p| along.and_then(|d| on.along(*p, d)).or_else(|| on.nearest(*p)).map(|(q, _)| q)).collect()
            };
            let grow = |faces: &[NurbsSurface], at: &[(f64, f64)], by: Vec3| {
                let edges: Vec<Edge> = at.iter().map(|&(x, y)| edge(faces, x, y)).collect();
                pull::pulled(faces, &edges, pull::Pull::By(by), None, snap).unwrap().faces
            };
            let two = grow(&first, &[(30.0, 17.0)], Vec3::new(20.0, 0.0, 0.0));
            let three = grow(&two, &[(50.0, 17.0)], Vec3::new(20.0, 0.0, 0.0));
            // Up from the outer two only: an opening of one face between them.
            let four = grow(&three, &[(20.0, 25.0)], Vec3::new(0.0, 15.0, 0.0));
            grow(&four, &[(60.0, 25.0)], Vec3::new(0.0, 15.0, 0.0))
        };
        let (a, b) = (edge(&whole, 30.0, 32.0), edge(&whole, 50.0, 32.0));
        // The far edge 0.05 mm off the scan: it must be met where it is.
        let joins = network::joins(&whole).unwrap();
        let far = joins.side(&whole, b.0, b.1);
        let mut places = network::network_points(&whole, &joins);
        for p in &far {
            places[*p].z += 0.05;
        }
        let whole = network::with_network_points(&whole, &joins, &places).unwrap();
        let made = join(&whole, a, b, None, |_, _| false).unwrap();
        let joins = network::joins(&made.faces).unwrap();
        let open_of_new = joins.open.iter().filter(|e| Some(e.0) == made.added).count();
        no_cracks(&made.faces);
        assert_eq!((made.faces.len(), open_of_new), (6, 1), "shared on three sides, open on the fourth");
    }

    /// An edge dropped on one 3 mm away, or 14 mm: one edge, the other one where it was, the face
    /// stretched over the gap from its far side, which stays, and on the dome where there is scan.
    #[test]
    fn an_edge_put_on_another_stretches_its_face_over_the_gap() {
        for (gap, scanned) in [(3.0, true), (14.0, true), (14.0, false)] {
            let faces = vec![face([10.0, 30.0], [20.0, 40.0], 5), face([30.0 + gap, 53.0], [20.0, 40.0], 6)];
            let (a, b) = (edge(&faces, 30.0, 30.0), edge(&faces, 30.0 + gap, 30.0));
            let scan = |ps: &[Vec3], _: Option<Vec3>| ps.iter().map(|p| scanned.then(|| Vec3::new(p.x, p.y, dome(p.x, p.y)))).collect::<Vec<_>>();
            let made = edge_onto(&faces, a, b, None, scan).unwrap();
            let joins = network::joins(&made.faces).unwrap();
            assert_eq!((made.faces.len(), joins.seams.len(), joins.open.len(), made.sewn.len()), (2, 1, 6, 1));
            no_cracks(&made.faces);
            let far = a.1.opposite();
            for t in (0..=8).map(|k| f64::from(k) / 8.0) {
                let moved = far.at(&made.faces[0], t).unwrap().dist(far.at(&faces[0], t).unwrap());
                assert!(moved < 1e-9, "{gap} {scanned}: the far side stays: {moved} at {t}");
            }
            let same = |u: f64, v: f64| made.faces[1].eval(u, v).unwrap().dist(faces[1].eval(u, v).unwrap()) < 1e-9;
            assert!(same(0.0, 0.3) && same(0.4, 0.6) && same(1.0, 0.9), "the edge dropped on stays, and its face");
            assert!(off(&made.faces[0]) < if scanned { 0.05 } else { 0.5 }, "{gap} {scanned}: {}", off(&made.faces[0]));
            assert!(network::flattest_corner(&made.faces[0]) > 45.0);
            let again = edge_onto(&made.faces, a, b, None, scan).unwrap_err();
            assert_eq!(again, JoinError::Pattern(PatternError::Network(NetworkError::NotOpen)));
        }
    }

    /// With Symmetry: a face between an edge and its mirror image is its own image, one face; one
    /// on a side of the plane gets its image too; an edge dropped on its image meets it on the plane.
    #[test]
    fn joining_keeps_the_mirror_image() {
        let plane = MirrorPlane::new(Vec3::new(60.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)).unwrap();
        let near = face([35.0, 50.0], [20.0, 40.0], 5);
        let far = face([10.0, 25.0], [20.0, 40.0], 5);
        let image = |f: &NurbsSurface| symmetric::mirror_face(f, plane).unwrap();
        let faces = vec![near.clone(), image(&near), far.clone(), image(&far)];
        let exact = |faces: &[NurbsSurface]| symmetric::pairs_of(faces, &network::joins(faces).unwrap(), plane, 1e-6).is_ok();
        let across = join(&faces, edge(&faces, 50.0, 30.0), edge(&faces, 70.0, 30.0), Some((plane, 1.0)), |_, _| false).unwrap();
        assert_eq!((across.faces.len(), across.mirrored, exact(&across.faces)), (5, true, true));
        let side = join(&faces, edge(&faces, 25.0, 30.0), edge(&faces, 35.0, 30.0), Some((plane, 1.0)), |_, _| false).unwrap();
        assert_eq!((side.faces.len(), side.mirrored, exact(&side.faces)), (6, true, true));
        let seams = |f: &[NurbsSurface]| network::joins(f).unwrap().seams.len();
        assert_eq!((seams(&across.faces), seams(&side.faces)), (2, 4));
        let met = edge_onto(&faces, edge(&faces, 50.0, 30.0), edge(&faces, 70.0, 30.0), Some((plane, 1.0)), nowhere).unwrap();
        assert_eq!((seams(&met.faces), met.mirrored), (1, true));
        assert!(met.sewn.iter().all(|(p, q)| plane.side(*p).abs() + plane.side(*q).abs() < 1e-9), "on the plane: {:?}", met.sewn);
        let two = edge_onto(&faces, edge(&faces, 25.0, 30.0), edge(&faces, 35.0, 30.0), Some((plane, 1.0)), on_dome).unwrap();
        assert_eq!((seams(&two.faces), two.mirrored, two.sewn.len()), (2, true, 2));
    }

    /// What cannot be joined is refused, and says why.
    #[test]
    fn edges_that_cannot_be_joined_are_refused() {
        let faces = vec![face([10.0, 30.0], [20.0, 40.0], 5)];
        let (right, top) = (edge(&faces, 30.0, 30.0), edge(&faces, 20.0, 40.0));
        assert_eq!(join(&faces, right, right, None, |_, _| false).unwrap_err(), JoinError::SameEdge);
        assert_eq!(join(&faces, right, top, None, |_, _| false).unwrap_err(), JoinError::ShareCorner);
        assert_eq!(edge_onto(&faces, right, right, None, nowhere).unwrap_err(), JoinError::SameEdge);
        assert!(edge_onto(&faces, right, (7, right.1), None, nowhere).is_err());
    }
}
