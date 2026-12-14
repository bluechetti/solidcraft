//! What Reconstruct reads off the shapes Find All found, after SurfaceCraft's: the prisms they
//! bound, the part as turned when most of it lies about one axis, the shapes they repeat, and the
//! round holes no profile holds. Only the fitted shapes, their areas and how far each runs are
//! read, so a proposal says what the shapes say.
//!
//! - **Prisms**: along each direction a plane faces, the part is cut into slabs at the planes
//!   facing that way and where walls end; slabs one after another with the same walls (planes
//!   square to the direction, cylinders along it) are one extrusion ([`extrusions`]), from the
//!   first slab's level to the last's, so a plate under a boss is the plate to its own top and the
//!   boss from there. Its middle is where to slice the scan for its profile.
//! - **A turned part** ([`revolve`]): round faces about one axis, with the planes square to it,
//!   covering most of what the shapes cover.
//! - **Repeats** ([`repeats`]): shapes alike and evenly spaced, along a line, round an axis, in a
//!   grid, or drilled along the radius all round an axis (a turned part's cross holes); and
//!   which of them a solid can be built with as one feature and a pattern ([`pattern_plans`]).
//! - **Holes** ([`holes`]): the round holes no prism's profile or turned profile holds, each but
//!   the first of a repeat (whose pattern makes the rest).

use cad_geom::det::DetMath as _;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};

use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;

use crate::fit::{Kind, Shape};
use crate::segment::{Outcome, Segment};
use crate::{Scan, in_plane};

/// Directions this close are one direction (a cosine: about 2°).
const SAME_DIRECTION: f64 = 0.9994;
/// A plane this close to square to a direction is a wall along it (a sine: about 2°).
const SQUARE: f64 = 0.035;
/// Walls may lean this far from running along a prism (a sine: about 10°) and still be its walls,
/// when they all lean alike: a moulded or cast part's draft.
const MOST_DRAFT: f64 = 0.174;
/// The cosine of that lean, for a round's axis.
const MOST_DRAFT_COS: f64 = 0.985;
/// Walls leaning within this of their mean lean alike (radians: about 0.5°).
const SAME_DRAFT: f64 = 0.009;
/// A mean lean smaller than this is no draft (radians: about 0.3°): the walls are square.
const LEAST_DRAFT: f64 = 0.005;
/// A shell's walls are at most this share of the part's size thick.
const MOST_WALL: f64 = 0.15;
/// Wall thicknesses within this share of each other are one thickness.
const SAME_WALL: f64 = 0.1;
/// A shell's paired faces face at least this many ways (a lid and walls round it).
const LEAST_SHELL_SIDES: usize = 3;
/// ... and are at least this share of the area of the part's flat faces.
const LEAST_SHELL_SHARE: f64 = 0.5;
/// A prism's sides have to be this many walls at least, or a cylinder, which is a side by itself.
const LEAST_WALLS: usize = 3;
/// Radii within this share of each other are one radius.
const SAME_RADIUS: f64 = 0.02;
/// Areas within this share of each other are one area.
const SAME_AREA: f64 = 0.15;
/// Spacings within this share of their mean are even.
const EVEN: f64 = 0.03;
/// The sine of the least angle between a grid's two directions.
const NOT_IN_LINE: f64 = 0.1;
/// Fewer than this is not a repeat: any two shapes are evenly spaced.
const LEAST_REPEATS: usize = 3;
/// Holes drilled along the radius round an axis: each one's axis passes this close to the point
/// they all cross, as a share of its radius.
const RADIAL_CROSSING: f64 = 0.1;
/// A round this close to another's axis stands on it, as a share of the radius.
const SAME_AXIS: f64 = 0.05;
/// Round faces about one axis are at least this many, or any lone cylinder would be a turned part.
const LEAST_ROUND: usize = 2;
/// Faces about the axis cover at least this share of what the shapes cover.
const MOSTLY_TURNED: f64 = 0.75;
/// Round shapes about an axis covering at least this share, with faces repeated evenly round it
/// ([`spokes_about`]) covering the rest up to [`MOSTLY_TURNED`], are a turned part with spokes.
const SPOKED_TURNED: f64 = 0.5;
/// ... of which faces that turn (cylinders, cones, tori, balls: not the flat faces square to the
/// axis) cover at least this share: a block's four sides lie evenly round a boss on it, but its
/// flat top and bottom do not make it turned.
const SPOKED_ROUND: f64 = 0.3;
/// Alike faces round an axis: sizes within this share, tilts to the axis within this (as the
/// cosine), distances from it within this share of the largest.
const SPOKE_SIZE: f64 = 0.12;
/// Prisms open at one end with leaning walls that hold less than this share of the scan's area
/// are the ends of a lofted part, not the part (the test blade's two hold 28 %).
const MOST_WEAK_SHARE: f64 = 0.5;
const SPOKE_TILT: f64 = 0.05;
const SPOKE_REACH: f64 = 0.08;
/// Places round the axis within this share of the step from where an even ring puts them.
const SPOKE_EVEN: f64 = 0.15;

/// Round shapes about one axis covering at least this share are reported as an axis to rebuild
/// about by hand, though the part is no turned part.
const PARTLY_TURNED: f64 = 0.25;
/// A face this close to the axis lies on it, as a share of the part's size.
const ON_THE_AXIS: f64 = 0.05;
/// How far short of the plane at its end a wall may stop and still run to it (a fillet, the
/// scan's edge), as a share of the part's size.
const WALL_START: f64 = 0.03;
/// How far apart two planes along a direction may lie and be one level, as a share of the reach.
const SAME_LEVEL: f64 = 0.25;
/// An extrusion is offered while it explains at least this share of what the shapes cover that
/// those before it do not.
const LEAST_NEW: f64 = 0.02;

/// A shape and how much of the scan it covers (none for a piece of another face's surface,
/// [`Reading::same`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub shape: Shape,
    pub area: f64,
}

/// Two planes facing apart and the walls between them; or one plane and the walls that run from
/// it, its far end some other surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Prism {
    /// Along the prism (unit), from the end at `low` to the end at `high`.
    pub direction: Vec3,
    /// A point the levels are measured from along `direction`.
    pub origin: Vec3,
    pub low: f64,
    pub high: f64,
    /// The end planes and the walls, as indices into the faces; with a far end that is no plane,
    /// the one plane twice.
    pub ends: [usize; 2],
    pub walls: Vec<usize>,
    /// Whether one end is no plane: it is then as far as all the walls run.
    pub open: bool,
    /// How far its walls lean in, in radians: positive where the section shrinks from `low` to
    /// `high` (a moulded part's draft), 0 for walls square to its ends.
    pub draft: f64,
    /// The walls that lean by another draft than `draft`, and that draft: a drafted shell's
    /// cavity, whose walls lean the other way (or stand square) while its outside leans by
    /// `draft`. Each loop of the profile runs on walls of one draft only, and is tapered by its
    /// own.
    pub other: Option<(Vec<usize>, f64)>,
}

impl Prism {
    /// Whether any of its walls lean: it is then sketched at its low end and extruded tapered.
    pub fn drafted(&self) -> bool {
        self.draft != 0.0 || self.other.is_some()
    }

    /// The most any of its walls lean (radians).
    pub fn most_lean(&self) -> f64 {
        self.other.as_ref().map_or(self.draft.abs(), |(_, d)| self.draft.abs().max(d.abs()))
    }

    /// The draft wall `k` leans by: `other`'s when it is one of those walls, else `draft`.
    pub fn lean_of(&self, k: usize) -> f64 {
        match &self.other {
            Some((walls, d)) if walls.contains(&k) => *d,
            _ => self.draft,
        }
    }

    /// How long it is, end to end.
    pub fn depth(&self) -> f64 {
        self.high - self.low
    }

    /// The point halfway along, where a slice shows the profile.
    pub fn middle(&self) -> Vec3 {
        self.origin + self.direction * (0.5 * (self.low + self.high))
    }
}

/// How the shapes of a repeat are laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layout {
    /// One after another by `step`.
    Linear { step: Vec3 },
    /// Round the unit `axis` through `centre`, `angle` radians apart.
    Circular { centre: Vec3, axis: Vec3, angle: f64 },
    /// `columns` one after another by `step`, in `rows` one after another by `across`; row by row
    /// in the members, the first at the corner both steps run from.
    Grid { step: Vec3, across: Vec3, columns: usize, rows: usize },
}

/// Shapes alike and evenly spaced.
#[derive(Clone, Debug, PartialEq)]
pub struct Repeat {
    pub kind: Kind,
    /// As indices into the faces, in order along the layout.
    pub members: Vec<usize>,
    pub layout: Layout,
    /// How many places the layout has: the members' count, or more where a ring of holes runs on
    /// across places the scanner never saw ([`with_unscanned_places`]); the first member is at the
    /// first place.
    pub places: usize,
}

/// A repeat a solid can be built with as one feature and a pattern of it.
#[derive(Clone, Debug, PartialEq)]
pub struct PatternPlan {
    pub repeat: Repeat,
    /// The feature to repeat: the round faces on the first place's axis.
    pub first: Vec<usize>,
    /// The same at every other place: what the pattern makes.
    pub rest: Vec<usize>,
    /// How far the worst place lies from where the even pattern puts it.
    pub off: f64,
}

/// An axis: a point on it and its unit direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub point: Vec3,
    pub direction: Vec3,
}

/// Faces about one axis, covering most of what the shapes cover.
#[derive(Clone, Debug, PartialEq)]
pub struct Revolve {
    pub axis: Axis,
    /// As indices into the faces.
    pub members: Vec<usize>,
    /// The share of the faces' area they cover.
    pub share: f64,
}

/// Faces repeated evenly round a turned part's axis (a wheel's spokes): `count` places, and the
/// faces at them, which the turned profile leaves out.
#[derive(Clone, Debug, PartialEq)]
pub struct Spokes {
    pub count: usize,
    pub faces: Vec<usize>,
    /// Where the spokes lie round the axis (a face of each), radians, low to high (about the axis
    /// in [`crate::in_plane`]'s directions square to it).
    pub angles: Vec<f64>,
    /// The share of the shapes' area they cover.
    pub share: f64,
}

/// A round hole to cut: where the scan has it, from its mouth to as deep as it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Hole {
    /// The face it is, as an index into the faces.
    pub face: usize,
    /// On its axis at its mouth (the end further from the middle of the scan), and as far in as
    /// the scan has it.
    pub mouth: Vec3,
    pub bottom: Vec3,
    pub radius: f64,
    /// For the first of a row or a ring of holes alike: how many there are and how laid out.
    pub repeat: Option<(usize, Layout)>,
    /// A hole as a Hole feature makes it (a counterbore, a countersink, a drill point, a tap
    /// drill), for Hole from Scan; none for a plain round hole, which Cut Hole from Scan cuts.
    pub form: Option<crate::hole_form::Formed>,
}

impl Hole {
    pub fn depth(&self) -> f64 {
        self.mouth.dist(self.bottom)
    }
}

/// A round along an edge of the part that no profile Reconstruct sketches holds (across a prism's
/// ends, round a hole's mouth): the face it is, its radius as fitted, and a point on the sharp
/// edge of the model it rounds, for Fillet from Scan to find that edge by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeRound {
    pub face: usize,
    pub radius: f64,
    pub edge: Vec3,
}

/// A flat chamfer along an edge of the part that no profile Reconstruct sketches holds: the face
/// it is, how far it cuts back along each of the two faces it joins, and a point on the sharp edge
/// of the model it cuts, for Chamfer All from Scan to find that edge by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeChamfer {
    pub face: usize,
    /// How far it cuts back along the face that faces up most (the first face of a Chamfer's two distances); the
    /// mean of the two legs when they are even.
    pub distance: f64,
    /// How far it cuts back along the other face; `distance` again when the legs are even.
    pub distance2: f64,
    pub edge: Vec3,
}

/// How unequal a chamfer's two legs may be, as a share of the longer, and still be one distance.
const CHAMFER_LEGS_EVEN: f64 = 0.15;
/// How much longer one leg of a chamfer may be than the other (a 2 to 1 chamfer leans 27° from one face): beyond this
/// the face is a slope of the part, not a chamfer.
const CHAMFER_LEGS_RATIO: f64 = 4.0;
/// The longest leg of a chamfer and the shortest, as shares of the part's size. A flat face that
/// cuts back further is a side of the part (an octagon's), not a chamfer.
const CHAMFER_MOST: f64 = 0.08;
const CHAMFER_LEAST: f64 = 0.002;
/// How far off square to the edge a chamfer's normal may lean (the dot product).
const CHAMFER_SQUARE: f64 = 0.05;
/// A chamfer leans at least 10° from each face it joins (the most its normal may lie along
/// either's, the dot product).
const CHAMFER_TILTED: f64 = 0.985;
/// The most flat faces searched for a chamfer's two neighbours (each is tried against every pair).
const CHAMFER_PLANES: usize = 120;

/// The middle of a segment's triangles, from a sample of them.
fn middle_of(scan: &Scan, segment: &Segment) -> Vec3 {
    let step = (segment.triangles.len() / 2000).max(1);
    let corners: Vec<Vec3> = segment.triangles.iter().step_by(step).filter_map(|&t| scan.corners(t)).flatten().collect();
    corners.iter().fold(Vec3::ZERO, |s, p| s + *p) / corners.len().max(1) as f64
}

/// The flat faces that are chamfers: a face whose two flat neighbours (each at least as big) meet
/// in an edge it cuts back evenly, square to that edge, not further than [`CHAMFER_MOST`] of the
/// part. `middles` are the middles of the faces' triangles; the faces in `skip` are not tried.
/// Each pair of neighbours is judged by how the chamfer's plane cuts the two faces' planes from
/// the sharp edge they would make: a leg along each, on the side of the face's middle.
fn chamfers(faces: &[Face], middles: &[Vec3], size: f64, skip: &BTreeSet<usize>) -> Vec<EdgeChamfer> {
    let planes: Vec<usize> = (0..faces.len()).filter(|&k| faces[k].area > 0.0 && plane(&faces[k]).is_some()).collect();
    if planes.len() > CHAMFER_PLANES || planes.len() < 3 {
        return Vec::new();
    }
    let mut found = Vec::new();
    for &k in planes.iter().filter(|k| !skip.contains(k)) {
        let Some((pk, nk)) = plane(&faces[k]) else { continue };
        // A face parallel to a larger face close beside it is a step or a groove's floor, not a
        // chamfer (T-LESS 19's groove floor, 1 mm in from the side wall).
        let stepped = planes.iter().any(|&j| {
            j != k
                && faces[j].area >= faces[k].area
                && plane(&faces[j]).is_some_and(|(pj, nj)| nj.dot(nk).abs() > CHAMFER_TILTED && (pj - pk).dot(nk).abs() < CHAMFER_MOST * size)
        });
        if stepped {
            continue;
        }
        let c = middles[k];
        let mut best: Option<(f64, EdgeChamfer)> = None;
        for (i, &a) in planes.iter().enumerate() {
            for &b in &planes[i + 1..] {
                if a == k || b == k || faces[a].area < faces[k].area || faces[b].area < faces[k].area {
                    continue;
                }
                let (Some((pa, na)), Some((pb, nb))) = (plane(&faces[a]), plane(&faces[b])) else { continue };
                let Some(e) = na.cross(nb).normalized() else { continue };
                // Two faces that make an edge, not nearly parallel; a chamfer is square to it, and
                // leans away from both: a face parallel to one of them is a step or a groove's floor
                // (T-LESS 19's, 1 mm in from its wall, read as a 7.5 mm chamfer the kernel refused).
                if na.cross(nb).len() < 0.2
                    || nk.dot(e).abs() > CHAMFER_SQUARE
                    || nk.dot(na).abs() > CHAMFER_TILTED
                    || nk.dot(nb).abs() > CHAMFER_TILTED
                {
                    continue;
                }
                let rows = [[na.x, na.y, na.z], [nb.x, nb.y, nb.z], [e.x, e.y, e.z]];
                let Some(x) = crate::symmetry::solve3(&rows, [na.dot(pa), nb.dot(pb), e.dot(c)]) else { continue };
                let p0 = Vec3::new(x[0], x[1], x[2]);
                // The leg along each face: from the sharp edge, across the face the way the chamfer
                // lies (its middle is between its two legs), to where the chamfer's plane cuts it.
                // Not the way the face's own middle lies: an L's top has its middle across its
                // inner edge, and a hole's many small triangles pull a face's middle about.
                // The way is judged with the other face's part of the middle taken off: at an
                // obtuse corner a middle near one face lies behind the edge as the other sees it.
                let (Some(across_a), Some(across_b)) = (e.cross(na).normalized(), e.cross(nb).normalized()) else { continue };
                let leg = |along: Vec3, other: Vec3| -> Option<(f64, Vec3)> {
                    let own = (c - p0) - other * other.dot(c - p0);
                    let along = if along.dot(own) < 0.0 { -along } else { along };
                    let cuts = along.dot(nk);
                    (cuts.abs() > 0.1).then(|| (((c - p0).dot(nk)) / cuts, along))
                };
                let (Some((ta, ua)), Some((tb, ub))) = (leg(across_a, across_b), leg(across_b, across_a)) else { continue };
                let (longer, shorter) = (ta.max(tb), ta.min(tb));
                if shorter < CHAMFER_LEAST * size || longer > CHAMFER_MOST * size || longer > CHAMFER_LEGS_RATIO * shorter {
                    continue;
                }
                // The chamfer lies between the two cuts, not off to one side of them.
                let between = (p0 + ua * ta + p0 + ub * tb) * 0.5;
                if between.dist(c) > 0.6 * longer {
                    continue;
                }
                // Even legs are one distance. Uneven ones are two: the first along the face that faces up most
                // (a face's outward normal is square to the edge and to its leg, away from the other leg), as a
                // Chamfer reads its two distances.
                let (distance, distance2) = if (longer - shorter) <= CHAMFER_LEGS_EVEN * longer {
                    (0.5 * (ta + tb), 0.5 * (ta + tb))
                } else {
                    let outward = |leg: Vec3, other: Vec3| e.cross(leg).normalized().map(|n| if n.dot(other) > 0.0 { -n } else { n });
                    let up = |n: Option<Vec3>| n.map_or(0.0, |n| n.z);
                    if up(outward(ua, ub)) >= up(outward(ub, ua)) { (ta, tb) } else { (tb, ta) }
                };
                let found = EdgeChamfer { face: k, distance, distance2, edge: p0 };
                if best.as_ref().is_none_or(|(s, _)| longer - shorter < *s) {
                    best = Some((longer - shorter, found));
                }
            }
        }
        found.extend(best.map(|(_, f)| f));
    }
    found
}

/// Where the sharp edge a round cylinder (`segment`) rounds lies: where the two flat faces it is
/// tangent to meet, level with the middle of the round. `None` with no such two faces: a round
/// joins two faces, and a cylinder with none tangent to it either side is a curved face of the
/// part in its own right (a wheel spoke's flank, 64 mm in radius, was proposed as a fillet at an
/// edge guessed √2 radii out, which no fillet could be measured at). `faces` are the reading's (a
/// face of no area is a piece of another and is passed by).
fn edge_of_round(scan: &Scan, segment: &Segment, faces: &[Face]) -> Option<Vec3> {
    let Some(Shape::Cylinder { point, axis, radius }) = segment.shape else { return None };
    let axis = axis.normalized()?;
    let step = (segment.triangles.len() / 2000).max(1);
    let corners: Vec<Vec3> = segment.triangles.iter().step_by(step).filter_map(|&t| scan.corners(t)).flatten().collect();
    let middle = corners.iter().fold(Vec3::ZERO, |s, p| s + *p) / corners.len().max(1) as f64;
    let foot = point + axis * (middle - point).dot(axis);
    let out = (middle - foot).normalized()?;
    // The flat faces along it, as far from its axis as its radius: each with the way from the axis
    // to where it touches.
    let beside: Vec<(Vec3, Vec3, Vec3)> = faces
        .iter()
        .filter(|f| f.area > 0.0)
        .filter_map(plane)
        .filter_map(|(p, n)| {
            let off = (foot - p).dot(n);
            let touch = n * -off.signum();
            (n.dot(axis).abs() <= SQUARE && (off.abs() - radius).abs() <= 0.25 * radius && touch.dot(out) >= 0.17).then_some((p, n, touch))
        })
        .collect();
    let side = |touch: Vec3| axis.dot(out.cross(touch)).signum();
    let best = |sign: f64| beside.iter().filter(|b| side(b.2) == sign).max_by(|a, b| a.2.dot(out).total_cmp(&b.2.dot(out)));
    if let (Some(a), Some(b)) = (best(1.0), best(-1.0)) {
        let rows = [[a.1.x, a.1.y, a.1.z], [b.1.x, b.1.y, b.1.z], [axis.x, axis.y, axis.z]];
        if let Some(x) = crate::symmetry::solve3(&rows, [a.1.dot(a.0), b.1.dot(b.0), axis.dot(middle)]) {
            let edge = Vec3::new(x[0], x[1], x[2]);
            if edge.dist(foot) <= 3.0 * radius {
                return Some(edge);
            }
        }
    }
    None
}

#[cfg(test)]
mod edge_of_round_tests {
    use super::*;

    /// A quarter round of radius 5 along Z between the planes x = 5 and y = 5 (tangent to both)
    /// rounds the edge where they meet; the same strip with no flat face tangent to it either side
    /// (a curved face of the part, as a wheel spoke's flank is) rounds no edge, and with only one
    /// of the two it rounds none either.
    #[test]
    fn a_round_is_an_edges_only_between_two_faces_tangent_to_it() {
        let (around, along, radius) = (12u32, 4u32, 5.0);
        let mut positions = Vec::new();
        for i in 0..=around {
            let a = std::f64::consts::FRAC_PI_2 * f64::from(i) / f64::from(around);
            for j in 0..=along {
                positions.push(Vec3::new(radius * a.det_cos(), radius * a.det_sin(), 10.0 * f64::from(j)));
            }
        }
        let at = |i: u32, j: u32| i * (along + 1) + j;
        let mut triangles = Vec::new();
        for i in 0..around {
            for j in 0..along {
                triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
                triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            }
        }
        let scan = Scan::new(&positions, &triangles);
        let round = Shape::Cylinder { point: Vec3::ZERO, axis: Vec3::Z, radius };
        let segment = Segment { triangles: (0..triangles.len()).collect(), shape: Some(round), area: 300.0, rms: 0.0 };
        let face = |shape: Shape| Face { shape, area: 100.0 };
        let (right, top) =
            (Shape::Plane { point: Vec3::new(5.0, 0.0, 0.0), normal: Vec3::X }, Shape::Plane { point: Vec3::new(0.0, 5.0, 0.0), normal: Vec3::Y });
        let edge = edge_of_round(&scan, &segment, &[face(round), face(right), face(top)]).expect("between its two faces");
        assert!((edge.x - 5.0).abs() < 1e-9 && (edge.y - 5.0).abs() < 1e-9, "where the two faces meet: {edge:?}");
        assert_eq!(edge_of_round(&scan, &segment, &[face(round)]), None, "a curved face on its own");
        assert_eq!(edge_of_round(&scan, &segment, &[face(round), face(right)]), None, "one face is no edge");
    }
}

fn plane(face: &Face) -> Option<(Vec3, Vec3)> {
    if let Shape::Plane { point, normal } = face.shape { Some((point, normal.normalized()?)) } else { None }
}

fn unit(v: Vec3) -> Vec3 {
    v.normalized().unwrap_or(Vec3::ZERO)
}

/// The extrusions the shapes make, the one that explains most of them first. Along each
/// direction a plane faces, the part is cut into slabs at the levels where its section can change:
/// every plane facing that way or back, and where a wall ends with no such plane at it. A slab's
/// section is the walls that run right across it; slabs one after another with the same section
/// are one extrusion. Of every direction's, the one that explains the most of what the shapes cover
/// is taken first, then the one that explains most of the rest, while one still explains a share
/// worth offering: as a part is modelled, the main body first. `span` gives how far a face runs
/// along a direction, least and most; `size` is the part's. The faces `ignored` (a hole's floor,
/// which the hole's cut makes) are neither walls nor ends; the faces `unscored` (the rounds along
/// edges, which Fillet All from Scan makes where no profile holds them) are walls but explain nothing, so a
/// block with rounded top edges is extruded upright and filleted, not extruded on its side
/// because its side profile holds two of the rounds.
///
/// Walls that all lean alike from running along a direction (by up to [`MOST_DRAFT`]) are a
/// drafted prism's; `sign` turns the scan's winding out of its material, which says which way a
/// wall leans. Without `drafts`, only square walls are read, as before drafts were.
#[allow(clippy::too_many_arguments)]
pub fn extrusions(
    faces: &[Face],
    span: &dyn Fn(usize, Vec3) -> Option<(f64, f64)>,
    open: &dyn Fn(usize, Vec3) -> (bool, bool),
    size: f64,
    ignored: &BTreeSet<usize>,
    unscored: &BTreeSet<usize>,
    sign: f64,
    drafts: bool,
) -> Vec<Prism> {
    let reach = WALL_START * size;
    let mut order: Vec<usize> = (0..faces.len()).filter(|&k| !ignored.contains(&k) && plane(&faces[k]).is_some()).collect();
    order.sort_by(|&a, &b| faces[b].area.total_cmp(&faces[a].area).then(a.cmp(&b)));
    let mut directions: Vec<Vec3> = Vec::new();
    for &k in &order {
        let Some((_, normal)) = plane(&faces[k]) else { continue };
        if !directions.iter().any(|d| d.dot(normal).abs() >= SAME_DIRECTION) {
            directions.push(normal);
        }
    }
    let candidates: Vec<(Prism, Vec<(usize, f64)>)> =
        directions.iter().flat_map(|&d| stacked(faces, d, span, open, reach, ignored, sign, drafts)).collect();
    let total: f64 = faces.iter().map(|f| f.area).sum();
    let gain = |shares: &[(usize, f64)], explained: &[f64]| {
        shares.iter().filter(|(k, _)| !unscored.contains(k)).map(|&(k, s)| faces[k].area * ((explained[k] + s).min(1.0) - explained[k])).sum::<f64>()
    };
    // How many rounds along edges a candidate's walls hold: of two that explain as much, the one
    // holding fewer is the part as modelled (a block with rounded top edges stands upright, its
    // rounds filleted, rather than lying on its side with two of them in its profile).
    let held = |shares: &[(usize, f64)]| shares.iter().filter(|(k, _)| unscored.contains(k)).count();
    // Of two that explain as much, one whose walls go round (`goes_round`) before one whose walls
    // leave a side open: a pocket's floor and walls read as its plug explain as much along the
    // pocket's depth as across it, but across it the floor and two walls make a U whose slice no
    // loop closes, which no profile builds.
    let round: Vec<bool> = candidates.iter().map(|(p, _)| goes_round(p, faces, sign)).collect();
    // Chosen greedily, the most new area first; a side view chosen (`side_views`) is left out and
    // the choice made again, so the main direction's own prisms take what it had held (T-LESS 19's
    // box between its pockets and its back, held by two side views, was never built).
    let pick = |left_out: &BTreeSet<usize>| -> Vec<usize> {
        let mut explained = vec![0.0; faces.len()];
        let mut order = Vec::new();
        loop {
            let best = candidates
                .iter()
                .enumerate()
                .filter(|(i, _)| !left_out.contains(i) && !order.contains(i))
                .map(|(i, c)| (i, gain(&c.1, &explained), held(&c.1), round[i]))
                .fold(None, |best: Option<(usize, f64, usize, bool)>, (i, g, h, r)| match best {
                    Some((_, b, bh, br))
                        if b >= g + TIE * total || (b + TIE * total > g && ((br && !r) || (br == r && (bh < h || (bh == h && b >= g))))) =>
                    {
                        best
                    }
                    _ => Some((i, g, h, r)),
                });
            let Some((i, _, _, _)) = best.filter(|b| b.1 >= LEAST_NEW * total) else { break };
            for &(k, s) in &candidates[i].1 {
                explained[k] = (explained[k] + s).min(1.0);
            }
            order.push(i);
        }
        order
    };
    let mut left_out = BTreeSet::new();
    loop {
        let order = pick(&left_out);
        let chosen: Vec<Prism> = order.iter().map(|&i| candidates[i].0.clone()).collect();
        let sides = side_views(&chosen, faces, unscored);
        if sides.is_empty() {
            return chosen;
        }
        left_out.extend(sides.iter().filter_map(|&s| order.get(s).copied()));
    }
}

/// Whether `prism`'s walls go round it: a round wall (a cylinder or a cone) does, and planes do when
/// their outward normals (the winding times `sign`), seen along the prism, leave no gap of
/// [`OPEN_SIDE`] or more between two neighbours. A closed outline's normals turn all the way round;
/// three sides of a box (a U) leave a half turn with none, the side the outline is open on.
fn goes_round(prism: &Prism, faces: &[Face], sign: f64) -> bool {
    let d = unit(prism.direction);
    let (x, y) = {
        let x = unit(d.any_perp());
        (x, d.cross(x))
    };
    let mut angles = Vec::new();
    for &k in &prism.walls {
        match faces.get(k).map(|f| f.shape) {
            Some(Shape::Cylinder { .. } | Shape::Cone { .. }) => return true,
            Some(Shape::Plane { normal, .. }) => {
                let n = unit(normal) * sign;
                let (u, v) = (n.dot(x), n.dot(y));
                if u.det_hypot(v) > 0.5 {
                    angles.push(v.det_atan2(u));
                }
            }
            _ => {}
        }
    }
    if angles.len() < 3 {
        return false;
    }
    angles.sort_by(f64::total_cmp);
    let wrap = angles.first().copied().unwrap_or(0.0) + std::f64::consts::TAU - angles.last().copied().unwrap_or(0.0);
    let widest = angles.windows(2).map(|w| w[1] - w[0]).fold(wrap, f64::max);
    widest < OPEN_SIDE
}

/// The widest turn between two neighbouring walls' normals a closed outline has: just short of a
/// half turn (175°). An outline's corner of 5° or less (a needle) would leave as much.
const OPEN_SIDE: f64 = 175.0 * std::f64::consts::PI / 180.0;

/// Which of `prisms` are side views of the part that hold its edge rounds: a prism along a
/// direction [`SIDE_VIEW_APART`] from the main one (the direction whose prisms hold the most of the
/// faces' area) whose own faces (no round or chamfer of `rounds`, nothing the main direction's
/// prisms hold as walls or ends) are at most [`SIDE_VIEW_OWN`] of what it holds, and that holds a
/// round. Such a prism is the same body seen from the side (a box's outline from the side, its
/// front and back rounds for corners): joined it loses the other direction's rounds and the kernel
/// refuses it, and holding those rounds in its profile it kept them from being filleted (T-LESS
/// 19's front and back rounds). A side view with no round adds what the main stack adds and stays:
/// where the scan is missing it makes up what the main stack's broken slice loses (an L bracket at
/// 30 % missing). A prism along another direction with faces of its own (a boss standing out
/// sideways) is no side view.
fn side_views(prisms: &[Prism], faces: &[Face], rounds: &BTreeSet<usize>) -> Vec<usize> {
    let along = |a: Vec3, b: Vec3| unit(a).dot(unit(b)).abs() >= SAME_DIRECTION;
    let held = |p: &Prism| -> BTreeSet<usize> { p.walls.iter().chain(&p.ends).copied().collect() };
    let area = |set: &BTreeSet<usize>| set.iter().filter_map(|&k| faces.get(k)).map(|f| f.area).sum::<f64>();
    // The main direction: the one whose prisms hold the most area of faces that are no round, of
    // two alike the one holding fewer rounds (a side view holds the same faces and the rounds too).
    let main = prisms
        .iter()
        .map(|p| {
            let all: BTreeSet<usize> = prisms.iter().filter(|q| along(q.direction, p.direction)).flat_map(held).collect();
            let (round, plain): (BTreeSet<usize>, BTreeSet<usize>) = all.into_iter().partition(|k| rounds.contains(k));
            (p.direction, area(&plain), area(&round))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.2.total_cmp(&a.2)))
        .map(|(d, _, _)| d);
    let Some(main) = main else { return Vec::new() };
    let main_held: BTreeSet<usize> = prisms.iter().filter(|p| along(p.direction, main)).flat_map(held).collect();
    (0..prisms.len())
        .filter(|&i| {
            let p = &prisms[i];
            // Only a prism seen from well to the side: one along nearly the main direction (read a
            // few degrees off it, or the other way: T-LESS 29's second block) is the main stack's.
            if unit(p.direction).dot(unit(main)).abs() > SIDE_VIEW_APART {
                return false;
            }
            let all = held(p);
            let own: BTreeSet<usize> = all.iter().copied().filter(|k| !rounds.contains(k) && !main_held.contains(k)).collect();
            area(&own) <= SIDE_VIEW_OWN * area(&all) && all.iter().any(|k| rounds.contains(k))
        })
        .collect()
}

/// A prism along another direction is a side view when the faces it holds that are its own (no
/// round, nothing the main direction's prisms hold) are at most this share of all it holds: on
/// T-LESS 19's CAD its two side views' were 5.5 % and 4.2 % (a groove the main stack does not
/// read, a step).
const SIDE_VIEW_OWN: f64 = 0.1;

/// A side view lies at least 60° from the main direction (the cosine): a side view is square to
/// it, and a prism read a few degrees off the main direction is still the main stack's.
const SIDE_VIEW_APART: f64 = 0.5;

/// `prisms` made to meet exactly where they meet on the scan: those read along nearly one
/// direction (within [`SAME_DIRECTION`]) along exactly one (the first's, on the grid's axis when
/// it is that near one), and their ends at nearly one level (within the scan's `tolerance`) at
/// exactly one. Read each on its own, prisms stacked on a floor leave it a few thousandths of a
/// millimetre and a few millionths of a radian apart in each, which the kernel's join cannot merge
/// where two or three such meet at a corner.
fn shared(mut prisms: Vec<Prism>, faces: &[Face], tolerance: f64) -> Vec<Prism> {
    // Each prism's ends as levels along its own direction, read off its end planes where it has
    // them (a plane's middle), else where it was read.
    let level_of_end = |k: usize, d: Vec3, fallback: f64| plane(&faces[k]).map_or(fallback, |(point, _)| point.dot(d));
    let mut groups: Vec<(Vec3, Vec<usize>)> = Vec::new();
    for (k, prism) in prisms.iter().enumerate() {
        let d = prism.direction;
        match groups.iter_mut().find(|g| g.0.dot(d).abs() >= SAME_DIRECTION) {
            Some(g) => g.1.push(k),
            None => groups.push((on_grid(unit(d)), vec![k])),
        }
    }
    for (d, members) in groups {
        if d == Vec3::ZERO {
            continue;
        }
        // Each member's ends, as levels along `d`.
        let mut ends: Vec<(usize, f64, f64)> = Vec::new();
        for &k in &members {
            let p = &prisms[k];
            let sign = if p.direction.dot(d) < 0.0 { -1.0 } else { 1.0 };
            let along = d * sign;
            let base = p.origin.dot(p.direction);
            let (low, high) = (base + p.low, base + p.high);
            // Which end plane is at which end: an open prism names its one plane twice.
            let at_low =
                |e: usize| plane(&faces[e]).is_none_or(|(point, _)| (point.dot(p.direction) - low).abs() <= (point.dot(p.direction) - high).abs());
            let low_new =
                if !p.open || at_low(p.ends[0]) { level_of_end(p.ends[0], along, p.origin.dot(along) + p.low) } else { p.origin.dot(along) + p.low };
            let high_new = if !p.open || !at_low(p.ends[1]) {
                level_of_end(p.ends[1], along, p.origin.dot(along) + p.high)
            } else {
                p.origin.dot(along) + p.high
            };
            // As levels along `d`.
            ends.push((k, low_new * sign, high_new * sign));
        }
        // Levels within the tolerance of each other are one: their mean.
        let mut levels: Vec<f64> = ends.iter().flat_map(|e| [e.1, e.2]).collect();
        levels.sort_by(f64::total_cmp);
        let mut clusters: Vec<(f64, usize)> = Vec::new();
        for l in levels {
            match clusters.last_mut() {
                Some((sum, n)) if l - *sum / *n as f64 <= tolerance => {
                    *sum += l;
                    *n += 1;
                }
                _ => clusters.push((l, 1)),
            }
        }
        let snap = |l: f64| clusters.iter().map(|(sum, n)| sum / *n as f64).find(|m| (m - l).abs() <= tolerance).unwrap_or(l);
        for (k, low, high) in ends {
            let p = &mut prisms[k];
            let sign = if p.direction.dot(d) < 0.0 { -1.0 } else { 1.0 };
            let along = d * sign;
            let (low, high) = (snap(low) * sign, snap(high) * sign);
            let base = p.origin.dot(along);
            if high - low > 0.0 {
                p.direction = along;
                p.low = low - base;
                p.high = high - base;
            }
        }
    }
    prisms
}

/// Two prisms explaining within this share of the whole scan's area explain as much
/// ([`extrusions`] then takes the one whose walls hold fewer rounds).
const TIE: f64 = 0.001;

/// A direction this near a world axis is along it (a sine: about 0.1°).
const ON_GRID: f64 = 0.00175;

/// `direction` (unit) as the part was placed: the world axis it lies along when within
/// [`ON_GRID`] of one (a scan stood on its base or squared to the grid leaves its faces a few
/// thousandths of a degree off the axes, which a model built along them should not keep), else
/// as it is.
pub fn on_grid(direction: Vec3) -> Vec3 {
    [Vec3::X, Vec3::Y, Vec3::Z]
        .into_iter()
        .map(|axis| if direction.dot(axis) < 0.0 { -axis } else { axis })
        .find(|axis| direction.cross(*axis).len() <= ON_GRID)
        .unwrap_or(direction)
}

/// A level along a direction where the section may change, and the planes facing that way or back
/// at it.
struct Level {
    at: f64,
    caps: Vec<usize>,
    /// The wall ends read at it while no plane lies at it (it lies at their mean), and their least
    /// and most.
    free: (f64, usize),
    reach: (f64, f64),
}

/// The extrusions along `direction`, low to high, each with what it explains: (face, share).
///
/// A wall whose end lies along the edge of the scan (`open` says so of its low and high ends) does
/// not end there: the scanner missed what lies beyond, and the wall runs on to the nearest plane
/// past its end. Otherwise a round whose lower half was missed would end the section halfway and
/// split one block into two prisms, the lower one without the round.
#[allow(clippy::too_many_arguments)]
fn stacked(
    faces: &[Face],
    direction: Vec3,
    span: &dyn Fn(usize, Vec3) -> Option<(f64, f64)>,
    open: &dyn Fn(usize, Vec3) -> (bool, bool),
    reach: f64,
    ignored: &BTreeSet<usize>,
    sign: f64,
    drafts: bool,
) -> Vec<(Prism, Vec<(usize, f64)>)> {
    let noise = SAME_LEVEL * reach;
    let facing = |k: usize| plane(&faces[k]).map(|(point, normal)| (point.dot(direction), normal.dot(direction)));
    let kept = || (0..faces.len()).filter(|k| !ignored.contains(k));
    let caps: Vec<(usize, f64)> = kept().filter_map(|k| facing(k).filter(|f| f.1.abs() >= SAME_DIRECTION).map(|f| (k, f.0))).collect();
    // The nearest plane below `a`, and above `b`.
    let below = |a: f64| caps.iter().map(|c| c.1).filter(|&c| c <= a + noise).max_by(f64::total_cmp);
    let above = |b: f64| caps.iter().map(|c| c.1).filter(|&c| c >= b - noise).min_by(f64::total_cmp);
    let walls: Vec<(usize, f64, f64)> = kept()
        .filter(|&k| lean(&faces[k], direction, sign).is_some())
        .filter_map(|k| {
            let (a, b) = span(k, direction)?;
            // Only an end with no plane at it is asked about (the scan's edges cost a pass).
            let free_low = !caps.iter().any(|c| c.1 <= a + noise && c.1 >= a - reach);
            let free_high = !caps.iter().any(|c| c.1 >= b - noise && c.1 <= b + reach);
            let (low, high) = if free_low || free_high { open(k, direction) } else { (false, false) };
            let a = if free_low && low { below(a).unwrap_or(a) } else { a };
            let b = if free_high && high { above(b).unwrap_or(b) } else { b };
            Some((k, a, b))
        })
        .collect();
    // The planes, and where a wall ends with no plane just outside its end.
    let mut ends: Vec<(f64, Option<usize>)> = caps.iter().map(|&(k, at)| (at, Some(k))).collect();
    for &(_, a, b) in &walls {
        if !caps.iter().any(|c| c.1 <= a + noise && c.1 >= a - reach) {
            ends.push((a, None));
        }
        if !caps.iter().any(|c| c.1 >= b - noise && c.1 <= b + reach) {
            ends.push((b, None));
        }
    }
    ends.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut levels: Vec<Level> = Vec::new();
    for (at, cap) in ends {
        if let Some(last) = levels.last_mut() {
            let close = if cap.is_some() && !last.caps.is_empty() { noise } else { reach };
            if at - last.at <= close {
                match cap {
                    Some(k) => {
                        if last.caps.is_empty() {
                            last.at = at;
                        }
                        last.caps.push(k);
                    }
                    None if last.caps.is_empty() => {
                        last.free = (last.free.0 + at, last.free.1 + 1);
                        last.at = last.free.0 / last.free.1 as f64;
                        last.reach = (last.reach.0.min(at), last.reach.1.max(at));
                    }
                    None => {}
                }
                continue;
            }
        }
        levels.push(match cap {
            Some(k) => Level { at, caps: vec![k], free: (0.0, 0), reach: (at, at) },
            None => Level { at, caps: Vec::new(), free: (at, 1), reach: (at, at) },
        });
    }
    let nearest = |x: f64| levels.iter().map(|l| l.at).min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs())).unwrap_or(x);
    let low_end = |a: f64| {
        levels
            .iter()
            .map(|l| l.at)
            .filter(|&l| l <= a + noise && l >= a - reach)
            .fold(None, |m: Option<f64>, l| Some(m.map_or(l, |m| m.max(l))))
            .unwrap_or_else(|| nearest(a))
    };
    let high_end = |b: f64| {
        levels
            .iter()
            .map(|l| l.at)
            .filter(|&l| l >= b - noise && l <= b + reach)
            .fold(None, |m: Option<f64>, l| Some(m.map_or(l, |m| m.min(l))))
            .unwrap_or_else(|| nearest(b))
    };
    let runs_of: Vec<(usize, f64, f64)> = walls.iter().map(|&(k, a, b)| (k, low_end(a), high_end(b))).collect();
    // Each slab's section, the walls right across it, where they are enough to bound anything.
    let sections: Vec<Option<Section>> = levels
        .windows(2)
        .map(|pair| {
            let (low, high) = (pair[0].at, pair[1].at);
            let across: Vec<usize> = runs_of.iter().filter(|w| w.1 <= low && w.2 >= high).map(|w| w.0).collect();
            let section = section_of(faces, &across, direction, sign, drafts);
            let cylinders = section.0.iter().any(|&k| matches!(faces[k].shape, Shape::Cylinder { .. }));
            (section.0.len() >= LEAST_WALLS || cylinders).then_some(section)
        })
        .collect();
    let mut found = Vec::new();
    let mut start = 0;
    while start < sections.len() {
        let Some(section) = &sections[start] else {
            start += 1;
            continue;
        };
        let mut end = start + 1;
        while end < sections.len() && sections[end].as_ref() == Some(section) {
            end += 1;
        }
        let goes_on = (start > 0 && sections[start - 1].is_some(), end < sections.len() && sections[end].is_some());
        if let Some(extrusion) = extrusion(faces, direction, (&levels[start], &levels[end]), goes_on, section, &runs_of) {
            found.push(extrusion);
        }
        start = end;
    }
    found
}

/// The extrusion from level `low` to `high` with the walls `section`, and what it explains, if it
/// is one: at each end a plane facing out of it, more of the part beyond it (`goes_on`), or no
/// plane at all where its walls stop (a domed top), not both of those last. A plane at an end
/// facing into it, with nothing beyond, is the floor of a slot.
fn extrusion(
    faces: &[Face],
    direction: Vec3,
    (low, high): (&Level, &Level),
    goes_on: (bool, bool),
    (section, draft, other): &Section,
    runs: &[(usize, f64, f64)],
) -> Option<(Prism, Vec<(usize, f64)>)> {
    let draft = *draft;
    let out = |level: &Level, up: bool| -> Vec<usize> {
        level.caps.iter().copied().filter(|&k| plane(&faces[k]).is_some_and(|(_, n)| (n.dot(direction) > 0.0) == up)).collect()
    };
    let (below, above) = (out(low, false), out(high, true));
    let (bounded_below, bounded_above) = (!below.is_empty() || goes_on.0, !above.is_empty() || goes_on.1);
    let (closed_below, closed_above) = (bounded_below || low.caps.is_empty(), bounded_above || high.caps.is_empty());
    if !(closed_below && closed_above && (bounded_below || bounded_above)) {
        return None;
    }
    let largest = |list: &[usize]| list.iter().copied().max_by(|&a, &b| faces[a].area.total_cmp(&faces[b].area).then(b.cmp(&a)));
    let (first, second) = (largest(&below).or_else(|| largest(&low.caps)), largest(&above).or_else(|| largest(&high.caps)));
    let ends = match (first, second) {
        (Some(a), Some(b)) => [a, b],
        (Some(a), None) => [a, a],
        (None, Some(b)) => [b, b],
        (None, None) => return None,
    };
    let (origin, _) = plane(&faces[ends[0]])?;
    let at = origin.dot(direction);
    let mut shares: Vec<(usize, f64)> = below.iter().chain(&above).map(|&k| (k, 1.0)).collect();
    for &(k, least, most) in runs.iter().filter(|r| section.contains(&r.0)) {
        let along = (most.min(high.at) - least.max(low.at)).max(0.0);
        shares.push((k, if most > least { (along / (most - least)).min(1.0) } else { 1.0 }));
    }
    let open = first.is_none() || second.is_none();
    // An end with no plane is as far as the shortest wall runs, so a slice halfway crosses them all;
    // where the part goes on past it (another section), at the level itself, so the two prisms
    // meet there: each taking its own wall ends, two stacked on T-LESS 19's box stopped 2.8 mm
    // apart where the pockets' walls end.
    let end = |level: &Level, beyond: bool, far: f64| if level.caps.is_empty() && !beyond { far } else { level.at };
    let (from, to) = (end(low, goes_on.0, low.reach.1), end(high, goes_on.1, high.reach.0));
    // A drafted prism lies along the grid's axis when it is that near it, as it was designed; off
    // the axes it keeps its own direction (the kernel shells a tapered body there as it does on
    // them). A square one is put on one direction with the prisms it stacks with once all are
    // read ([`shared`]).
    let direction = if draft != 0.0 || other.is_some() { on_grid(direction) } else { direction };
    Some((Prism { direction, origin, low: from - at, high: to - at, ends, walls: section.clone(), open, draft, other: other.clone() }, shares))
}

/// How far a face leans from running along `direction`, when it is near enough to be a wall: for
/// a plane, `Some` of the angle its outward normal (the winding times `sign`) turns from square
/// toward `direction` (positive where it faces along `direction`: the part narrows that way); for
/// a cylinder or a cone of little taper about an axis near `direction`, `Some(None)` (a round
/// follows the walls beside it).
fn lean(face: &Face, direction: Vec3, sign: f64) -> Option<Option<f64>> {
    match face.shape {
        Shape::Plane { normal, .. } => {
            let s = (unit(normal) * sign).dot(direction);
            (s.abs() <= MOST_DRAFT).then(|| Some(s.clamp(-1.0, 1.0).det_asin()))
        }
        Shape::Cylinder { axis, .. } => (unit(axis).dot(direction).abs() >= MOST_DRAFT_COS).then_some(None),
        Shape::Cone { axis, half_angle, .. } => {
            (unit(axis).dot(direction).abs() >= MOST_DRAFT_COS && half_angle.abs() <= MOST_DRAFT.det_asin()).then_some(None)
        }
        _ => None,
    }
}

/// A slab's walls as a prism takes them, how far they lean ([`Prism::draft`]), and the walls that
/// lean by another draft, with it ([`Prism::other`]).
type Section = (Vec<usize>, f64, Option<(Vec<usize>, f64)>);

/// The walls `across` a slab as a prism takes them, and their draft: when the planes among them lean
/// alike (each within [`SAME_DRAFT`] of their mean by area, the mean at least [`LEAST_DRAFT`]),
/// all of them with the rounds between them, leaning by that mean. A drafted shell's outside and
/// its cavity lean by two drafts (opposite ways, or the one square): when the planes fall in two
/// groups that each lean alike, split where their leans are furthest apart, the larger group by
/// area leans by the prism's draft and the other by its own ([`Prism::other`]); which loop of the
/// profile runs on which is checked when it is read. Else only the walls along `direction`
/// ([`is_wall`]), square.
fn section_of(faces: &[Face], across: &[usize], direction: Vec3, sign: f64, drafts: bool) -> Section {
    let square = || (across.iter().copied().filter(|&k| is_wall(&faces[k], direction)).collect(), 0.0, None);
    if !drafts {
        return square();
    }
    let mut leans: Vec<(usize, f64)> = across.iter().filter_map(|&k| lean(&faces[k], direction, sign).flatten().map(|l| (k, l))).collect();
    let area = |group: &[(usize, f64)]| group.iter().map(|&(k, _)| faces[k].area).sum::<f64>();
    let mean = |group: &[(usize, f64)]| {
        let weight = area(group);
        (weight > 0.0).then(|| group.iter().map(|&(k, l)| faces[k].area * l).sum::<f64>() / weight)
    };
    let alike = |group: &[(usize, f64)], mean: f64| group.iter().all(|&(_, l)| (l - mean).abs() <= SAME_DRAFT);
    if let Some(m) = mean(&leans)
        && m.abs() >= LEAST_DRAFT
        && alike(&leans, m)
    {
        return (across.to_vec(), m, None);
    }
    leans.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    let split = (1..leans.len()).max_by(|&i, &j| (leans[i].1 - leans[i - 1].1).total_cmp(&(leans[j].1 - leans[j - 1].1)));
    // Two drafts only where the groups lie further apart than walls leaning alike may: noise on
    // square walls spreads their leans, it does not part them.
    if let Some(split) = split.filter(|&i| leans[i].1 - leans[i - 1].1 > SAME_DRAFT) {
        let (low, high) = leans.split_at(split);
        if let (Some(a), Some(b)) = (mean(low), mean(high))
            && alike(low, a)
            && alike(high, b)
            && a.abs().max(b.abs()) >= LEAST_DRAFT
        {
            let as_read = |m: f64| if m.abs() < LEAST_DRAFT { 0.0 } else { m };
            let ((_, main), (group, other)) = if area(low) >= area(high) { ((low, a), (high, b)) } else { ((high, b), (low, a)) };
            return (across.to_vec(), as_read(main), Some((group.iter().map(|&(k, _)| k).collect(), as_read(other))));
        }
    }
    square()
}

/// Whether a face runs along `direction`: a plane square to the ends, or a cylinder along it.
fn is_wall(face: &Face, direction: Vec3) -> bool {
    match face.shape {
        Shape::Plane { normal, .. } => unit(normal).dot(direction).abs() <= SQUARE,
        Shape::Cylinder { axis, .. } => unit(axis).dot(direction).abs() >= SAME_DIRECTION,
        _ => false,
    }
}

/// Whether `face` lies about `axis`, and whether it is round there: a cylinder, cone or torus on
/// it, or a sphere centred on it; a plane square to it counts and is not round.
fn about(face: &Face, axis: &Axis, size: f64) -> Option<bool> {
    let square = |d: Vec3| unit(d).dot(axis.direction).abs() >= SAME_DIRECTION;
    let on = |p: Vec3| {
        let v = p - axis.point;
        (v - axis.direction * v.dot(axis.direction)).len() <= ON_THE_AXIS * size
    };
    match face.shape {
        Shape::Plane { normal, .. } => square(normal).then_some(false),
        Shape::Cylinder { point, axis, .. } => (square(axis) && on(point)).then_some(true),
        Shape::Cone { apex, axis, .. } => (square(axis) && on(apex)).then_some(true),
        Shape::Torus { center, axis, .. } => (square(axis) && on(center)).then_some(true),
        Shape::Sphere { center, .. } => on(center).then_some(true),
    }
}

/// The axis the round shapes share (each weighted by its area): of the cylinders, cones and tori,
/// the one whose axis most of them lie along (within 5° and a twentieth of `size`), refined over
/// those: its direction their weighted mean (with the planes square to it), its point the one
/// nearest all their axes. `None` without a round.
pub fn turning_axis(shapes: &[(Shape, f64)], size: f64) -> Option<Axis> {
    let lines: Vec<(Vec3, Vec3, f64)> = shapes.iter().filter_map(|&(shape, weight)| shape.axis().map(|(p, d)| (p, unit(d), weight))).collect();
    let cones: Vec<bool> = shapes.iter().filter(|(shape, _)| shape.axis().is_some()).map(|(shape, _)| matches!(shape, Shape::Cone { .. })).collect();
    if lines.is_empty() {
        return None;
    }
    let parallel = 5f64.to_radians().det_cos();
    let distance = |a: (Vec3, Vec3, f64), b: (Vec3, Vec3, f64)| {
        let v = b.0 - a.0;
        (v - a.1 * v.dot(a.1)).len()
    };
    let members = |seed: usize| -> Vec<usize> {
        (0..lines.len()).filter(|&k| lines[k].1.dot(lines[seed].1).abs() >= parallel && distance(lines[seed], lines[k]) <= size / 20.0).collect()
    };
    let weights: Vec<f64> = (0..lines.len()).map(|s| members(s).iter().map(|&k| lines[k].2).sum()).collect();
    let seed = (0..lines.len()).fold(0, |best, k| if weights[k] > weights[best] { k } else { best });
    let chosen = members(seed);
    let reference = lines[seed].1;
    let agree = |d: Vec3| if d.dot(reference) >= 0.0 { d } else { -d };
    let mut total = Vec3::ZERO;
    for &k in &chosen {
        total += agree(lines[k].1) * lines[k].2;
    }
    for &(shape, weight) in shapes {
        let Shape::Plane { normal, .. } = shape else { continue };
        let n = unit(normal);
        if n.dot(reference).abs() >= parallel {
            total += agree(n) * weight;
        }
    }
    let direction = total.normalized()?;
    // The point nearest all the members' axes: Σ w (I − d dᵀ) x = Σ w (I − d dᵀ) p, with a little
    // of the mean point along the axis, which the lines leave free.
    // Each line is taken where the part is: slid along its own direction to the level of the
    // members that are not cones. A cone's point is its apex, which on a barrel's shallow cone
    // lies a metre and more off the part; slid along the shared direction instead, a cone tilted
    // by a thousandth put the axis 1 to 3 mm off at the part (a car rim, 2026-12-01: its revolve
    // 0.85 mm off centre, one side of the barrel inside the scan and the other out past it).
    let near: Vec<usize> = chosen.iter().copied().filter(|&k| !cones[k]).collect();
    let near_weight: f64 = near.iter().map(|&k| lines[k].2).sum();
    let level = (near_weight > 0.0).then(|| near.iter().map(|&k| lines[k].0.dot(direction) * lines[k].2).sum::<f64>() / near_weight);
    let at_level = |k: usize| -> Vec3 {
        let (p, own) = (lines[k].0, agree(lines[k].1));
        match level {
            Some(level) if cones[k] && own.dot(direction) > 0.5 => p + own * ((level - p.dot(direction)) / own.dot(direction)),
            _ => p,
        }
    };
    let (mut matrix, mut right, mut mean, mut weight) = ([[0.0f64; 3]; 3], Vec3::ZERO, Vec3::ZERO, 0.0);
    let d = [direction.x, direction.y, direction.z];
    for &k in &chosen {
        let (p, w) = (at_level(k), lines[k].2);
        let along = p.dot(direction);
        right += (p - direction * along) * w;
        mean += p * w;
        weight += w;
        for (i, row) in matrix.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell += w * (f64::from(u8::from(i == j)) - d[i] * d[j]);
            }
        }
    }
    let mean = mean / weight.max(1e-300);
    let hold = 1e-6 * weight;
    for (i, row) in matrix.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell += hold * d[i] * d[j];
        }
    }
    right += direction * (hold * direction.dot(mean));
    let point = crate::symmetry::solve3(&matrix, [right.x, right.y, right.z]).map_or(lines[seed].0, |x| Vec3::new(x[0], x[1], x[2]));
    Some(Axis { point, direction })
}

/// Bands along the axis a turned axis is held to the scan in, at most, and the fewest triangles
/// of a band that counts.
const AXIS_BANDS: usize = 32;
const AXIS_BAND_LEAST: usize = 60;
/// Sectors round the axis (of 12) a band's triangles must lie in for its centre to be read.
const AXIS_SECTORS: usize = 9;
/// The bands must run this far along the axis, as a share of their radius, for the axis's lean to
/// be read from them; a flat disc gives its centre only.
const AXIS_LEAN_SPAN: f64 = 0.2;
/// The furthest an axis is moved onto the scan: this share of the turned faces' radius, and this
/// lean (a sine, about 1°). Further off than that, the shapes were no start to refine.
const AXIS_MOVE: f64 = 0.05;
const AXIS_LEAN: f64 = 0.0175;

/// `axis` held to the scan itself: moved and leaned so the turned faces' triangles (`triangles`,
/// those of the cylinders, cones and tori about it) lie as round about it as they can.
///
/// The shapes' own axes give it only as well as each was fitted: on a car rim (2026-12-01) the
/// barrel's shallow cones leaned 0.13° and a flat face 4° off was averaged in, and the axis stood
/// 0.065° off, the far lip 0.23 mm off centre, a third of the barrel out of a 0.2 mm tolerance for
/// that alone. Here the triangles are cut into bands along the axis; in each, the distance from
/// the axis goes as `r + k·h + a·cos θ + b·sin θ` round it, and `(a, b)` is how far the band's
/// centre is off the axis. A line through the bands' centres is the axis; done again from there
/// until it stays. The same axis back when the triangles do not go round it, are too few, or put
/// it further than a start that was right could be.
pub fn axis_on_scan(scan: &Scan, axis: &Axis, triangles: &[usize]) -> Axis {
    let Some(direction) = axis.direction.normalized() else { return *axis };
    let mut now = Axis { point: axis.point, direction };
    let middles: Vec<(Vec3, f64)> = triangles
        .iter()
        .filter_map(|&t| scan.corners(t))
        .map(|[a, b, c]| ((a + b + c) / 3.0, 0.5 * (b - a).cross(c - a).len()))
        .filter(|(_, area)| *area > 0.0)
        .collect();
    if middles.len() < 2 * AXIS_BAND_LEAST {
        return *axis;
    }
    let mut radius = 0.0;
    for _ in 0..4 {
        let Some((step, lean, r)) = axis_step(&middles, &now) else { return *axis };
        radius = r;
        let Some(leaned) = (now.direction + lean).normalized() else { return *axis };
        now = Axis { point: now.point + step, direction: leaned };
        if step.len() <= 1e-6 * r.max(1e-9) && lean.len() <= 1e-8 {
            break;
        }
    }
    let v = now.point - axis.point;
    let off = (v - direction * v.dot(direction)).len();
    let leaned = now.direction.cross(direction).len();
    if off <= AXIS_MOVE * radius && leaned <= AXIS_LEAN { now } else { *axis }
}

/// Slices along the axis the outer skin is read in.
const SKIN_BINS: usize = 100;
/// A triangle whose normal lies this close to square to the axis (a sine) and this far out from
/// it (a cosine) is skin facing out.
const SKIN_SQUARE: f64 = 0.3;
const SKIN_OUT: f64 = 0.7;
/// In a slice, the skin is the triangles within this share of the radius, and at least this many
/// tolerances, of the slice's outermost ones (its ninth tenth by radius).
const SKIN_BAND: f64 = 0.01;
const SKIN_BAND_TOLERANCES: f64 = 4.0;
/// The skin has to be this much rounder about a new axis (its rms off round, as a share) for the
/// axis to be moved: an axis that is right already stays where it is to the last digit.
const SKIN_ROUNDER: f64 = 0.9;

/// The triangles of the part's outer skin about `axis`: in each of [`SKIN_BINS`] slices along it,
/// those facing out from the axis that lie with the outermost. What a lathe or a mould turned
/// last: the surface a turned part is round about.
fn outer_skin(scan: &Scan, axis: &Axis, tolerance: f64) -> Vec<usize> {
    let (across, other) = crate::in_plane(axis.direction);
    // Each triangle facing out: its number, its height along the axis and how far from it.
    let facing: Vec<(usize, f64, f64)> = (0..scan.triangle_count())
        .filter_map(|t| {
            let [a, b, c] = scan.corners(t)?;
            let cross = (b - a).cross(c - a);
            let twice = cross.len();
            if !(twice > 0.0 && twice.is_finite()) {
                return None;
            }
            let v = (a + b + c) / 3.0 - axis.point;
            let (x, y) = (v.dot(across), v.dot(other));
            let r = x.det_hypot(y);
            let normal = cross / twice;
            let out = (normal.dot(across) * x + normal.dot(other) * y) / r;
            (r > 0.0 && normal.dot(axis.direction).abs() < SKIN_SQUARE && out > SKIN_OUT).then(|| (t, v.dot(axis.direction), r))
        })
        .collect();
    let (low, high) = facing.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), f| (lo.min(f.1), hi.max(f.1)));
    if !(high > low) {
        return Vec::new();
    }
    let mut bins: Vec<Vec<(usize, f64)>> = vec![Vec::new(); SKIN_BINS];
    for &(t, h, r) in &facing {
        let k = (((h - low) / (high - low) * SKIN_BINS as f64) as usize).min(SKIN_BINS - 1);
        if let Some(bin) = bins.get_mut(k) {
            bin.push((t, r));
        }
    }
    let mut skin = Vec::new();
    for bin in &mut bins {
        if bin.len() < AXIS_BAND_LEAST {
            continue;
        }
        bin.sort_by(|a, b| a.1.total_cmp(&b.1));
        let Some(&(_, outer)) = bin.get(bin.len() * 9 / 10) else { continue };
        let band = (SKIN_BAND * outer).max(SKIN_BAND_TOLERANCES * tolerance);
        skin.extend(bin.iter().filter(|(_, r)| (r - outer).abs() <= band).map(|(t, _)| *t));
    }
    skin
}

/// How far `triangles` lie from round about `axis` (rms, mm, weighed by area): in each of
/// [`SKIN_BINS`] slices along it, each one's distance from the axis against the slice's own, which
/// goes in a line with height. `None` when no slice holds enough of them.
fn off_round(scan: &Scan, axis: &Axis, triangles: &[usize]) -> Option<f64> {
    let (across, other) = crate::in_plane(axis.direction);
    let seen: Vec<(f64, f64, f64)> = triangles
        .iter()
        .filter_map(|&t| scan.corners(t))
        .map(|[a, b, c]| {
            let v = (a + b + c) / 3.0 - axis.point;
            (v.dot(axis.direction), v.dot(across).det_hypot(v.dot(other)), 0.5 * (b - a).cross(c - a).len())
        })
        .filter(|s| s.2 > 0.0)
        .collect();
    let (low, high) = seen.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| (lo.min(s.0), hi.max(s.0)));
    if !(high > low) {
        return None;
    }
    // For each slice: the sums of a weighted line of radius against height.
    let mut sums = vec![[0.0f64; 6]; SKIN_BINS];
    let bin_of = |h: f64| (((h - low) / (high - low) * SKIN_BINS as f64) as usize).min(SKIN_BINS - 1);
    for &(h, r, w) in &seen {
        if let Some(s) = sums.get_mut(bin_of(h)) {
            for (cell, add) in s.iter_mut().zip([w, w * h, w * r, w * h * h, w * h * r, w * r * r]) {
                *cell += add;
            }
        }
    }
    let (mut square, mut weight) = (0.0, 0.0);
    for [w, wh, wr, whh, whr, wrr] in sums {
        if !(w > 0.0) {
            continue;
        }
        let (mh, mr) = (wh / w, wr / w);
        let (shh, shr, srr) = (whh - w * mh * mh, whr - w * mh * mr, wrr - w * mr * mr);
        // What is left of the radii's spread once the line with height is taken out.
        let left = if shh > 1e-12 * w { srr - shr * shr / shh } else { srr };
        square += left.max(0.0);
        weight += w;
    }
    (weight > 0.0).then(|| (square / weight).sqrt())
}

/// `axis` held to the part's own outer skin ([`outer_skin`]), as [`axis_on_scan`] holds it to
/// the turned faces, and kept only where that skin is rounder about it ([`off_round`], by
/// [`SKIN_ROUNDER`]); else the same axis back.
pub fn axis_on_skin(scan: &Scan, axis: &Axis, tolerance: f64) -> Axis {
    let Some(direction) = axis.direction.normalized() else { return *axis };
    let start = Axis { point: axis.point, direction };
    let skin = outer_skin(scan, &start, tolerance);
    let Some(before) = off_round(scan, &start, &skin) else { return *axis };
    // The skin is picked about the axis it is to correct: picked again about the corrected one.
    let mut now = axis_on_scan(scan, &start, &skin);
    let again = outer_skin(scan, &now, tolerance);
    now = axis_on_scan(scan, &now, &again);
    match off_round(scan, &now, &skin) {
        Some(after) if after < SKIN_ROUNDER * before => now,
        _ => *axis,
    }
}

/// `axis` held to the part's outer skin and its flat rings ([`flat_rings`]: a wheel's lips, flange
/// and hub faces) together. The skin is a gentle cone along the axis and fixes its
/// direction only to about 0.05°; a ring 235 mm out fixes it ten times more sharply. A car rim as
/// scanned, its axis from the skin alone, read every flat ring tilted one way, the front lip 0.09°
/// (0.36-0.42 mm round the turn), while about an axis turned 0.05° toward the rings' the hub's
/// rings were true and both lips within 0.2 mm (2026-12-10).
///
/// The skin and the flat rings ([`flat_only`]) are fitted together ([`joint_step`]): where the
/// part's skin and its faces do not quite share one axis (two lips not quite parallel, a skin a
/// little out of round), each pulls by its area and the lever it has on the axis, as a turned
/// part's datum axis is fitted to all its datum faces at once. Kept only where both together lie
/// nearer it, within [`AXIS_MOVE`] and [`AXIS_LEAN`] of where it started; else the same axis back.
pub fn axis_on_rings(scan: &Scan, axis: &Axis, tolerance: f64) -> Axis {
    let Some(direction) = axis.direction.normalized() else { return *axis };
    let start = Axis { point: axis.point, direction };
    let rings = flat_only(scan, &start, &flat_rings(scan, &start, tolerance), tolerance);
    if rings.is_empty() {
        return *axis;
    }
    let skin = outer_skin(scan, &start, tolerance);
    // Only a part turned all round: its outer skin round about the axis within the tolerance (a
    // car rim's within 0.3 of it). A bracket's boss reads as turned too, but its skin is 1.7
    // tolerances off round, and turned 0.14° square to the plate round it, its model lost two
    // points within 0.2 mm (2026-12-11).
    if !off_round(scan, &start, &skin).is_some_and(|off| off <= SKIN_ROUND * tolerance) {
        return *axis;
    }
    let mut now = start;
    let mut first = None;
    let mut radius = 0.0;
    for _ in 0..3 {
        let Some((step, lean, rms, r)) = joint_step(scan, &now, &skin, &rings) else { return *axis };
        first.get_or_insert(rms);
        radius = r;
        let Some(leaned) = (now.direction + lean).normalized() else { return *axis };
        now = Axis { point: now.point + step, direction: leaned };
    }
    let after = joint_step(scan, &now, &skin, &rings).map(|s| s.2);
    let v = now.point - start.point;
    let off = (v - direction * v.dot(direction)).len();
    let leaned = now.direction.cross(direction).len();
    match (first, after) {
        (Some(before), Some(after)) if after <= before && off <= AXIS_MOVE * radius && leaned <= AXIS_LEAN => now,
        _ => *axis,
    }
}

/// The outer skin has to be round about the axis within this many tolerances (rms) for the flat
/// rings to be fitted with it ([`axis_on_rings`]).
const SKIN_ROUND: f64 = 1.0;
/// A ring is flat when its facing triangles lie within this many tolerances (rms) of a plane:
/// a lip's face, not the rounds and slopes beside it.
const RING_FLAT: f64 = 1.0;

/// The rings of `rings` that go round `axis` ([`AXIS_SECTORS`] of 12 sectors) and are flat
/// ([`RING_FLAT`]).
fn flat_only(scan: &Scan, axis: &Axis, rings: &[Vec<usize>], tolerance: f64) -> Vec<Vec<usize>> {
    let (across, other) = crate::in_plane(axis.direction);
    let mut out = Vec::new();
    for ring in rings {
        let seen: Vec<[f64; 4]> = ring
            .iter()
            .filter_map(|&t| scan.corners(t))
            .filter_map(|[a, b, c]| {
                let area = 0.5 * (b - a).cross(c - a).len();
                let v = (a + b + c) / 3.0 - axis.point;
                (area > 0.0).then(|| [v.dot(across), v.dot(other), v.dot(axis.direction), area])
            })
            .collect();
        let mut sectors = [false; 12];
        for s in &seen {
            let turn = s[1].det_atan2(s[0]) + std::f64::consts::PI;
            if let Some(sector) = sectors.get_mut(((turn / std::f64::consts::TAU * 12.0) as usize).min(11)) {
                *sector = true;
            }
        }
        let w: f64 = seen.iter().map(|s| s[3]).sum();
        if sectors.iter().filter(|s| **s).count() < AXIS_SECTORS || !(w > 0.0) {
            continue;
        }
        // Its own plane, h = h0 + bx x + by y, least squares by area: what is left is how flat it is.
        let mean = |i: usize| seen.iter().map(|s| s[i] * s[3]).sum::<f64>() / w;
        let (mx, my, mh) = (mean(0), mean(1), mean(2));
        let (mut sxx, mut sxy, mut syy, mut sxh, mut syh, mut shh) = (0.0f64, 0.0, 0.0, 0.0, 0.0, 0.0);
        for s in &seen {
            let (x, y, h, a) = (s[0] - mx, s[1] - my, s[2] - mh, s[3]);
            sxx += a * x * x;
            sxy += a * x * y;
            syy += a * y * y;
            sxh += a * x * h;
            syh += a * y * h;
            shh += a * h * h;
        }
        let det = sxx * syy - sxy * sxy;
        if !(det > 0.0) {
            continue;
        }
        let (bx, by) = ((syy * sxh - sxy * syh) / det, (sxx * syh - sxy * sxh) / det);
        let left = (shh - bx * sxh - by * syh).max(0.0) / w;
        if left.sqrt() <= RING_FLAT * tolerance {
            out.push(ring.clone());
        }
    }
    out
}

/// One pass of [`axis_on_rings`]: the axis's point moved square to it and its direction leaned so
/// that the outer skin `skin` is round about it slice by slice and the flat `rings` ([`flat_only`])
/// lie square to it, least squares by area over
/// both at once; and the rms of both about `axis` as it is, and the skin's mean radius. A skin
/// triangle at height h and place u round the axis is off its slice's circle by u · (c + h a) for
/// a move c and a lean a; a ring's triangle at (x, y) lies off its ring's height by -a · (x, y).
fn joint_step(scan: &Scan, axis: &Axis, skin: &[usize], rings: &[Vec<usize>]) -> Option<(Vec3, Vec3, f64, f64)> {
    let (across, other) = crate::in_plane(axis.direction);
    let mut matrix = vec![vec![0.0f64; 4]; 4];
    let mut right = vec![0.0f64; 4];
    let (mut square, mut weight, mut radius_sum, mut skin_weight) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    // Adds one group's rows (each `[row, target, weight]`), its means taken out (its own radius
    // or height).
    let mut add = |rows: &[([f64; 4], f64, f64)]| {
        let w: f64 = rows.iter().map(|r| r.2).sum();
        if !(w > 0.0) {
            return;
        }
        let mut mean_row = [0.0f64; 4];
        let mut mean_target = 0.0;
        for (row, target, wr) in rows {
            for i in 0..4 {
                mean_row[i] += row[i] * wr / w;
            }
            mean_target += target * wr / w;
        }
        for (row, target, wr) in rows {
            let a: [f64; 4] = std::array::from_fn(|i| row[i] - mean_row[i]);
            let t = target - mean_target;
            for i in 0..4 {
                right[i] += wr * a[i] * t;
                for j in 0..4 {
                    matrix[i][j] += wr * a[i] * a[j];
                }
            }
            square += wr * t * t;
        }
        weight += w;
    };
    // The skin by slices along the axis.
    let seen: Vec<([f64; 4], f64, f64, f64)> = skin
        .iter()
        .filter_map(|&t| scan.corners(t))
        .filter_map(|[a, b, c]| {
            let area = 0.5 * (b - a).cross(c - a).len();
            let v = (a + b + c) / 3.0 - axis.point;
            let (x, y, h) = (v.dot(across), v.dot(other), v.dot(axis.direction));
            let r = x.det_hypot(y);
            (area > 0.0 && r > 0.0).then(|| {
                let (ux, uy) = (x / r, y / r);
                ([ux, uy, h * ux, h * uy], r, area, h)
            })
        })
        .collect();
    let (low, high) = seen.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| (lo.min(s.3), hi.max(s.3)));
    if high > low {
        let mut slices: Vec<Vec<([f64; 4], f64, f64)>> = vec![Vec::new(); SKIN_BINS];
        for s in &seen {
            let k = (((s.3 - low) / (high - low) * SKIN_BINS as f64) as usize).min(SKIN_BINS - 1);
            if let Some(slice) = slices.get_mut(k) {
                slice.push((s.0, s.1, s.2));
            }
            radius_sum += s.1 * s.2;
            skin_weight += s.2;
        }
        for slice in &slices {
            add(slice);
        }
    }
    // The rings, each at its own height, read about this axis.
    for ring in rings {
        let rows: Vec<([f64; 4], f64, f64)> = ring
            .iter()
            .filter_map(|&t| scan.corners(t))
            .filter_map(|[a, b, c]| {
                let area = 0.5 * (b - a).cross(c - a).len();
                let v = (a + b + c) / 3.0 - axis.point;
                (area > 0.0).then(|| ([0.0, 0.0, -v.dot(across), -v.dot(other)], v.dot(axis.direction), area))
            })
            .collect();
        add(&rows);
    }
    if !(weight > 0.0 && skin_weight > 0.0) {
        return None;
    }
    let x = crate::solve_dense(matrix, right.clone())?;
    let (&cx, &cy, &ax, &ay) = (x.first()?, x.get(1)?, x.get(2)?, x.get(3)?);
    if ![cx, cy, ax, ay].iter().all(|v| v.is_finite()) {
        return None;
    }
    Some((across * cx + other * cy, across * ax + other * ay, (square / weight).sqrt(), radius_sum / skin_weight))
}

/// A triangle of a flat ring faces along the axis within this (a cosine, about 11°).
const RING_FACING: f64 = 0.98;
/// Heights of facing triangles farther apart than this many tolerances (and at least 1 mm) are
/// two rings; a ring is cut by radius into bands this wide (mm).
const RING_GAP_TOLERANCES: f64 = 5.0;
const RING_BAND: f64 = 10.0;

/// The scan's flat rings square to `axis`, as its triangles show them (Find All reads a car rim's
/// lips as no planes): the triangles facing along it ([`RING_FACING`]), in groups by height (a
/// gap of [`RING_GAP_TOLERANCES`] apart) and by radius ([`RING_BAND`]); each group one ring at its
/// own height. Whether a ring goes round the axis and is flat is [`flat_only`]'s to say.
fn flat_rings(scan: &Scan, axis: &Axis, tolerance: f64) -> Vec<Vec<usize>> {
    let (across, other) = crate::in_plane(axis.direction);
    let mut seen: Vec<(f64, f64, usize)> = (0..scan.triangle_count())
        .filter_map(|t| {
            let [a, b, c] = scan.corners(t)?;
            let n = (b - a).cross(c - a).normalized()?;
            if n.dot(axis.direction).abs() < RING_FACING {
                return None;
            }
            let v = (a + b + c) / 3.0 - axis.point;
            Some((v.dot(axis.direction), v.dot(across).det_hypot(v.dot(other)), t))
        })
        .collect();
    seen.sort_by(|p, q| p.0.total_cmp(&q.0));
    let gap = (RING_GAP_TOLERANCES * tolerance).max(1.0);
    let mut rings = Vec::new();
    let mut from = 0;
    for k in 1..=seen.len() {
        if k < seen.len() && seen[k].0 - seen[k - 1].0 <= gap {
            continue;
        }
        let mut by_band: std::collections::BTreeMap<i64, Vec<usize>> = std::collections::BTreeMap::new();
        for s in seen.get(from..k).unwrap_or_default() {
            by_band.entry((s.1 / RING_BAND).floor() as i64).or_default().push(s.2);
        }
        rings.extend(by_band.into_values());
        from = k;
    }
    rings
}

/// One pass of [`axis_on_scan`]: how far to move the axis's point (square to it) and what to add
/// to its direction, and the triangles' mean radius. `None` when too few bands go round the axis.
fn axis_step(middles: &[(Vec3, f64)], axis: &Axis) -> Option<(Vec3, Vec3, f64)> {
    let (across, other) = crate::in_plane(axis.direction);
    // Each triangle: height along the axis, distance from it, cos and sin of its place round it.
    let seen: Vec<[f64; 5]> = middles
        .iter()
        .filter_map(|&(m, area)| {
            let v = m - axis.point;
            let (x, y) = (v.dot(across), v.dot(other));
            let r = x.det_hypot(y);
            (r > 0.0).then(|| [v.dot(axis.direction), r, x / r, y / r, area])
        })
        .collect();
    let (low, high) = seen.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| (lo.min(s[0]), hi.max(s[0])));
    let weight: f64 = seen.iter().map(|s| s[4]).sum();
    if !(high >= low && weight > 0.0) {
        return None;
    }
    let radius = seen.iter().map(|s| s[1] * s[4]).sum::<f64>() / weight;
    let count = (seen.len() / (4 * AXIS_BAND_LEAST)).clamp(1, AXIS_BANDS);
    let band_of = |h: f64| if high > low { (((h - low) / (high - low) * count as f64) as usize).min(count - 1) } else { 0 };
    let mut bands: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (k, s) in seen.iter().enumerate() {
        if let Some(band) = bands.get_mut(band_of(s[0])) {
            band.push(k);
        }
    }
    // Each band's centre off the axis, at its mean height, with its weight.
    let mut centres: Vec<[f64; 4]> = Vec::new();
    for band in bands.iter().filter(|b| b.len() >= AXIS_BAND_LEAST) {
        let mut sectors = [false; 12];
        let (mut total, mut height) = (0.0, 0.0);
        for s in band.iter().filter_map(|&k| seen.get(k)) {
            let turn = s[3].det_atan2(s[2]) + std::f64::consts::PI;
            if let Some(sector) = sectors.get_mut(((turn / std::f64::consts::TAU * 12.0) as usize).min(11)) {
                *sector = true;
            }
            total += s[4];
            height += s[0] * s[4];
        }
        if sectors.iter().filter(|s| **s).count() < AXIS_SECTORS || !(total > 0.0) {
            continue;
        }
        let height = height / total;
        let (mut matrix, mut right) = (vec![vec![0.0f64; 4]; 4], vec![0.0f64; 4]);
        for s in band.iter().filter_map(|&k| seen.get(k)) {
            let row = [1.0, s[0] - height, s[2], s[3]];
            for i in 0..4 {
                right[i] += s[4] * row[i] * s[1];
                for j in 0..4 {
                    matrix[i][j] += s[4] * row[i] * row[j];
                }
            }
        }
        // A band all at one height has no slope to read: held to none.
        matrix[1][1] += 1e-9 * total * radius * radius;
        let Some(x) = crate::solve_dense(matrix, right) else { continue };
        if let (Some(&a), Some(&b)) = (x.get(2), x.get(3)) {
            centres.push([height, a, b, total]);
        }
    }
    let total: f64 = centres.iter().map(|c| c[3]).sum();
    if centres.is_empty() || !(total > 0.0) {
        return None;
    }
    let mean = |i: usize| centres.iter().map(|c| c[i] * c[3]).sum::<f64>() / total;
    let (h, a, b) = (mean(0), mean(1), mean(2));
    let spread = centres.iter().map(|c| (c[0] - h).det_powi(2) * c[3]).sum::<f64>() / total;
    // The line through the centres: its slope is the lean, where the bands run far enough along.
    let (lean_a, lean_b) = if centres.len() >= 3 && spread.sqrt() >= AXIS_LEAN_SPAN * radius / 2.0 {
        let slope = |i: usize| centres.iter().map(|c| (c[0] - h) * (c[i] - mean(i)) * c[3]).sum::<f64>() / total / spread;
        (slope(1), slope(2))
    } else {
        (0.0, 0.0)
    };
    // The centre at height 0, where the axis's point is measured from.
    let step = across * (a - lean_a * h) + other * (b - lean_b * h);
    Some((step, across * lean_a + other * lean_b, radius))
}

/// The part as turned, if most of what the shapes cover lies about one axis. `size` is the part's.
pub fn revolve(faces: &[Face], size: f64) -> Option<Revolve> {
    round_axis(faces, size).filter(|r| r.share >= MOSTLY_TURNED)
}

/// The axis round shapes share ([`LEAST_ROUND`] of them or more), with the faces about it and
/// their share, however little of the part it is: a wheel's rim and hub turn about it while its
/// flat spokes do not, so it is no turned part [`revolve`] reads, but the axis is what a person
/// rebuilding it by hand needs first.
pub fn round_axis(faces: &[Face], size: f64) -> Option<Revolve> {
    let weighted: Vec<(Shape, f64)> = faces.iter().map(|f| (f.shape, f.area)).collect();
    let axis = turning_axis(&weighted, size)?;
    // A piece of another face's surface (no area of its own) is read with that face.
    let on: Vec<(usize, bool)> =
        faces.iter().enumerate().filter(|(_, f)| f.area > 0.0).filter_map(|(k, f)| about(f, &axis, size).map(|round| (k, round))).collect();
    let total: f64 = faces.iter().map(|f| f.area).sum();
    let members: Vec<usize> = on.iter().map(|m| m.0).collect();
    let share = members.iter().map(|&k| faces[k].area).sum::<f64>() / total.max(1e-300);
    (on.iter().filter(|m| m.1).count() >= LEAST_ROUND).then_some(Revolve { axis, members, share })
}

/// The faces of `faces` not in `members` that repeat evenly round `axis` (a wheel's spokes, a
/// hub's bosses): grouped by kind, size, tilt to the axis and distance from it, each group's
/// places round the axis evenly spaced, every place filled or all but one (Find All may read a
/// face on four spokes of five), faces at no place (a spoke's other face beside it) left out
/// ([`at_places`]). The count most of their area repeats at (a group of twice as many, a spoke's
/// two mirrored sides, counts too). `None` with fewer than three places.
pub fn spokes_about(faces: &[Face], axis: &Axis, members: &[usize]) -> Option<Spokes> {
    let (across, other) = crate::in_plane(axis.direction);
    struct Seen {
        k: usize,
        kind: Kind,
        size: f64,
        tilt: f64,
        reach: f64,
        angle: f64,
    }
    let seen: Vec<Seen> = faces
        .iter()
        .enumerate()
        .filter(|(k, f)| f.area > 0.0 && !members.contains(k))
        .map(|(k, f)| {
            let (kind, size, direction, place) = match f.shape {
                Shape::Plane { point, normal } => (Kind::Plane, f.area, Some(normal), point),
                Shape::Cylinder { point, axis, radius } => (Kind::Cylinder, radius, Some(axis), point),
                Shape::Sphere { center, radius } => (Kind::Sphere, radius, None, center),
                Shape::Cone { apex, axis, half_angle } => (Kind::Cone, half_angle, Some(axis), apex),
                Shape::Torus { center, axis, minor, .. } => (Kind::Torus, minor, Some(axis), center),
            };
            let d = place - axis.point;
            let off = d - axis.direction * d.dot(axis.direction);
            let tilt = direction.and_then(|v| v.normalized()).map_or(0.0, |v| v.dot(axis.direction).abs());
            Seen { k, kind, size, tilt, reach: off.len(), angle: off.dot(other).det_atan2(off.dot(across)).rem_euclid(TAU) }
        })
        .collect();
    let total: f64 = faces.iter().map(|f| f.area).sum();
    let mut used = vec![false; seen.len()];
    // (count, faces, area, places) of each group of alike faces that repeats round the axis: at
    // the count that takes the most of it ([`at_places`]: every place filled, or all but one),
    // the fewest places where two take as many (a ring of ten is a ring of five too).
    let mut groups: Vec<(usize, Vec<usize>, f64, Vec<f64>)> = Vec::new();
    for i in 0..seen.len() {
        if used[i] {
            continue;
        }
        let a = &seen[i];
        let group: Vec<usize> = (i..seen.len())
            .filter(|&j| {
                let b = &seen[j];
                !used[j]
                    && a.kind == b.kind
                    && (a.size - b.size).abs() <= SPOKE_SIZE * a.size.max(b.size)
                    && (a.tilt - b.tilt).abs() <= SPOKE_TILT
                    && (a.reach - b.reach).abs() <= SPOKE_REACH * a.reach.max(b.reach).max(1e-9)
            })
            .collect();
        if group.len() < 3 || a.reach <= 0.0 {
            continue;
        }
        let angles: Vec<f64> = group.iter().map(|&j| seen[j].angle).collect();
        let mut best: Option<(usize, Vec<usize>, Vec<f64>)> = None;
        for n in 3..=MOST_SPOKES.min(2 * group.len()) {
            if let Some((at, places)) = at_places(&angles, n)
                && best.as_ref().is_none_or(|b| at.len() > b.1.len())
            {
                best = Some((n, at, places));
            }
        }
        if let Some((n, at, places)) = best {
            let members: Vec<usize> = at.iter().filter_map(|&m| group.get(m).copied()).collect();
            for &j in &members {
                used[j] = true;
            }
            let area = members.iter().map(|&j| faces[seen[j].k].area).sum();
            groups.push((n, members.iter().map(|&j| seen[j].k).collect(), area, places));
        }
    }
    // The count most area repeats at; a group of twice as many counts towards it.
    let count = groups.iter().map(|g| g.0).max_by(|&x, &y| {
        let area = |n: usize| groups.iter().filter(|g| g.0 == n || g.0 == 2 * n).map(|g| g.2).sum::<f64>();
        area(x).total_cmp(&area(y)).then(y.cmp(&x))
    })?;
    let mut chosen: Vec<usize> = groups.iter().filter(|g| g.0 == count || g.0 == 2 * count).flat_map(|g| g.1.iter().copied()).collect();
    chosen.sort_unstable();
    // Where the spokes are: the places of the largest group with one per spoke (a group of twice
    // as many has a spoke's two flanks, and halfway between those is inside the spoke).
    let one_each = groups.iter().filter(|g| g.0 == count).max_by(|a, b| a.2.total_cmp(&b.2))?;
    let angles = one_each.3.clone();
    let area: f64 = chosen.iter().map(|&k| faces[k].area).sum();
    Some(Spokes { count, faces: chosen, angles, share: area / total.max(1e-300) })
}

/// The most places round an axis a repeat is read at.
const MOST_SPOKES: usize = 24;
/// From this many places a repeat is read with one place not filled.
const PARTIAL_FROM: usize = 5;

/// Where `angles` (radians round an axis) sit at `n` places evenly round it: the offset that puts
/// the most of them within [`SPOKE_EVEN`] of a step of a place, one per place (the nearest where
/// two share one). The indices of those angles and the `n` places (the offset their mean
/// gives), low to high, where they fill every place, or all but one from [`PARTIAL_FROM`] places
/// up; `None` otherwise. Angles at no place (a spoke's other face read beside it) are left out.
fn at_places(angles: &[f64], n: usize) -> Option<(Vec<usize>, Vec<f64>)> {
    if n < 3 {
        return None;
    }
    let step = TAU / n as f64;
    let reach = SPOKE_EVEN * step;
    // signed distance from `x` to the nearest place of the ring through `base`
    let off = |x: f64, base: f64| {
        let d = (x - base).rem_euclid(step);
        if d > 0.5 * step { d - step } else { d }
    };
    let mut best: Option<(Vec<usize>, f64)> = None;
    for &base in angles {
        // one angle per place: the nearest
        let mut slot: Vec<Option<(usize, f64)>> = vec![None; n];
        for (m, &x) in angles.iter().enumerate() {
            let d = off(x, base);
            if d.abs() > reach {
                continue;
            }
            let k = (((x - d - base) / step).round() as i64).rem_euclid(n as i64) as usize;
            if let Some(cell) = slot.get_mut(k)
                && cell.is_none_or(|(_, e)| d.abs() < e.abs())
            {
                *cell = Some((m, d));
            }
        }
        let at: Vec<(usize, f64)> = slot.into_iter().flatten().collect();
        if best.as_ref().is_none_or(|b| at.len() > b.0.len()) {
            let mean = at.iter().map(|(_, d)| d).sum::<f64>() / at.len().max(1) as f64;
            best = Some((at.iter().map(|(m, _)| *m).collect(), (base + mean).rem_euclid(step)));
        }
    }
    let (at, first) = best?;
    // all but one only from five places up: three of four (or two of three) fall at even places
    // by chance
    let least = if n >= PARTIAL_FROM { n - 1 } else { n };
    if at.len() < least {
        return None;
    }
    let mut places: Vec<f64> = (0..n).map(|k| (first + k as f64 * step).rem_euclid(TAU)).collect();
    places.sort_by(f64::total_cmp);
    Some((at, places))
}

/// What a shape is, for telling alike from unlike: its kind, its size, the direction it holds.
struct Likeness {
    kind: Kind,
    size: f64,
    direction: Option<Vec3>,
    place: Vec3,
}

fn likeness(face: &Face) -> Option<Likeness> {
    // A piece of another face's surface is no shape of its own to repeat.
    if !(face.area > 0.0) {
        return None;
    }
    match face.shape {
        Shape::Cylinder { point, axis, radius } => Some(Likeness { kind: Kind::Cylinder, size: radius, direction: Some(unit(axis)), place: point }),
        Shape::Sphere { center, radius } => Some(Likeness { kind: Kind::Sphere, size: radius, direction: None, place: center }),
        Shape::Plane { point, normal } => Some(Likeness { kind: Kind::Plane, size: face.area, direction: Some(unit(normal)), place: point }),
        _ => None,
    }
}

fn alike(a: &Likeness, b: &Likeness) -> bool {
    let share = if a.kind == Kind::Plane { SAME_AREA } else { SAME_RADIUS };
    a.kind == b.kind
        && (a.size - b.size).abs() <= share * a.size.max(b.size)
        && match (a.direction, b.direction) {
            (Some(x), Some(y)) => x.dot(y).abs() >= SAME_DIRECTION,
            _ => true,
        }
}

/// Where a shape lies among those alike: a cylinder by where its axis crosses a plane square to
/// it, a plane by its level along its normal.
fn place_of(like: &Likeness) -> Vec3 {
    let direction = like.direction.unwrap_or(Vec3::Z);
    match like.kind {
        Kind::Cylinder => like.place - direction * like.place.dot(direction),
        Kind::Plane => direction * like.place.dot(direction).abs(),
        _ => like.place,
    }
}

/// Whether `other` stands on the axis `round` (a point and a unit direction), within a share of
/// `radius`.
fn on_axis_of(round: (Vec3, Vec3), other: &Shape, radius: f64) -> bool {
    other.axis().is_some_and(|(point, direction)| {
        let v = point - round.0;
        unit(direction).dot(round.1).abs() >= SAME_DIRECTION && (v - round.1 * v.dot(round.1)).len() <= SAME_AXIS * radius
    })
}

/// The repeats of cylinders a solid can be built with as a pattern: none of a place's faces is a
/// round of an edge (`rounds`). Where each place has the same kinds of round on its axis, a
/// counterbore or countersink goes with its hole; where they differ, only what repeats is planned.
pub fn pattern_plans(faces: &[Face], repeats: &[Repeat], rounds: &BTreeSet<usize>) -> Vec<PatternPlan> {
    let mut taken = vec![false; faces.len()];
    let mut plans = Vec::new();
    for repeat in repeats.iter().filter(|r| r.kind == Kind::Cylinder) {
        let place = |member: usize| -> Vec<usize> {
            let Shape::Cylinder { radius, .. } = faces[member].shape else { return Vec::new() };
            let Some((p, d)) = faces[member].shape.axis() else { return Vec::new() };
            (0..faces.len()).filter(|&k| on_axis_of((p, unit(d)), &faces[k].shape, radius)).collect()
        };
        let mut places: Vec<Vec<usize>> = repeat.members.iter().map(|&m| place(m)).collect();
        let kinds = |list: &[usize]| {
            let mut kinds: Vec<u8> = list.iter().map(|&k| faces[k].shape.kind() as u8).collect();
            kinds.sort_unstable();
            kinds
        };
        if places.iter().any(|p| kinds(p) != kinds(&places[0])) {
            places = repeat.members.iter().map(|&m| vec![m]).collect();
        }
        let Some(first) = places.first().cloned() else { continue };
        if places.iter().flatten().any(|k| rounds.contains(k) || taken[*k]) {
            continue;
        }
        for &k in places.iter().flatten() {
            taken[k] = true;
        }
        let rest = places[1..].concat();
        let off = off_the_layout(faces, repeat);
        plans.push(PatternPlan { repeat: repeat.clone(), first, rest, off });
    }
    plans
}

/// `p` turned `angle` radians about the unit `axis` through the origin.
fn turned(p: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let (s, c) = angle.det_sin_cos();
    p * c + axis.cross(p) * s + axis * (axis.dot(p) * (1.0 - c))
}

/// How far the worst of a repeat's places lies from the nearest place of its even layout.
fn off_the_layout(faces: &[Face], repeat: &Repeat) -> f64 {
    let likes: Vec<Likeness> = repeat.members.iter().filter_map(|&m| likeness(&faces[m])).collect();
    let radial = likes.iter().any(|l| l.direction.zip(likes[0].direction).is_some_and(|(a, b)| a.dot(b).abs() < SAME_DIRECTION));
    let places: Vec<Vec3> = match repeat.layout {
        Layout::Circular { centre, .. } if radial => likes.iter().filter_map(|l| ring_place(l, centre)).collect(),
        _ => likes.iter().map(place_of).collect(),
    };
    let Some(&start) = places.first() else { return 0.0 };
    let even: Vec<Vec3> = match repeat.layout {
        Layout::Linear { step } => (0..repeat.places.max(places.len())).map(|k| start + step * k as f64).collect(),
        Layout::Circular { centre, axis, angle } => {
            (0..repeat.places.max(places.len())).map(|k| centre + turned(start - centre, axis, angle * k as f64)).collect()
        }
        Layout::Grid { step, across, columns, rows } => {
            (0..rows).flat_map(|row| (0..columns).map(move |column| start + step * column as f64 + across * row as f64)).collect()
        }
    };
    places.iter().map(|p| even.iter().map(|e| p.dist(*e)).fold(f64::INFINITY, f64::min)).fold(0.0, f64::max)
}

/// The repeats among the faces, those of the most members first.
pub fn repeats(faces: &[Face]) -> Vec<Repeat> {
    let likes: Vec<Option<Likeness>> = faces.iter().map(likeness).collect();
    let mut grouped = vec![false; faces.len()];
    let mut found: Vec<Repeat> = Vec::new();
    for first in 0..faces.len() {
        let Some(like) = &likes[first] else { continue };
        if grouped[first] {
            continue;
        }
        let members: Vec<usize> =
            (first..faces.len()).filter(|&k| !grouped[k] && likes[k].as_ref().is_some_and(|other| alike(like, other))).collect();
        if members.len() < LEAST_REPEATS {
            continue;
        }
        let places: Vec<Vec3> = members.iter().filter_map(|&k| likes[k].as_ref().map(place_of)).collect();
        let normal = like.direction.filter(|_| like.kind != Kind::Plane);
        let laid_out = in_a_line(&members, &places, like.kind)
            .or_else(|| round_a_circle(&members, &places, like.kind, normal))
            .or_else(|| in_a_grid(&members, &places, like.kind));
        if let Some(repeat) = laid_out {
            for &k in &repeat.members {
                grouped[k] = true;
            }
            found.push(repeat);
        }
    }
    // What is left of the cylinders of one radius may be a ring drilled along the radius.
    for first in 0..faces.len() {
        let Some(like) = likes[first].as_ref().filter(|l| l.kind == Kind::Cylinder && !grouped[first]) else { continue };
        let members: Vec<usize> = (first..faces.len())
            .filter(|&k| {
                !grouped[k]
                    && likes[k]
                        .as_ref()
                        .is_some_and(|o| o.kind == Kind::Cylinder && (o.size - like.size).abs() <= SAME_RADIUS * like.size.max(o.size))
            })
            .collect();
        if let Some(repeat) = radial_ring(&members, &likes) {
            for &k in &repeat.members {
                grouped[k] = true;
            }
            found.push(repeat);
        }
    }
    found.sort_by_key(|a| std::cmp::Reverse(a.members.len()));
    found
}

/// Where cylinder `like` lies in a ring drilled along the radius about `centre`: a unit along its
/// axis from the centre, the way out to where it was fitted.
fn ring_place(like: &Likeness, centre: Vec3) -> Option<Vec3> {
    let direction = like.direction?;
    let out = (like.place - centre).dot(direction);
    (out.abs() > SAME_AXIS * like.size).then(|| centre + direction * out.signum())
}

/// The ring among `members` (cylinders of one radius) drilled along the radius about one axis: at
/// least [`LEAST_REPEATS`] whose axes are square to the axis two of them make and pass within
/// [`RADIAL_CROSSING`] of their radius of the point they cross, evenly all the way round.
fn radial_ring(members: &[usize], likes: &[Option<Likeness>]) -> Option<Repeat> {
    let line = |k: usize| likes[k].as_ref().and_then(|l| Some((l.place, l.direction?, l.size)));
    for (i, &a) in members.iter().enumerate() {
        let (p, d, radius) = line(a)?;
        for &b in &members[i + 1..] {
            let Some((q, e, _)) = line(b) else { continue };
            let axis = d.cross(e);
            if axis.len() < (1.0 - SAME_DIRECTION * SAME_DIRECTION).sqrt() {
                continue;
            }
            let axis = unit(axis);
            let w = p - q;
            let (dd, de, ee, dw, ew) = (d.dot(d), d.dot(e), e.dot(e), d.dot(w), e.dot(w));
            let across = dd * ee - de * de;
            let (s, t) = ((de * ew - ee * dw) / across, (dd * ew - de * dw) / across);
            let (on_a, on_b) = (p + d * s, q + e * t);
            if on_a.dist(on_b) > RADIAL_CROSSING * radius {
                continue;
            }
            let centre = (on_a + on_b) * 0.5;
            let off_line = |k: usize| {
                let Some((r, f, _)) = line(k) else { return f64::INFINITY };
                let v = centre - r;
                (v - f * v.dot(f)).len()
            };
            let ring: Vec<usize> = members
                .iter()
                .copied()
                .filter(|&k| line(k).is_some_and(|(_, f, _)| f.dot(axis).abs() <= SQUARE) && off_line(k) <= RADIAL_CROSSING * radius)
                .collect();
            if ring.len() < LEAST_REPEATS {
                continue;
            }
            let Some(places) = ring.iter().map(|&k| likes[k].as_ref().and_then(|l| ring_place(l, centre))).collect::<Option<Vec<Vec3>>>() else {
                continue;
            };
            if let Some(repeat) = round_a_circle(&ring, &places, Kind::Cylinder, Some(axis)) {
                return Some(repeat);
            }
        }
    }
    None
}

/// The most places a ring of holes is read with, however few were found.
const MOST_PLACES: usize = 36;

/// `repeats` with the rings of holes the scanner saw only part of: holes alike (cylinders of one
/// radius that `hole` says are holes, in no repeat yet) about the turned part's `axis`, along it
/// (a bolt circle) or along its radius (holes drilled into a shaft's side), at whole steps of one
/// angle round it, the fewest places that holds them all. Each place no hole was found at must be
/// one the scan says nothing against: no point of it within nine tenths of the hole's radius of
/// where the hole's axis would run there, over the length the found holes' walls run (a face
/// across the place says there is no hole; a hole there would have shown its wall). And more
/// holes must be found than places filled so: the ring is what the holes found say, the scan
/// only not against it. `span` is how far a face runs along a direction.
pub fn with_unscanned_places(
    scan: &Scan,
    faces: &[Face],
    mut repeats: Vec<Repeat>,
    axis: Option<Axis>,
    hole: &dyn Fn(usize) -> bool,
    span: &dyn Fn(usize, Vec3) -> Option<(f64, f64)>,
    tolerance: f64,
) -> Vec<Repeat> {
    let Some(axis) = axis else { return repeats };
    let a = unit(axis.direction);
    if a == Vec3::ZERO {
        return repeats;
    }
    let grouped: BTreeSet<usize> = repeats.iter().flat_map(|r| r.members.iter().copied()).collect();
    // Each free hole: its radius, axis point and direction, and the way out from the part's axis to
    // it (along the axis for a bolt circle's hole, its own direction for one along the radius).
    let free: Vec<(usize, f64, Vec3, Vec3, Vec3)> = (0..faces.len())
        .filter(|&k| !grouped.contains(&k) && hole(k))
        .filter_map(|k| {
            let Shape::Cylinder { point, axis: d, radius } = faces[k].shape else { return None };
            let d = unit(d);
            let v = point - axis.point;
            let out = if d.dot(a).abs() >= SAME_DIRECTION {
                v - a * v.dot(a)
            } else if d.dot(a).abs() <= SQUARE {
                // Along the radius: its axis passes the part's axis.
                let w = v - a * v.dot(a);
                let off = w - d * w.dot(d);
                if off.len() > RADIAL_CROSSING * radius {
                    return None;
                }
                d * w.dot(d).signum()
            } else {
                return None;
            };
            let out = out.normalized()?;
            Some((k, radius, point, d, out))
        })
        .collect();
    let mut used = vec![false; free.len()];
    for i in 0..free.len() {
        if used[i] {
            continue;
        }
        let (_, radius, _, d0, out0) = free[i];
        let along = d0.dot(a).abs() >= SAME_DIRECTION;
        let distance = |p: Vec3| {
            let v = p - axis.point;
            (v - a * v.dot(a)).len()
        };
        let group: Vec<usize> = (i..free.len())
            .filter(|&j| {
                let (_, r, p, d, _) = free[j];
                !used[j]
                    && (r - radius).abs() <= SAME_RADIUS * r.max(radius)
                    && (d.dot(a).abs() >= SAME_DIRECTION) == along
                    && (!along || (distance(p) - distance(free[i].2)).abs() <= EVEN * distance(free[i].2).max(radius))
            })
            .collect();
        if group.len() < 2 {
            continue;
        }
        // Each one's angle from the first, round the axis, and the fewest even places holding all.
        let angle_of = |out: Vec3| out0.cross(out).dot(a).det_atan2(out0.dot(out)).rem_euclid(TAU);
        let mut angles: Vec<(f64, usize)> = group.iter().map(|&j| (angle_of(free[j].4), j)).collect();
        angles.sort_by(|x, y| x.0.total_cmp(&y.0));
        let Some(places) = ((group.len() + 1)..=MOST_PLACES).find(|&n| {
            let step = TAU / n as f64;
            let mut at: Vec<usize> = angles.iter().map(|(t, _)| (t / step).round() as usize % n).collect();
            let even = angles.iter().all(|(t, _)| (t - (t / step).round() * step).abs() <= EVEN * step);
            at.dedup();
            even && at.len() == angles.len()
        }) else {
            continue;
        };
        let step = TAU / places as f64;
        let taken: BTreeSet<usize> = angles.iter().map(|(t, _)| (t / step).round() as usize % places).collect();
        let empty: Vec<usize> = (0..places).filter(|k| !taken.contains(k)).collect();
        if empty.len() >= group.len() {
            continue;
        }
        // Where the first hole's wall runs, turned to each empty place: no point of the scan near.
        let (first, _, point, d, _) = free[i];
        let Some((least, most)) = span(first, d) else { continue };
        let margin = 2.0 * tolerance + 0.1 * radius;
        let (from, to) = (point + d * (least - margin - point.dot(d)), point + d * (most + margin - point.dot(d)));
        let near = 0.9 * radius;
        let clear = |k: usize| {
            let turn = |p: Vec3| axis.point + turned(p - axis.point, a, step * k as f64);
            let (p, q) = (turn(from), turn(to));
            let pq = q - p;
            let length2 = pq.len2();
            !scan.positions.iter().any(|&x| {
                let t = if length2 > 0.0 { ((x - p).dot(pq) / length2).clamp(0.0, 1.0) } else { 0.0 };
                x.dist(p + pq * t) < near
            })
        };
        if !empty.iter().all(|&k| clear(k)) {
            continue;
        }
        for &(_, j) in &angles {
            used[j] = true;
        }
        let members: Vec<usize> = angles.iter().map(|&(_, j)| free[j].0).collect();
        repeats.push(Repeat { kind: Kind::Cylinder, members, layout: Layout::Circular { centre: axis.point, axis: a, angle: step }, places });
    }
    repeats.sort_by_key(|r| std::cmp::Reverse(r.members.len()));
    repeats
}

/// The members, if they lie along a line evenly spaced.
fn in_a_line(members: &[usize], places: &[Vec3], kind: Kind) -> Option<Repeat> {
    let mut far = (0, 0, 0.0);
    for a in 0..places.len() {
        for b in a + 1..places.len() {
            let d = places[a].dist(places[b]);
            if d > far.2 {
                far = (a, b, d);
            }
        }
    }
    if !(far.2 > 0.0) {
        return None;
    }
    let along = (places[far.1] - places[far.0]) / far.2;
    let mut order: Vec<(f64, usize)> = places.iter().enumerate().map(|(k, p)| ((*p - places[far.0]).dot(along), k)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let step = far.2 / (places.len() - 1) as f64;
    for (index, (at, k)) in order.iter().enumerate() {
        let off = (places[*k] - places[far.0] - along * *at).len();
        if (*at - step * index as f64).abs() > EVEN * step || off > EVEN * step {
            return None;
        }
    }
    Some(Repeat { kind, members: order.iter().map(|o| members[o.1]).collect(), layout: Layout::Linear { step: along * step }, places: members.len() })
}

/// The members, if they lie round a circle at even angles. `axis` is the direction they hold,
/// when they hold one; otherwise it is worked out.
fn round_a_circle(members: &[usize], places: &[Vec3], kind: Kind, axis: Option<Vec3>) -> Option<Repeat> {
    let middle = places.iter().fold(Vec3::ZERO, |s, p| s + *p) / places.len() as f64;
    let axis = match axis {
        Some(axis) => axis,
        None => {
            let a = places[0] - middle;
            unit(places.iter().map(|p| a.cross(*p - middle)).max_by(|x, y| x.len2().total_cmp(&y.len2()))?)
        }
    };
    if axis == Vec3::ZERO {
        return None;
    }
    let (across, other) = in_plane(axis);
    let mut around: Vec<(f64, usize, f64)> = places
        .iter()
        .enumerate()
        .map(|(k, p)| {
            let d = *p - middle;
            let (x, y) = (d.dot(across), d.dot(other));
            (y.det_atan2(x).rem_euclid(TAU), k, x.det_hypot(y))
        })
        .collect();
    let radius = around.iter().map(|a| a.2).sum::<f64>() / around.len() as f64;
    if !(radius > 0.0) || around.iter().any(|a| (a.2 - radius).abs() > EVEN * radius) {
        return None;
    }
    around.sort_by(|a, b| a.0.total_cmp(&b.0));
    let angle = TAU / around.len() as f64;
    for pair in around.windows(2) {
        if ((pair[1].0 - pair[0].0) - angle).abs() > EVEN * angle {
            return None;
        }
    }
    Some(Repeat {
        kind,
        members: around.iter().map(|a| members[a.1]).collect(),
        layout: Layout::Circular { centre: middle, axis, angle },
        places: members.len(),
    })
}

/// The members, if they fill a grid of at least two rows and two columns, every place taken, none
/// twice. Its directions may lean, as a sheared grid's do. The steps are a fit to every place.
fn in_a_grid(members: &[usize], places: &[Vec3], kind: Kind) -> Option<Repeat> {
    let between: Vec<Vec3> = (0..places.len()).flat_map(|a| (a + 1..places.len()).map(move |b| places[b] - places[a])).collect();
    let shortest = |steps: &mut dyn Iterator<Item = Vec3>| steps.filter(|s| s.len() > 0.0).min_by(|a, b| a.len2().total_cmp(&b.len2()));
    // Each along its largest component's positive way, whatever order the places came in.
    let forward = |s: Vec3| if [s.x, s.y, s.z].into_iter().max_by(|a, b| a.abs().total_cmp(&b.abs())).is_some_and(|c| c < 0.0) { -s } else { s };
    let one = forward(shortest(&mut between.iter().copied())?);
    let two = forward(shortest(&mut between.iter().copied().filter(|s| unit(one).cross(unit(*s)).len() >= NOT_IN_LINE))?);
    let (oo, ot, tt) = (one.dot(one), one.dot(two), two.dot(two));
    let square = oo * tt - ot * ot;
    if !(square > 0.0) {
        return None;
    }
    let cell = |p: Vec3| {
        let (o, t) = ((p - places[0]).dot(one), (p - places[0]).dot(two));
        (((o * tt - t * ot) / square).round() as i64, ((t * oo - o * ot) / square).round() as i64)
    };
    let counted: Vec<(i64, i64)> = places.iter().map(|p| cell(*p)).collect();
    let (left, low) = (counted.iter().map(|c| c.0).min()?, counted.iter().map(|c| c.1).min()?);
    let cells: Vec<(usize, usize)> = counted.iter().map(|c| ((c.0 - left) as usize, (c.1 - low) as usize)).collect();
    let columns = cells.iter().map(|c| c.0).max()? + 1;
    let rows = cells.iter().map(|c| c.1).max()? + 1;
    if columns < 2 || rows < 2 || columns * rows != places.len() {
        return None;
    }
    let mut taken = vec![false; places.len()];
    for &(column, row) in &cells {
        if std::mem::replace(taken.get_mut(row * columns + column)?, true) {
            return None;
        }
    }
    let middle = places.iter().fold(Vec3::ZERO, |s, p| s + *p) / places.len() as f64;
    let centred = |k: usize, size: usize| k as f64 - (size - 1) as f64 / 2.0;
    let sum = |column: bool| {
        let (mut along, mut weight) = (Vec3::ZERO, 0.0);
        for (place, c) in places.iter().zip(&cells) {
            let at = if column { centred(c.0, columns) } else { centred(c.1, rows) };
            along += (*place - middle) * at;
            weight += at * at;
        }
        along / weight
    };
    let (step, across) = (sum(true), sum(false));
    let limit = EVEN * step.len().min(across.len());
    for (place, c) in places.iter().zip(&cells) {
        if (middle + step * centred(c.0, columns) + across * centred(c.1, rows)).dist(*place) > limit {
            return None;
        }
    }
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_by_key(|&k| (cells[k].1, cells[k].0));
    Some(Repeat {
        kind,
        members: order.iter().map(|&k| members[k]).collect(),
        layout: Layout::Grid { step, across, columns, rows },
        places: members.len(),
    })
}

/// The round holes among the faces (`is_hole` tells them) that `explained` (what a prism's
/// profile or the turned profile holds) leaves out; where holes repeat, only the first is kept,
/// with the repeat. `span` is how far a face runs along a direction; `middle` the scan's, and
/// `tolerance` the scan's. A blind hole's bottom is at its flat face, where it has one
/// ([`flat_bottom`]).
pub fn holes(
    faces: &[Face],
    is_hole: &dyn Fn(usize) -> bool,
    explained: &BTreeSet<usize>,
    repeats: &[Repeat],
    span: &dyn Fn(usize, Vec3) -> Option<(f64, f64)>,
    middle: Vec3,
    tolerance: f64,
) -> Vec<Hole> {
    let hole = |k: usize| !explained.contains(&k) && is_hole(k);
    let mut repeated: BTreeMap<usize, (usize, Layout)> = BTreeMap::new();
    let mut rest = BTreeSet::new();
    for repeat in repeats.iter().filter(|r| r.kind == Kind::Cylinder && r.members.iter().all(|&k| hole(k))) {
        if repeat.members.iter().any(|k| repeated.contains_key(k) || rest.contains(k)) || matches!(repeat.layout, Layout::Grid { .. }) {
            continue;
        }
        repeated.insert(repeat.members[0], (repeat.places, repeat.layout));
        rest.extend(repeat.members[1..].iter().copied());
    }
    // One hole read twice (noise broke its wall into two cylinders, a little apart in radius and
    // tilt: a flange's bolt hole at 0.3 mm of noise, cut twice and left a crescent): the larger is
    // the hole.
    let same_hole = |a: usize, b: usize| {
        let (Shape::Cylinder { point: p, axis: d, radius: r }, Shape::Cylinder { point: q, axis: e, radius: t }) = (faces[a].shape, faces[b].shape)
        else {
            return false;
        };
        let (d, e) = (unit(d), unit(e));
        let off = |from: Vec3, to: Vec3, along: Vec3| {
            let v = to - from;
            (v - along * v.dot(along)).len()
        };
        d.dot(e).abs() >= SAME_HOLE_DIRECTION && (r - t).abs() <= SAME_HOLE_RADIUS * r.max(t) && off(p, q, d).max(off(q, p, e)) <= 0.5 * r.min(t)
    };
    let twice: BTreeSet<usize> = (0..faces.len())
        .filter(|&k| hole(k) && !rest.contains(&k))
        .filter(|&k| {
            (0..faces.len()).any(|j| {
                j != k
                    && hole(j)
                    && !rest.contains(&j)
                    && same_hole(j, k)
                    && (faces[j].area > faces[k].area || (faces[j].area == faces[k].area && j < k))
            })
        })
        .collect();
    (0..faces.len())
        .filter(|&k| hole(k) && !rest.contains(&k) && !twice.contains(&k))
        .filter_map(|k| {
            let Shape::Cylinder { point, axis, radius } = faces[k].shape else { return None };
            let axis = axis.normalized()?;
            let (least, most) = span(k, axis)?;
            let at = |t: f64| point + axis * (t - point.dot(axis));
            let (a, b) = (at(least), at(most));
            let (mouth, bottom) = if a.dist(middle) >= b.dist(middle) { (a, b) } else { (b, a) };
            let bottom = flat_bottom(faces, k, bottom, axis, radius, tolerance).unwrap_or(bottom);
            Some(Hole { face: k, mouth, bottom, radius, repeat: repeated.get(&k).copied(), form: None })
        })
        .collect()
}

/// Two directions within 2° are one.
const SQUARE_TO_BORE: f64 = 0.9994;
/// Two holes' cylinders this alike are one hole read twice ([`holes`]): directions within 5°,
/// radii within 15 %, and each axis within half the radius of the other.
const SAME_HOLE_DIRECTION: f64 = 0.9962;
const SAME_HOLE_RADIUS: f64 = 0.15;

/// Where the flat bottom of the bore `bore` (about `axis`, its wall ending at `end`) crosses the
/// axis: a plane square to the axis, its middle within half the radius of the axis, no larger
/// than a bottom is (six times the bore's own section), and within a tenth of the radius or two
/// tolerances of the wall's end. The wall's own end is the farthest of its corners, which the
/// noise of the bottom's rim carries past the bottom: a Ø 6 hole 13 deep read 13.22 at 0.1 mm of
/// noise, and its flat face read 13.00.
fn flat_bottom(faces: &[Face], bore: usize, end: Vec3, axis: Vec3, radius: f64, tolerance: f64) -> Option<Vec3> {
    let near = (0.1 * radius).max(2.0 * tolerance);
    faces
        .iter()
        .enumerate()
        .filter(|(j, face)| *j != bore && face.area > 0.0 && face.area <= 6.0 * std::f64::consts::PI * radius * radius)
        .filter_map(|(_, face)| {
            let Shape::Plane { point, normal } = face.shape else { return None };
            let normal = normal.normalized()?;
            let off = point - end;
            if normal.dot(axis).abs() < SQUARE_TO_BORE || (off - axis * off.dot(axis)).len() > 0.5 * radius {
                return None;
            }
            // Along the axis from the wall's end to the plane.
            let along = off.dot(normal) / axis.dot(normal);
            (along.abs() <= near).then_some((along, end + axis * along))
        })
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
        .map(|(_, at)| at)
}

/// The holes a Hole feature makes, as holes: where the bores of several repeat (a row or a ring
/// of counterbores alike), only the first, with the repeat.
fn formed_holes(formed: Vec<crate::hole_form::Formed>, repeats: &[Repeat]) -> Vec<Hole> {
    let bores: BTreeMap<usize, usize> = formed.iter().enumerate().map(|(i, f)| (f.bore, i)).collect();
    let mut repeated: BTreeMap<usize, (usize, Layout)> = BTreeMap::new();
    let mut rest = BTreeSet::new();
    for repeat in repeats.iter().filter(|r| r.kind == Kind::Cylinder && !matches!(r.layout, Layout::Grid { .. })) {
        let Some(first) = repeat.members.first().and_then(|k| bores.get(k)) else { continue };
        let alike = |k: &usize| {
            bores.get(k).is_some_and(|&i| {
                let (a, b) = (&formed[*first], &formed[i]);
                (a.counterbore, a.countersink, a.depth, a.tip, a.thread, a.radius)
                    == (b.counterbore, b.countersink, b.depth, b.tip, b.thread, b.radius)
            })
        };
        if repeat.members.iter().all(alike) && !repeat.members.iter().any(|k| rest.contains(k) || repeated.contains_key(k)) {
            repeated.insert(repeat.members[0], (repeat.places, repeat.layout));
            rest.extend(repeat.members[1..].iter().copied());
        }
    }
    formed
        .into_iter()
        .filter(|f| !rest.contains(&f.bore))
        .map(|f| Hole { face: f.bore, mouth: f.mouth, bottom: f.bottom, radius: f.radius, repeat: repeated.get(&f.bore).copied(), form: Some(f) })
        .collect()
}

/// A part made of walls of one thickness, open at an end (a moulded housing, a tray, a box without
/// its lid): built as its outside, then shelled.
#[derive(Clone, Debug, PartialEq)]
pub struct Shell {
    /// How thick its walls are, in mm.
    pub thickness: f64,
    /// The inner faces: each a plane behind an outer one, facing the other way, `thickness` in,
    /// or a round inside an outer round about the same axis, `thickness` smaller. Set aside, so
    /// the prisms are read off the outside alone.
    pub inner: Vec<usize>,
    /// The outer faces with an inner face behind them.
    pub outer: Vec<usize>,
    /// The faces the shell leaves open: ends of the main prism with no inner face behind them,
    /// and a point on each, on its plane inside the prism's outline.
    pub open: Vec<usize>,
    pub points: Vec<Vec3>,
}

/// The walls of one thickness the flat faces make, if they make a shell: each pair of planes
/// facing apart with material between them, no thicker than [`MOST_WALL`] of the part, one in
/// front of the other (the outer the one facing away from the part's `centre`); the thickness
/// the pairs share most by area; a shell when those pairs face [`LEAST_SHELL_SIDES`] ways or more
/// and hold [`LEAST_SHELL_SHARE`] of the flat faces' area. A plate is one pair, one way: no shell.
/// The rounds inside outer rounds (`is_hole` for material round them) that much smaller about the
/// same axis are inner too. `open` and `points` are left for the prisms to say.
fn shell_of(
    faces: &[Face],
    middles: &[Vec3],
    centre: Vec3,
    size: f64,
    sign: f64,
    skip: &BTreeSet<usize>,
    is_hole: &dyn Fn(usize) -> bool,
) -> Option<Shell> {
    let planes: Vec<(usize, Vec3, Vec3)> = (0..faces.len())
        .filter(|k| !skip.contains(k) && faces[*k].area > 0.0)
        .filter_map(|k| plane(&faces[k]).map(|(point, normal)| (k, point, unit(normal) * sign)))
        .collect();
    let flat_area: f64 = planes.iter().map(|p| faces[p.0].area).sum();
    // (thickness, outer, inner)
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, &(a, pa, na)) in planes.iter().enumerate() {
        for &(b, pb, nb) in &planes[i + 1..] {
            if na.dot(nb) > -SAME_DIRECTION {
                continue;
            }
            let t = (pa - pb).dot(na);
            if !(t > 0.0 && t <= MOST_WALL * size) {
                continue;
            }
            // One in front of the other: their middles apart across the planes by less than
            // half the smaller face's width.
            let (ma, mb) = (middles.get(a).copied().unwrap_or(pa), middles.get(b).copied().unwrap_or(pb));
            let off = mb - ma;
            let across = (off - na * off.dot(na)).len();
            if across > 0.5 * faces[a].area.min(faces[b].area).sqrt() {
                continue;
            }
            let outer_first = (ma - centre).dot(na) >= (mb - centre).dot(nb);
            pairs.push(if outer_first { (t, a, b) } else { (t, b, a) });
        }
    }
    let weight = |p: &(f64, usize, usize)| faces[p.1].area + faces[p.2].area;
    let best = pairs
        .iter()
        .map(|&(t, ..)| {
            let near: Vec<&(f64, usize, usize)> = pairs.iter().filter(|q| (q.0 - t).abs() <= SAME_WALL * t).collect();
            let area: f64 = near.iter().map(|q| weight(q)).sum();
            (area, t)
        })
        .max_by(|x, y| x.0.total_cmp(&y.0))?;
    let held: Vec<&(f64, usize, usize)> = pairs.iter().filter(|q| (q.0 - best.1).abs() <= SAME_WALL * best.1).collect();
    let thickness = held.iter().map(|q| q.0 * weight(q)).sum::<f64>() / best.0;
    let mut sides: Vec<Vec3> = Vec::new();
    for q in &held {
        let Some((_, n)) = plane(&faces[q.1]) else { continue };
        let n = unit(n);
        if !sides.iter().any(|s| s.dot(n) >= SAME_DIRECTION) {
            sides.push(n);
        }
    }
    if sides.len() < LEAST_SHELL_SIDES || best.0 < LEAST_SHELL_SHARE * flat_area {
        return None;
    }
    let mut outer: BTreeSet<usize> = held.iter().map(|q| q.1).collect();
    let mut inner: BTreeSet<usize> = held.iter().map(|q| q.2).collect();
    // The rounds inside outer rounds about the same axis, a wall thinner.
    let round = |k: usize| match faces[k].shape {
        Shape::Cylinder { point, axis, radius } => Some((point, unit(axis), radius)),
        _ => None,
    };
    for j in (0..faces.len()).filter(|&j| !skip.contains(&j) && is_hole(j)) {
        let Some((pj, aj, rj)) = round(j) else { continue };
        let outside = (0..faces.len()).filter(|&k| k != j && !skip.contains(&k) && !is_hole(k)).find(|&k| {
            round(k).is_some_and(|(pk, ak, rk)| {
                let off = pj - pk;
                aj.dot(ak).abs() >= MOST_DRAFT_COS
                    && (off - ak * off.dot(ak)).len() <= SAME_WALL * rk.max(thickness)
                    && (rk - rj - thickness).abs() <= SAME_WALL.max(0.2) * thickness
            })
        });
        if let Some(k) = outside {
            inner.insert(j);
            outer.insert(k);
        }
    }
    Some(Shell { thickness, inner: inner.into_iter().collect(), outer: outer.into_iter().collect(), open: Vec::new(), points: Vec::new() })
}

/// What Reconstruct reads off a scan's Find All.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// The shapes found, in the order of the outcome's segments (shape `k` is segment `k`). A
    /// surface Find All found in pieces is read as its largest: that face has their area together,
    /// and each other piece none.
    pub faces: Vec<Face>,
    /// Each face's surface ([`same_surfaces`]): the face that stands for it, itself unless it is a
    /// piece of a larger one.
    pub same: Vec<usize>,
    /// The share of the scan's area in shapes.
    pub in_shapes: f64,
    pub prisms: Vec<Prism>,
    /// How many more prisms the shapes seemed to make whose slice halfway along runs round no
    /// walls of theirs, so Extrude from Scan could not build them: left out of `prisms`.
    pub unread_prisms: usize,
    pub revolve: Option<Revolve>,
    /// With no turned part: the axis round shapes still share ([`round_axis`]), when they cover at
    /// least [`PARTLY_TURNED`] of the shapes (a wheel, a hub with spokes or bosses).
    pub partly_turned: Option<Revolve>,
    /// A turned part's faces repeated evenly round its axis (a wheel's spokes), left out of its
    /// profile: Revolve from Scan turns the part with the openings between them filled.
    pub spokes: Option<Spokes>,
    /// Why the turned part's profile cannot be read (a face about the axis missing, or one too
    /// many), when there is a turned part and Revolve from Scan could not build it.
    pub turned_unread: Option<String>,
    pub repeats: Vec<Repeat>,
    /// The repeats of round holes or bosses a solid can be built with as a pattern.
    pub plans: Vec<PatternPlan>,
    pub holes: Vec<Hole>,
    /// The faces that are rounds along an edge (a fillet), not features of their own.
    pub rounds: BTreeSet<usize>,
    /// The rounds along an edge no profile holds, for Fillet All from Scan: cylinders (a torus where two
    /// rounds meet is made by filleting their edges).
    pub fillets: Vec<EdgeRound>,
    /// The flat chamfers along an edge no profile holds, for Chamfer All from Scan.
    pub chamfers: Vec<EdgeChamfer>,
    /// Walls of one thickness, open at an end: the prisms are read off the outside, and Shell from Scan
    /// hollows the body they make.
    pub shell: Option<Shell>,
    /// The part's size, the diagonal of its box.
    pub size: f64,
    /// Prisms alike (a rib, a boss, a tab: the same depth along the same direction, as many walls
    /// of about the same area) evenly along a line or round a circle: each repeat's `members` are
    /// indices into `prisms`, the first the one to extrude, the rest made by patterning it.
    pub prism_repeats: Vec<Repeat>,
    /// A coil spring the tori make, for Coil from Scan.
    pub coil: Option<crate::coil::Coil>,
    /// A screw thread on a shank or in a bore (its flanks, tori and freeform pieces, swept by one
    /// helical motion), for Thread from Scan.
    pub thread: Option<crate::coil::Thread>,
    /// A bar bent along a flat path (cylinders and the tori of its bends), for Pipe from Scan.
    pub pipe: Option<crate::pipe::Pipe>,
    /// With no pipe, coil or turned part read: round tubes bent through space (a manifold's
    /// runners), longest first, for Tubes from Scan.
    pub tubes: Vec<crate::tubes::Tube>,
    /// With no prism, turned part, pipe or coil read: the part as sections lofted, for Loft from Scan.
    pub loft: Option<crate::loft::Loft>,
}

/// The least share of the shapes' area tubes hold for the part to be read as tubes.
const TUBES_SHARE: f64 = 0.15;

/// The sign that turns the scan's winding out of its material: the sign of the volume its
/// triangles bound (most scans are wound outward, even with gaps).
pub fn outward(scan: &Scan) -> f64 {
    let volume: f64 = (0..scan.triangle_count()).filter_map(|t| scan.corners(t)).map(|[a, b, c]| a.dot(b.cross(c))).sum();
    if volume < 0.0 { -1.0 } else { 1.0 }
}

/// Whether the cylinder of `segment` is a hole (material round it), as its triangles face: out of
/// the material, as wound times `outward`, toward its axis.
pub fn is_round_hole(scan: &Scan, segment: &Segment, outward: f64) -> bool {
    let Some(Shape::Cylinder { point, axis, .. }) = segment.shape else { return false };
    let Some(axis) = axis.normalized() else { return false };
    let facing: f64 = segment
        .triangles
        .iter()
        .filter_map(|&t| scan.corners(t))
        .map(|[a, b, c]| {
            let middle = (a + b + c) / 3.0 - point;
            (b - a).cross(c - a).dot(middle - axis * middle.dot(axis))
        })
        .sum();
    facing * outward < 0.0
}

/// Whether the cylinder of `segment` is a hole Cut Hole from Scan should drill: material round it
/// ([`is_round_hole`]) at least half way round its axis. A narrower hollow strip is the round in an
/// inside corner or the side of a groove, which a cut through the part would ruin it with.
pub fn is_hole_to_cut(scan: &Scan, segment: &Segment, outward: f64) -> bool {
    is_round_hole(scan, segment, outward) && arc_covered(scan, segment) >= PI
}

/// How far round its axis a round segment's triangles reach, in radians (`TAU` all the way).
fn arc_covered(scan: &Scan, segment: &Segment) -> f64 {
    let Some((point, axis)) = segment.shape.and_then(|s| s.axis()) else { return TAU };
    let Some(axis) = axis.normalized() else { return TAU };
    let (u, v) = in_plane(axis);
    let mut angles: Vec<f64> = segment
        .triangles
        .iter()
        .filter_map(|&t| scan.corners(t))
        .map(|[a, b, c]| (a + b + c) / 3.0 - point)
        .map(|d| d.dot(v).det_atan2(d.dot(u)))
        .collect();
    if angles.len() < 2 {
        return 0.0;
    }
    angles.sort_by(f64::total_cmp);
    let mut gap = angles[0] + TAU - angles[angles.len() - 1];
    for pair in angles.windows(2) {
        gap = gap.max(pair[1] - pair[0]);
    }
    TAU - gap
}

/// Whether a round segment is the round of an edge: a torus, or a cylinder narrow beside the part
/// that covers less than half a turn.
fn is_edge_round(scan: &Scan, segment: &Segment, size: f64) -> bool {
    match segment.shape {
        Some(Shape::Torus { .. }) => true,
        Some(Shape::Cylinder { radius, .. }) => radius < 0.1 * size && arc_covered(scan, segment) < PI,
        _ => false,
    }
}

/// A prism on a turned part whose walls are this much (by area) the turned faces reads the turned
/// body again.
const TURNED_AGAIN: f64 = 0.5;

/// How near the end of a hole's wall its floor lies, as a share of the wall's length.
const FLOOR_AT_END: f64 = 0.1;

/// Whether `floor` is the floor of the round hole `hole`: a plane square to its axis, its middle
/// on the axis, no bigger than half as much again as the hole's end.
fn is_floor_of(hole: &Face, floor: &Face) -> bool {
    let (Shape::Cylinder { point, axis, radius }, Shape::Plane { point: middle, normal }) = (hole.shape, floor.shape) else { return false };
    let axis = unit(axis);
    let v = middle - point;
    unit(normal).dot(axis).abs() >= SAME_DIRECTION
        && (v - axis * v.dot(axis)).len() <= SAME_AXIS * radius.max(1.0) * 4.0
        && floor.area <= 1.5 * PI * radius * radius
}

/// How far segment `segment` runs along `direction`, least and most.
pub fn span(scan: &Scan, segment: &Segment, direction: Vec3) -> Option<(f64, f64)> {
    segment
        .triangles
        .iter()
        .filter_map(|&t| scan.corners(t))
        .flatten()
        .map(|p| p.dot(direction))
        .fold(None, |range: Option<(f64, f64)>, d| Some(range.map_or((d, d), |(least, most)| (least.min(d), most.max(d)))))
}

/// Planes facing this nearly the same way, or cylinders whose axes lie this nearly along each
/// other (a cosine, about 3°: a narrow strip of a round holds its axis no better), may be one
/// surface.
const SAME_SURFACE: f64 = 0.9986;
/// How many of a shape's triangles [`same_surfaces`] fits and measures, at most.
const SURFACE_SAMPLES: usize = 240;

/// One surface as [`same_surfaces`] gathers it: the face that stands for it, every `step`th
/// triangle of each of its pieces (so each piece weighs as much as it covers), and the shape
/// fitted to them.
struct Surface {
    face: usize,
    step: usize,
    sample: Vec<usize>,
    shape: Shape,
}

/// `fitted` turned to face as `was` does: a plane fitted afresh faces either way, and which way a
/// face faces is which side its material is on.
fn facing_as(fitted: Shape, was: &Shape) -> Shape {
    match (fitted, *was) {
        (Shape::Plane { point, normal }, Shape::Plane { normal: before, .. }) if normal.dot(before) < 0.0 => Shape::Plane { point, normal: -normal },
        (Shape::Cylinder { point, axis, radius }, Shape::Cylinder { axis: before, .. }) if axis.dot(before) < 0.0 => {
            Shape::Cylinder { point, axis: -axis, radius }
        }
        _ => fitted,
    }
}

/// The shapes Find All found in pieces of one surface (a parting line or a crease of noise across
/// a face, a round cut in two along its length): each shape's surface, as an index into `shaped`
/// (its largest piece, else the shape itself), and for each surface in pieces the shape fitted to
/// them all. A piece joins a larger surface of its kind (a plane facing the same way, a cylinder
/// about nearly the same axis with nearly the same radius) when one shape fitted to both lies
/// within the scan's `tolerance` of each (as a root mean square). Each piece is measured against
/// the surface gathered so far, never one piece against another, so a gently curved face Find
/// All read as several planes is not run together into one.
pub fn same_surfaces(scan: &Scan, shaped: &[&Segment], tolerance: f64) -> (Vec<usize>, BTreeMap<usize, Shape>) {
    let n = shaped.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| shaped[b].area.total_cmp(&shaped[a].area).then(a.cmp(&b)));
    let corners = |triangles: &[usize]| -> Vec<Vec3> { triangles.iter().filter_map(|&t| scan.corners(t)).flatten().collect() };
    let within = |shape: &Shape, points: &[Vec3]| {
        !points.is_empty() && (points.iter().map(|&p| shape.distance(p).det_powi(2)).sum::<f64>() / points.len() as f64).sqrt() <= tolerance
    };
    let mut same: Vec<usize> = (0..n).collect();
    let mut surfaces: Vec<Surface> = Vec::new();
    for &k in &order {
        let Some(shape) = shaped[k].shape else { continue };
        let step = (shaped[k].triangles.len() / SURFACE_SAMPLES).max(1);
        let sample: Vec<usize> = shaped[k].triangles.iter().step_by(step).copied().collect();
        let points = corners(&sample);
        let Some(middle) = (!points.is_empty()).then(|| points.iter().fold(Vec3::ZERO, |s, p| s + *p) / points.len() as f64) else { continue };
        // Of a kind with the surface, and near enough that fitting both is worth it: a plane's
        // middle on the surface, a cylinder's axis along the surface's.
        let kin = |surface: &Surface| match (surface.shape, shape) {
            (Shape::Plane { normal: m, .. }, Shape::Plane { normal: n, .. }) => {
                unit(m).dot(unit(n)) >= SAME_SURFACE && surface.shape.distance(middle).abs() <= 4.0 * tolerance
            }
            (Shape::Cylinder { point: p, axis: a, radius: r }, Shape::Cylinder { point: q, axis: b, radius: s }) => {
                let (a, v) = (unit(a), q - p);
                let off = (v - a * v.dot(a)).len();
                let reach = 4.0 * tolerance + 0.05 * r.max(s);
                a.dot(unit(b)).abs() >= SAME_SURFACE && (r - s).abs() <= reach && off <= reach
            }
            _ => false,
        };
        let joined = surfaces.iter_mut().filter(|s| kin(s)).find_map(|surface| {
            let weighed: Vec<usize> = shaped[k].triangles.iter().step_by(surface.step).copied().collect();
            let both: Vec<usize> = surface.sample.iter().chain(&weighed).copied().collect();
            let fitted = facing_as(crate::fit::refined(scan, &both, &surface.shape, 4 * SURFACE_SAMPLES)?, &surface.shape);
            (fitted.kind() == shape.kind() && within(&fitted, &corners(&surface.sample)) && within(&fitted, &points)).then(|| {
                surface.sample = both;
                surface.shape = fitted;
                surface.face
            })
        });
        match joined {
            Some(face) => same[k] = face,
            None => surfaces.push(Surface { face: k, step, sample, shape }),
        }
    }
    let fitted =
        surfaces.into_iter().filter(|s| same.iter().enumerate().any(|(k, &f)| f == s.face && k != s.face)).map(|s| (s.face, s.shape)).collect();
    (same, fitted)
}

/// The fewest triangles a selection [`read_region`] reads, and the fewest of a shape's (and the
/// least share of the selection's area) for the shape to be read in it: a shape the selection
/// only grazes is left out, its triangles freeform.
const REGION_LEAST: usize = 50;
const REGION_SHAPE_LEAST: usize = 12;
const REGION_SHAPE_SHARE: f64 = 0.005;

/// What Reconstruct reads off part of a scan ([`read_region`]): the part's triangles, a smaller
/// scan on the same points; the shapes Find All found there, as an outcome of that smaller scan;
/// and what they say.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub triangles: Vec<[u32; 3]>,
    pub outcome: Outcome,
    pub reading: Reading,
}

impl Region {
    /// The part as a scan, on `scan`'s points.
    pub fn scan<'a>(&'a self, scan: &Scan<'a>) -> Scan<'a> {
        Scan::new(scan.positions, &self.triangles)
    }
}

/// What the shapes of `outcome` (Find All on the whole of `scan`) say about the triangles
/// `selected` (one flag a triangle): a turned boss, a prism, a hole of a part too busy to read
/// whole, read alone, to build as a feature of its own. The selected triangles are a smaller scan
/// on the same points; each shape keeps its triangles there (one the selection only grazes is
/// left freeform); which way is out of the material is the whole scan's, as an open patch's own
/// winding cannot tell; sizes are the whole part's. `None` for a selection of fewer than 50
/// triangles.
pub fn read_region(scan: &Scan, outcome: &Outcome, selected: &[bool]) -> Option<Region> {
    region_as(scan, outcome, selected, false)
}

/// [`read_region`], the selection read as the plug that would fill it: a pocket's floor and walls
/// face into its empty space, out of the material round it, so turned over they are the outside of
/// the prism that fills the pocket, to cut from the body. Its triangles are turned over (a slice's
/// material side is its triangles' winding) and so are its planes (Find All faces each one out of
/// the material, and Reconstruct reads a prism's ends by which way they face); the sign that turns
/// the winding out of the material stays the whole scan's, as the triangles carry the turn.
pub fn read_region_inside(scan: &Scan, outcome: &Outcome, selected: &[bool]) -> Option<Region> {
    region_as(scan, outcome, selected, true)
}

fn region_as(scan: &Scan, outcome: &Outcome, selected: &[bool], plug: bool) -> Option<Region> {
    let mut index = vec![u32::MAX; scan.triangle_count()];
    let mut triangles = Vec::new();
    for (t, slot) in index.iter_mut().enumerate() {
        if selected.get(t).copied().unwrap_or(false) && scan.corners(t).is_some() {
            *slot = triangles.len() as u32;
            let [a, b, c] = scan.triangles[t];
            triangles.push(if plug { [a, c, b] } else { [a, b, c] });
        }
    }
    if triangles.len() < REGION_LEAST {
        return None;
    }
    let part = Scan::new(scan.positions, &triangles);
    let area_of = |t: usize| part.corners(t).map_or(0.0, |[a, b, c]| (b - a).cross(c - a).len() / 2.0);
    let total: f64 = (0..triangles.len()).map(area_of).sum();
    let (mut shaped, mut freeform) = (Vec::new(), Vec::new());
    for segment in &outcome.segments {
        let inside: Vec<usize> =
            segment.triangles.iter().filter_map(|&t| index.get(t).copied()).filter(|&i| i != u32::MAX).map(|i| i as usize).collect();
        if inside.is_empty() {
            continue;
        }
        let area: f64 = inside.iter().map(|&t| area_of(t)).sum();
        let shape = match segment.shape {
            Some(Shape::Plane { point, normal }) if plug => Some(Shape::Plane { point, normal: -normal }),
            shape => shape,
        };
        let kept = Segment { triangles: inside, shape, area, rms: segment.rms };
        match segment.shape {
            Some(_) if kept.triangles.len() >= REGION_SHAPE_LEAST && area >= REGION_SHAPE_SHARE * total => shaped.push(kept),
            _ => freeform.push(Segment { shape: None, rms: 0.0, ..kept }),
        }
    }
    let in_shapes = shaped.iter().map(|s| s.area).sum::<f64>() / total.max(1e-300);
    shaped.extend(freeform);
    let outcome = Outcome { segments: shaped, noise: outcome.noise, tolerance: outcome.tolerance, in_shapes, cancelled: outcome.cancelled };
    let reading = read_signed(&part, &outcome, outward(scan));
    Some(Region { triangles, outcome, reading })
}

/// What the shapes of `outcome` (Find All on `scan`) say.
/// Find All's `outcome` with the round holes through a turned or partly turned part along its
/// axis added as shapes where it read none. Seen along the axis ([`crate::wheel::holes_seen`]),
/// each is read off cuts square to its wall ([`crate::fit::hole_by_sections`]) and its wall grown
/// over that cylinder; one along the axis within [`SEEN_HOLE_LEAN`], about the size seen and where
/// it was seen, is kept. Find All sizes its least area and its reach by the part, so on a scan of a
/// 500 mm wheel none of the six Ø 18.5 stud holes was read and Reconstruct cut none (2026-11-30).
/// Unchanged for a part with no axis or no hole seen along it. With it, what the outcome reads
/// ([`read`]) when no hole was added, so a caller need not read it again (1.1 s on a 2.5 M
/// triangle wheel).
pub fn with_holes_seen(scan: &Scan, mut outcome: Outcome) -> (Outcome, Option<Reading>) {
    if outcome.cancelled {
        return (outcome, None);
    }
    let reading = {
        let _span = solidcraft_profile::span("scan", "holes along the axis: shapes read");
        read(scan, &outcome)
    };
    let Some(axis) = reading.revolve.as_ref().or(reading.partly_turned.as_ref()).map(|r| r.axis) else { return (outcome, Some(reading)) };
    let Some(along) = axis.direction.normalized() else { return (outcome, Some(reading)) };
    let seen = {
        let _span = solidcraft_profile::span("scan", "holes along the axis: seen");
        crate::wheel::holes_seen(scan, &axis)
    };
    if seen.is_empty() {
        return (outcome, Some(reading));
    }
    // The scan's points welded once for every hole's cuts: welded for each cut, the six stud
    // holes of a 2.5 M triangle wheel took 6 s, a second each (2026-11-30).
    let weld = crate::welded(scan.positions);
    let tolerance = outcome.tolerance;
    // How far `p` is from the line through `point` along `direction`. A hole seen is a line along
    // the part's axis through its middle, which lies on the plane through the axis's own point (on
    // a wheel, a metre off): a fitted hole is measured from that line at its own point, as a tilt
    // of a degree over that metre would put it 17 mm off.
    let off_line = |p: Vec3, point: Vec3, direction: Vec3| {
        let v = p - point;
        (v - direction * v.dot(direction)).len()
    };
    // A hole Find All read already: a cylinder along the axis about its size, through where it was
    // seen (not the rim or the hub, about the axis itself, which every hole lies within).
    let read_already = |hole: &crate::wheel::SeenHole, segments: &[Segment]| {
        segments.iter().any(|g| match g.shape {
            Some(Shape::Cylinder { point, axis: d, radius }) => d.normalized().is_some_and(|d| {
                d.dot(along).abs() >= SEEN_HOLE_LEAN.det_cos()
                    && (radius - hole.radius).abs() <= SEEN_HOLE_SIZE * radius.max(hole.radius)
                    && off_line(point, hole.middle, along) <= 0.5 * hole.radius
            }),
            _ => false,
        })
    };
    // The walls of the holes added so far. A wall's triangles are taken from whatever region Find
    // All put them in: a clean scan's small hole is no shape of its own, but its triangles are
    // still given to the nearest one (every triangle of a CAD mesh is in a shape).
    let mut taken = vec![false; scan.triangle_count()];
    let neighbours = crate::base::edge_neighbours(scan);
    // Each hole's wall point and its fit, the holes at once (a second each on a 2.5 M triangle
    // wheel, one after another 6 s); then, in order, the ones kept and their walls grown, which
    // take triangles from each other.
    let candidates: Vec<&crate::wheel::SeenHole> = seen.iter().filter(|hole| !read_already(hole, &outcome.segments)).collect();
    let _span_fits = solidcraft_profile::span("scan", "holes along the axis: fitted").arg("holes", candidates.len());
    let fits = crate::par::map(candidates.len(), |k| {
        let hole = candidates[k];
        let at = crate::wheel::wall_point(scan, hole, along)?;
        crate::fit::hole_by_sections_welded(scan, &weld, at, tolerance).ok()
    });
    let mut added: Vec<Segment> = Vec::new();
    for (hole, band) in candidates.into_iter().zip(fits) {
        if read_already(hole, &added) {
            continue;
        }
        let Some(band) = band else { continue };
        let Shape::Cylinder { point, axis: d, radius } = band.shape else { continue };
        let Some(d) = d.normalized() else { continue };
        if d.dot(along).abs() < SEEN_HOLE_LEAN.det_cos()
            || (radius - hole.radius).abs() > SEEN_HOLE_SIZE * radius.max(hole.radius)
            || off_line(point, hole.middle, along) > 0.5 * radius
        {
            continue;
        }
        let Some(wall) = crate::fit::hole_wall(scan, &neighbours, &band, tolerance, &taken) else { continue };
        for &t in &wall.triangles {
            taken[t] = true;
        }
        added.push(Segment { triangles: wall.triangles, shape: Some(wall.shape), area: wall.area, rms: wall.rms });
    }
    if added.is_empty() {
        return (outcome, Some(reading));
    }
    // The walls taken out of the regions they lay in, those left empty dropped; the shapes first
    // and largest first, the freeform regions after, as Find All lists them. What was freeform
    // and is now a wall adds to the share in shapes.
    let area_of =
        |triangles: &[usize]| -> f64 { triangles.iter().filter_map(|&t| scan.corners(t)).map(|[a, b, c]| 0.5 * (b - a).cross(c - a).len()).sum() };
    let mut from_free = 0.0;
    for g in &mut outcome.segments {
        let before = g.area;
        let count = g.triangles.len();
        g.triangles.retain(|&t| !taken[t]);
        if g.triangles.len() != count {
            g.area = area_of(&g.triangles);
            if g.shape.is_none() {
                from_free += before - g.area;
            }
        }
    }
    let (mut shapes, mut free): (Vec<Segment>, Vec<Segment>) =
        std::mem::take(&mut outcome.segments).into_iter().filter(|g| !g.triangles.is_empty()).partition(|g| g.shape.is_some());
    let whole = area_of(&(0..scan.triangle_count()).collect::<Vec<_>>());
    if whole > 0.0 {
        outcome.in_shapes = (outcome.in_shapes + from_free / whole).min(1.0);
    }
    shapes.extend(added);
    shapes.sort_by(|a, b| b.area.total_cmp(&a.area));
    free.sort_by(|a, b| b.area.total_cmp(&a.area));
    shapes.extend(free);
    outcome.segments = shapes;
    (outcome, None)
}

/// A hole seen along a part's axis is kept when it was read along the axis within this (5°) ...
const SEEN_HOLE_LEAN: f64 = 5.0 * PI / 180.0;
/// ... about the size seen, within this share (the look reads small by a cell), and through where
/// it was seen, within half its radius.
const SEEN_HOLE_SIZE: f64 = 0.3;

pub fn read(scan: &Scan, outcome: &Outcome) -> Reading {
    read_signed(scan, outcome, outward(scan))
}

/// [`read`], out of the material being the way the scan's winding times `sign` faces.
fn read_signed(scan: &Scan, outcome: &Outcome, sign: f64) -> Reading {
    let shaped: Vec<&Segment> = outcome.segments.iter().take_while(|s| s.shape.is_some()).collect();
    let (same, fitted) = same_surfaces(scan, &shaped, outcome.tolerance);
    let piece = |k: usize| same.get(k).is_some_and(|&s| s != k);
    let pieces: BTreeSet<usize> = (0..shaped.len()).filter(|&k| piece(k)).collect();
    // A surface in pieces is read whole: the shape fitted to them all, its area theirs together,
    // a piece's none.
    let mut faces: Vec<Face> = shaped.iter().filter_map(|s| s.shape.map(|shape| Face { shape, area: s.area })).collect();
    for (&k, &shape) in &fitted {
        faces[k].shape = shape;
    }
    for &k in &pieces {
        faces[same[k]].area += faces[k].area;
        faces[k].area = 0.0;
    }
    let size = scan.extent();
    let span_of = |k: usize, d: Vec3| {
        (0..shaped.len()).filter(|&j| same[j] == k).filter_map(|j| span(scan, shaped[j], d)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    };
    // Whether face `k`'s low and high ends along `d` lie along the edge of the scan: a quarter or
    // more of its triangles within two of the scan's edges of the end have an edge no triangle is
    // across, or a neighbour that has (Find All may leave the last row before a missed patch out
    // of the face): the scanner missed what lies beyond. A face that ends at another face, found
    // or not, has no such edge there.
    let neighbours = std::cell::OnceCell::new();
    let edge = std::cell::OnceCell::new();
    let open_of = |k: usize, d: Vec3| -> (bool, bool) {
        let Some((least, most)) = span_of(k, d) else { return (false, false) };
        let neighbours = neighbours.get_or_init(|| crate::base::edge_neighbours(scan));
        let band = 2.0 * *edge.get_or_init(|| crate::remesh::typical_edge(scan));
        let (mut low, mut high) = ((0usize, 0usize), (0usize, 0usize));
        for j in (0..shaped.len()).filter(|&j| same[j] == k) {
            for &t in &shaped[j].triangles {
                let Some(corners) = scan.corners(t) else { continue };
                let along = corners.map(|p| p.dot(d));
                let (lo, hi) = (along.iter().copied().fold(f64::INFINITY, f64::min), along.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                let (at_low, at_high) = (lo <= least + band, hi >= most - band);
                if !(at_low || at_high) {
                    continue;
                }
                let open = |t: usize| neighbours.of(scan, t).count() < 3;
                let on_edge = open(t) || neighbours.of(scan, t).any(open);
                if at_low {
                    low = (low.0 + usize::from(on_edge), low.1 + 1);
                }
                if at_high {
                    high = (high.0 + usize::from(on_edge), high.1 + 1);
                }
            }
        }
        let open = |(edge, all): (usize, usize)| all > 0 && 4 * edge >= all;
        (open(low), open(high))
    };
    // A round surface in pieces, its triangles together, for how far round it goes.
    let whole = |k: usize| -> std::borrow::Cow<'_, Segment> {
        if pieces.iter().any(|&j| same[j] == k) {
            let mut joined = shaped[k].clone();
            for &j in pieces.iter().filter(|&&j| same[j] == k) {
                joined.triangles.extend_from_slice(&shaped[j].triangles);
                joined.area += shaped[j].area;
            }
            std::borrow::Cow::Owned(joined)
        } else {
            std::borrow::Cow::Borrowed(shaped[k])
        }
    };
    // Read once: the floors below ask of every pair of faces.
    let holes_at: Vec<bool> = (0..shaped.len()).map(|k| !piece(k) && is_hole_to_cut(scan, &whole(k), sign)).collect();
    let hole = |k: usize| holes_at.get(k).copied().unwrap_or(false);
    // A hole's floor is the hole's: a flat face on its axis, square to it, about as big as its end.
    // It closes the hole's end and faces into it: it lies at the low end of the hole's wall along
    // the way it faces (out of the material), the wall running on from it toward the mouth. A face
    // across the middle of a through bore, or at its open end facing away, or anywhere else on its
    // axis, is not its floor (a gear's web and end faces, all on its bore's axis: taken for floors,
    // they were left out and no prism along the gear's axis was read, CADENA's gears; a turned
    // part's bottom faces, T-LESS 13).
    let faces_into = |k: usize, j: usize| {
        let Some((point, normal)) = plane(&faces[j]) else { return false };
        let out = normal * sign;
        let level = point.dot(out);
        span_of(k, out).is_some_and(|(low, high)| (level - low).abs() <= FLOOR_AT_END * (high - low).max(outcome.tolerance) && high > level)
    };
    let floors: BTreeSet<usize> =
        (0..faces.len()).filter(|&j| (0..faces.len()).any(|k| hole(k) && is_floor_of(&faces[k], &faces[j]) && faces_into(k, j))).collect();
    let corners_of = |k: usize| -> Vec<Vec3> { whole(k).triangles.iter().filter_map(|&t| scan.corners(t)).flatten().collect() };
    // From the tori Find All fitted to the wire; else, where it fitted none, from the scan's
    // normals alone.
    let coil = crate::coil::read(&faces, &corners_of, outcome.tolerance).or_else(|| crate::coil::read_by_motion(scan, &faces, outcome.tolerance));
    // A thread's flanks: Find All reads each turn of a flank as a torus on a scan, a sphere on a
    // CAD mesh's facets, a cone, or leaves it freeform; whatever is not on the helix the reading
    // fits away.
    let thread = if coil.is_some() {
        None
    } else {
        let flanks: Vec<(usize, Vec<usize>)> = (0..faces.len())
            .filter(|&k| !piece(k) && matches!(faces[k].shape, Shape::Torus { .. } | Shape::Sphere { .. } | Shape::Cone { .. }))
            .map(|k| (k, whole(k).triangles.clone()))
            .chain(outcome.segments.iter().skip(shaped.len()).filter(|s| s.shape.is_none()).map(|s| (usize::MAX, s.triangles.clone())))
            .collect();
        let mut thread = crate::coil::read_thread(scan, &faces, &flanks, sign, outcome.tolerance);
        if let Some(t) = thread.as_mut() {
            t.faces.remove(&usize::MAX);
        }
        thread
    };
    let mut revolve = revolve(&faces, size);
    // A wheel: round about an axis, the rest repeated evenly round it.
    let mut spokes = None;
    if revolve.is_none()
        && let Some(round) = round_axis(&faces, size).filter(|r| {
            let total: f64 = faces.iter().map(|f| f.area).sum();
            let turning: f64 = r.members.iter().filter(|&&k| !matches!(faces[k].shape, Shape::Plane { .. })).map(|&k| faces[k].area).sum();
            r.share >= SPOKED_TURNED && turning >= SPOKED_ROUND * total
        })
        && let Some(found) = {
            // A thread's flanks repeat along its helix, not round the axis: four turns of an M10's
            // flanks, read as alike faces evenly round it, made a threaded rod a wheel of five
            // spokes, and Revolve from Scan turned its teeth into rings.
            let mut not_spokes = round.members.clone();
            not_spokes.extend(thread.iter().flat_map(|t| t.faces.iter().copied()));
            spokes_about(&faces, &round.axis, &not_spokes).filter(|sp| round.share + sp.share >= MOSTLY_TURNED)
        }
    {
        revolve = Some(round);
        spokes = Some(found);
    }
    // The axis held to the scan under the round faces about it: the shapes' own axes give it only
    // as well as each was fitted (a car rim's stood 0.065° off, its far lip 0.23 mm off centre).
    if let Some(r) = &mut revolve {
        let round: Vec<usize> = r
            .members
            .iter()
            .filter(|&&k| faces.get(k).is_some_and(|f| !matches!(f.shape, Shape::Plane { .. } | Shape::Sphere { .. })))
            .flat_map(|&k| whole(k).triangles.clone())
            .collect();
        r.axis = axis_on_scan(scan, &r.axis, &round);
        // And to the part's own outer skin, where that leaves the skin rounder: the faces Find
        // All fits cover what it could fit, and on a car rim as scanned the axis they gave still
        // stood 0.71 mm and 0.44° off the one its barrel's circles give, 63 % of the barrel's
        // skin within 0.2 mm of round about it where 98 % is about the skin's own (2026-12-07).
        r.axis = axis_on_skin(scan, &r.axis, outcome.tolerance);
        // And turned square to its flat rings, which fix its direction far more sharply than the
        // skin can ([`axis_on_rings`]).
        r.axis = axis_on_rings(scan, &r.axis, outcome.tolerance);
    }
    // A wheel whose barrel and hub hold most of the shapes reads as turned all through, and its
    // spokes (freeform, no faces Find All reads) were never looked for: Revolve from Scan filled its
    // windows (a car wheel, 2026-11-30: 11 % of it within 0.2 mm). Seen along the axis, the
    // windows show where the spokes are, halfway between them.
    if spokes.is_none()
        && let Some(r) = &revolve
        && let Some(seen) = crate::wheel::spokes_seen(scan, &r.axis)
    {
        spokes = Some(Spokes { count: seen.count, faces: Vec::new(), angles: crate::profile::between_spokes(&seen.windows), share: 0.0 });
    }
    let partly_turned = if revolve.is_none() { round_axis(&faces, size).filter(|r| r.share >= PARTLY_TURNED) } else { None };
    // Holes as a Hole feature makes them (a counterbore, a countersink, a blind hole's point, a
    // tap drill): Hole from Scan drills each whole, so none of their faces is a prism's wall or end, whose
    // levels would cut the prism into slabs at a counterbore's step or a blind hole's end.
    let formed = crate::hole_form::read(&faces, &hole, &span_of, crate::surface_centre(scan).unwrap_or(Vec3::ZERO), outcome.tolerance, size, &pieces);
    let in_formed: BTreeSet<usize> = formed.iter().flat_map(|f| f.faces.iter().copied()).collect();
    let ignored: BTreeSet<usize> = floors.union(&pieces).chain(&in_formed).copied().collect();
    // The rounds along edges, read before the prisms, which they do not choose.
    let rounds: BTreeSet<usize> = (0..shaped.len()).filter(|&k| !piece(k) && is_edge_round(scan, &whole(k), size)).collect();
    // The chamfers along edges, read with the rounds: walls that explain nothing, so a block with
    // chamfered top edges is extruded upright and chamfered, not extruded on its side because its
    // side profile holds two of the chamfers.
    let middles: Vec<Vec3> = (0..shaped.len()).map(|k| middle_of(scan, &whole(k))).collect();
    let chamfer_skip: BTreeSet<usize> = ignored.union(&rounds).copied().chain((0..shaped.len()).filter(|&k| hole(k))).collect();
    let chamfered = chamfers(&faces, &middles, size, &chamfer_skip);
    let unscored: BTreeSet<usize> = rounds.iter().copied().chain(chamfered.iter().map(|c| c.face)).collect();
    // Walls of one thickness: the prisms are read off the outside, the inner faces set aside, while
    // that leaves the main prism an end with no inner face behind it for the shell to open.
    let centre = crate::surface_centre(scan).unwrap_or(Vec3::ZERO);
    let walled = if revolve.is_none() {
        // Material round a round, however far round it goes: an inside corner is a quarter turn.
        let hollow: Vec<bool> = (0..shaped.len()).map(|k| !piece(k) && is_round_hole(scan, &whole(k), sign)).collect();
        shell_of(&faces, &middles, centre, size, sign, &ignored, &|k| hollow.get(k).copied().unwrap_or(false))
    } else {
        None
    };
    // Only a prism Extrude from Scan can build: not the steps of a turned part read twice over (walls all
    // about the turning axis, or about it with holes through them, which Cut Hole from Scan makes: extruded
    // too, such a slab lies on the turned body's own faces, which the kernel's boolean refuses or
    // leaves broken for the cuts after it, T-LESS part 4); not a hole (sides all holes, cut and
    // not extruded); and one whose slice halfway along runs round its walls (walls that bound
    // nothing, a round's sliver of cylinder alone, two faces side by side, are no prism). The
    // prisms kept, and how many were read.
    let weld = std::cell::OnceCell::new();
    let usable = |mut list: Vec<Prism>| -> (Vec<Prism>, usize) {
        if let Some(revolve) = &revolve {
            list.retain(|p| !p.walls.iter().all(|&w| revolve.members.contains(&w) || hole(w)));
        }
        list.retain(|p| !p.walls.iter().all(|&w| hole(w)));
        let read = list.len();
        if !list.is_empty() {
            let weld = weld.get_or_init(|| crate::welded(scan.positions));
            list.retain(|p| crate::profile::prism_profile_from(scan, weld, outcome, &faces, &same, size, p).is_ok());
        }
        (list, read)
    };
    let explains = |list: &[Prism]| -> f64 {
        let held: BTreeSet<usize> = list.iter().flat_map(|p| p.walls.iter().chain(&p.ends)).copied().collect();
        held.iter().map(|&k| faces[k].area).sum()
    };
    let mut shell = None;
    let mut chosen: Option<(Vec<Prism>, usize)> = None;
    if let Some(mut walls) = walled {
        let outside: BTreeSet<usize> = ignored.iter().chain(&walls.inner).copied().collect();
        let read = extrusions(&faces, &span_of, &open_of, size, &outside, &unscored, sign, true);
        // A shell's outside is all walls with an inner face behind them (its rounds aside); a
        // bent sheet (a bracket) pairs its faces too, but its edges have nothing behind them.
        let closed_round = |p: &Prism| p.walls.iter().all(|&w| plane(&faces[w]).is_none() || walls.outer.contains(&w));
        if let Some(main) = read.first().filter(|p| closed_round(p)) {
            let mut ends = main.ends.to_vec();
            ends.dedup();
            walls.open = ends.into_iter().filter(|e| !walls.outer.contains(e)).collect();
            walls.points = walls
                .open
                .iter()
                .filter_map(|&e| {
                    let (point, normal) = plane(&faces[e])?;
                    let n = unit(normal);
                    let m = main.middle();
                    Some(m - n * (m - point).dot(n))
                })
                .collect();
        }
        if !walls.open.is_empty() {
            let (list, read) = usable(read);
            if !list.is_empty() {
                chosen = Some((list, read));
                shell = Some(walls);
            }
        }
    }
    // Drafts read where they make a prism Extrude from Scan can build that explains more than the square
    // walls do: on a noisy scan, square walls can lean alike by chance into a drafted section whose
    // slice no profile goes round, which would hide the square prism there. Where the drafted
    // reading explains within [`LEAST_NEW`] of as much, the one in fewer prisms: a drafted cover's
    // square cavity is one slab along its draft (13,200 mm² held), where its square walls alone
    // read as five prisms across it (13,252 mm², a few slivers more) that leave the outside's lean
    // out and build it 6 % too big.
    let (prisms, read_prisms) = chosen.unwrap_or_else(|| {
        let square = usable(extrusions(&faces, &span_of, &open_of, size, &ignored, &unscored, sign, false));
        let drafted = usable(extrusions(&faces, &span_of, &open_of, size, &ignored, &unscored, sign, true));
        let (d, q) = (explains(&drafted.0), explains(&square.0));
        if d > q || (d >= (1.0 - LEAST_NEW) * q && !drafted.0.is_empty() && drafted.0.len() < square.0.len()) { drafted } else { square }
    });
    let unread_prisms = read_prisms - prisms.len();
    let prisms = shared(prisms, &faces, outcome.tolerance);
    let inner: BTreeSet<usize> = shell.iter().flat_map(|w| w.inner.iter().copied()).collect();
    // A ring of holes the scanner saw only part of runs on round the turned part's axis.
    let ring_axis = revolve.as_ref().or(partly_turned.as_ref()).map(|r| r.axis);
    let repeats = with_unscanned_places(scan, &faces, repeats(&faces), ring_axis, &hole, &span_of, outcome.tolerance);
    let between = spokes.as_ref().map(|sp| crate::profile::between_spokes(&sp.angles)).unwrap_or_default();
    let turned = revolve.as_ref().map(|r| crate::profile::turned_profile_of(scan, outcome, &faces, &same, size, r, &between));
    let turned_unread = turned.as_ref().and_then(|t| t.as_ref().err().cloned());
    // The faces the turned profile runs along. A bore about the axis the profile does not run
    // along (one read off a slice that comes down to the axis there) is no part of the revolved
    // body: it is cut, as a hole is, or the revolve fills it.
    let in_profile: Option<BTreeSet<usize>> = turned.and_then(|t| t.ok()).map(|(_, outline, _, _)| outline.faces.iter().flatten().copied().collect());
    let explained: BTreeSet<usize> = match &revolve {
        Some(revolve) => revolve.members.iter().copied().filter(|&k| !hole(k) || in_profile.as_ref().is_none_or(|p| p.contains(&k))).collect(),
        None => prisms.iter().flat_map(|p| p.walls.iter().chain(&p.ends)).chain(&inner).copied().collect(),
    };
    let plain_explained: BTreeSet<usize> = explained.union(&in_formed).copied().collect();
    let mut holes = holes(&faces, &hole, &plain_explained, &repeats, &span_of, centre, outcome.tolerance);
    holes.extend(formed_holes(formed, &repeats));
    let plans = pattern_plans(&faces, &repeats, &rounds);
    // The rounds no profile holds: not a wall of a prism, nor a face of a turned part that is read.
    let profiled: BTreeSet<usize> = prisms
        .iter()
        .flat_map(|p| p.walls.iter().copied())
        .chain(inner.iter().copied())
        .chain(revolve.iter().filter(|_| turned_unread.is_none()).flat_map(|r| r.members.iter().copied()))
        .collect();
    let fillets: Vec<EdgeRound> = rounds
        .iter()
        .filter(|k| !profiled.contains(k))
        .filter_map(|&k| match faces[k].shape {
            Shape::Cylinder { radius, .. } => edge_of_round(scan, &whole(k), &faces).map(|edge| EdgeRound { face: k, radius, edge }),
            _ => None,
        })
        .collect();
    let chamfers: Vec<EdgeChamfer> = chamfered.into_iter().filter(|c| !profiled.contains(&c.face)).collect();
    let pipe = if coil.is_some() {
        None
    } else {
        crate::pipe::read(
            &faces,
            &|k| !piece(k) && is_round_hole(scan, &whole(k), sign),
            &span_of,
            &|k, centre, axis, u| crate::pipe::angular_extent(corners_of(k).into_iter(), centre, axis, u),
            outcome.tolerance,
        )
    };
    // Round tubes bent through space, where no single route reads the part.
    let tubes = if coil.is_some() || pipe.is_some() || revolve.is_some() {
        Vec::new()
    } else {
        crate::tubes::read(&faces, &|k| !piece(k) && is_round_hole(scan, &whole(k), sign), &span_of, &|k, centre, axis, u| {
            crate::tubes::bend_extent(corners_of(k).into_iter(), centre, axis, u)
        })
    };
    // Tubes that hold little of the shapes are a part's rounds chained (a fillet's torus running
    // on into a boss), not a part made of tubes: the BMW manifold's hold a fifth of its shapes,
    // the rounds of T-LESS's connectors and boxes a tenth at most.
    let shapes_area: f64 = faces.iter().map(|f| f.area).sum();
    let tubes_area: f64 = tubes.iter().flat_map(|t| t.faces.iter()).filter_map(|&k| faces.get(k)).map(|f| f.area).sum();
    let tubes = if tubes_area >= TUBES_SHARE * shapes_area { tubes } else { Vec::new() };
    // A pipe's or a tube's straight runs read as prisms too: Pipe from Scan and Tubes from Scan build them.
    let mut prisms = prisms;
    if let Some(pipe) = &pipe {
        prisms.retain(|p| !p.walls.iter().all(|w| pipe.faces.contains(w)));
    }
    let in_tubes: BTreeSet<usize> = tubes.iter().flat_map(|t| t.faces.iter().copied()).collect();
    prisms.retain(|p| !p.walls.iter().all(|w| in_tubes.contains(w)));
    // On a turned part, a prism whose walls are mostly the turned faces reads the turned body again
    // from the side (T-LESS 13: across between its two flats, 9 mm, its walls half the revolve's
    // faces), which Revolve from Scan has built: the flats' own prism stays.
    if let Some(r) = &revolve {
        let members: BTreeSet<usize> = r.members.iter().copied().collect();
        prisms.retain(|p| {
            let area = |k: &usize| faces.get(*k).map_or(0.0, |f| f.area);
            let turned: f64 = p.walls.iter().filter(|w| members.contains(w)).map(area).sum();
            let all: f64 = p.walls.iter().map(area).sum();
            !(all > 0.0 && turned >= TURNED_AGAIN * all)
        });
    }
    // A part of sections lofted (a blade) is locally a drafted prism at each flat end: a cap and
    // the walls leaning in from it. Such prisms, each with one end only and leaning walls, that
    // together hold less than half of the scan give way to the loft when the scan reads as one.
    let weak = !prisms.is_empty() && prisms.iter().all(|p| p.open && p.drafted()) && {
        let held: BTreeSet<usize> = prisms.iter().flat_map(|p| p.walls.iter().chain(&p.ends)).copied().collect();
        let (held, all) = (held.iter().map(|&k| faces[k].area).sum::<f64>(), faces.iter().map(|f| f.area).sum::<f64>());
        held < MOST_WEAK_SHARE * all
    };
    let loft = ((prisms.is_empty() || weak) && revolve.is_none() && coil.is_none() && pipe.is_none() && tubes.is_empty())
        .then(|| crate::loft::read_within(scan, &faces, LOFT_SECTIONS, outcome.tolerance).ok())
        .flatten();
    if weak && loft.is_some() {
        prisms.clear();
    }
    let prism_repeats = prism_repeats(&faces, &prisms);
    // A coil's or a loft's pieces, and a pipe's bends, are no rounds along an edge.
    let (mut fillets, mut chamfers) = (fillets, chamfers);
    if coil.is_some() || loft.is_some() {
        fillets.clear();
        chamfers.clear();
    }
    if let Some(pipe) = &pipe {
        fillets.retain(|f| !pipe.faces.contains(&f.face));
    }
    Reading {
        faces,
        same,
        in_shapes: outcome.in_shapes,
        prisms,
        unread_prisms,
        revolve,
        partly_turned,
        spokes,
        turned_unread,
        repeats,
        plans,
        holes,
        rounds,
        fillets,
        chamfers,
        shell,
        size,
        prism_repeats,
        coil,
        thread,
        pipe,
        tubes,
        loft,
    }
}

/// How unequal alike prisms' depths may be, as a share of the deeper.
const SAME_DEPTH: f64 = 0.02;

/// The prisms alike (see [`Reading::prism_repeats`]) laid out evenly, at least [`LEAST_REPEATS`]
/// of them; never the first prism, the main body the rest stand on.
pub fn prism_repeats(faces: &[Face], prisms: &[Prism]) -> Vec<Repeat> {
    let walls_area = |p: &Prism| p.walls.iter().map(|&w| faces.get(w).map_or(0.0, |f| f.area)).sum::<f64>();
    let alike = |a: &Prism, b: &Prism| {
        a.direction.dot(b.direction).abs() >= SAME_DIRECTION
            && (a.depth() - b.depth()).abs() <= SAME_DEPTH * a.depth().max(b.depth())
            && a.walls.len() == b.walls.len()
            && a.draft == b.draft
            && a.other == b.other
            && (walls_area(a) - walls_area(b)).abs() <= SAME_AREA * walls_area(a).max(walls_area(b))
    };
    let mut grouped = vec![false; prisms.len()];
    let mut found = Vec::new();
    for first in 1..prisms.len() {
        if grouped[first] {
            continue;
        }
        let members: Vec<usize> = (first..prisms.len()).filter(|&k| !grouped[k] && alike(&prisms[first], &prisms[k])).collect();
        if members.len() < LEAST_REPEATS {
            continue;
        }
        let places: Vec<Vec3> = members.iter().map(|&k| prisms[k].middle()).collect();
        let laid_out =
            in_a_line(&members, &places, Kind::Plane).or_else(|| round_a_circle(&members, &places, Kind::Plane, Some(prisms[first].direction)));
        if let Some(repeat) = laid_out {
            for &k in &repeat.members {
                grouped[k] = true;
            }
            found.push(repeat);
        }
    }
    found
}

/// How many sections Reconstruct reads a lofted part with.
pub const LOFT_SECTIONS: usize = 5;

#[cfg(test)]
mod tests {
    use super::*;

    /// A drum (a cylinder r 200, 100 long) with a flat ring each end (r 150 to 240), about an axis
    /// leaned from Z. Started 0.06° out (the drum's own skin reads that the same as the truth to a
    /// few hundredths of a millimetre), the axis is turned square to the rings within 0.002°, its
    /// point still on the drum. Started on the truth, it stays there. With no rings it is left.
    #[test]
    fn a_turned_axis_is_turned_square_to_its_flat_rings() {
        let truth = Axis { point: Vec3::new(3.0, -2.0, 5.0), direction: Vec3::new(0.02, -0.01, 1.0).normalized().unwrap() };
        let (across, other) = crate::in_plane(truth.direction);
        let round = 360u32;
        let at = |h: f64, r: f64, i: u32| {
            let a = std::f64::consts::TAU * f64::from(i) / f64::from(round);
            truth.point + truth.direction * h + (across * a.det_cos() + other * a.det_sin()) * r
        };
        let (mut positions, mut triangles) = (Vec::new(), Vec::new());
        // A band of `rows` rows between two circles, given by height and radius at each end.
        let mut band = |from: (f64, f64), to: (f64, f64), rows: u32| -> Vec<usize> {
            let base = positions.len() as u32;
            for j in 0..=rows {
                let t = f64::from(j) / f64::from(rows);
                for i in 0..round {
                    positions.push(at(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t, i));
                }
            }
            let first = triangles.len();
            for j in 0..rows {
                for i in 0..round {
                    let (a, b) = (base + j * round + i, base + j * round + (i + 1) % round);
                    triangles.push([a, b, b + round]);
                    triangles.push([a, b + round, a + round]);
                }
            }
            (first..triangles.len()).collect()
        };
        band((0.0, 200.0), (100.0, 200.0), 40);
        let low = band((0.0, 240.0), (0.0, 150.0), 18);
        let high = band((100.0, 150.0), (100.0, 240.0), 18);
        let drum: Vec<usize> = (0..low[0]).collect();
        let scan = Scan::new(&positions, &triangles);
        let rings = [low, high];
        let found = flat_rings(&scan, &Axis { point: truth.point, direction: truth.direction }, 0.2);
        assert_eq!(found.iter().map(Vec::len).sum::<usize>(), rings.iter().map(Vec::len).sum::<usize>(), "the rings' triangles, not the drum's");
        let degrees = |a: Vec3, b: Vec3| a.cross(b).len().det_asin().to_degrees();
        let off_at = |axis: &Axis, h: f64| {
            let v = truth.point + truth.direction * h - axis.point;
            (v - axis.direction * v.dot(axis.direction)).len()
        };
        let middle = truth.point + truth.direction * 50.0;
        let start = Axis { point: middle, direction: (truth.direction + (across * 0.6 + other * 0.8) * 0.06f64.to_radians()).normalized().unwrap() };
        assert!(degrees(start.direction, truth.direction) > 0.059, "out to start with");
        let turned = axis_on_rings(&scan, &start, 0.2);
        assert!(degrees(turned.direction, truth.direction) < 0.002, "square to the rings: {}°", degrees(turned.direction, truth.direction));
        assert!(off_at(&turned, 0.0) < 0.02 && off_at(&turned, 100.0) < 0.02, "on the drum: {} and {}", off_at(&turned, 0.0), off_at(&turned, 100.0));
        let kept = axis_on_rings(&scan, &Axis { point: middle, direction: truth.direction }, 0.2);
        assert!(degrees(kept.direction, truth.direction) < 1e-6 && off_at(&kept, 50.0) < 1e-6);
        let drum_triangles: Vec<[u32; 3]> = drum.iter().filter_map(|&t| triangles.get(t).copied()).collect();
        let bare = Scan::new(&positions, &drum_triangles);
        assert_eq!(axis_on_rings(&bare, &start, 0.2), start, "no rings: left as it was");
    }

    /// A barrel like a wheel's (a shallow cone, a cylinder, a cone back out; noise of a few
    /// hundredths) about an axis leaned from Z: from an axis 0.8 mm off and 0.1° out, as fitted
    /// shapes can leave it, the axis is put back on the barrel within a hundredth of a millimetre
    /// along all of it. A flat disc gives its centre and keeps the direction; a half barrel, which
    /// does not go round, and a start further off than a fit could be, leave the axis as it was.
    #[test]
    fn a_turned_axis_is_held_to_the_scan_itself() {
        let truth = Axis { point: Vec3::new(3.0, -2.0, 5.0), direction: Vec3::new(0.02, -0.01, 1.0).normalized().unwrap() };
        let (across, other) = crate::in_plane(truth.direction);
        let barrel = |turn: f64, noisy: bool| {
            let (rows, round) = (60u32, 240u32);
            let mut positions = Vec::new();
            for j in 0..=rows {
                let h = 150.0 * f64::from(j) / f64::from(rows);
                let r = 200.0
                    + if h < 50.0 {
                        0.1 * (50.0 - h)
                    } else if h > 110.0 {
                        0.2 * (h - 110.0)
                    } else {
                        0.0
                    };
                for i in 0..round {
                    let a = turn * f64::from(i) / f64::from(round);
                    let bump = if noisy { 0.03 * (f64::from(i * 7 + j * 13) * 1.618).det_sin() } else { 0.0 };
                    positions.push(truth.point + truth.direction * h + (across * a.det_cos() + other * a.det_sin()) * (r + bump));
                }
            }
            let closed = turn > 6.0;
            let mut triangles = Vec::new();
            for j in 0..rows {
                for i in 0..(if closed { round } else { round - 1 }) {
                    let (a, b) = (j * round + i, j * round + (i + 1) % round);
                    triangles.push([a, b, b + round]);
                    triangles.push([a, b + round, a + round]);
                }
            }
            (positions, triangles)
        };
        let off_at = |axis: &Axis, h: f64| {
            let p = truth.point + truth.direction * h;
            let v = p - axis.point;
            (v - axis.direction * v.dot(axis.direction)).len()
        };
        let start = Axis { point: truth.point + across * 0.6 - other * 0.5, direction: (truth.direction + other * 0.0017).normalized().unwrap() };
        assert!(off_at(&start, 0.0) > 0.7 && off_at(&start, 150.0) > 0.5, "off to start with");

        let (positions, triangles) = barrel(std::f64::consts::TAU, true);
        let scan = Scan::new(&positions, &triangles);
        let all: Vec<usize> = (0..scan.triangle_count()).collect();
        let held = axis_on_scan(&scan, &start, &all);
        assert!(off_at(&held, 0.0) < 0.01 && off_at(&held, 150.0) < 0.01, "on the barrel: {} and {}", off_at(&held, 0.0), off_at(&held, 150.0));
        assert!((held.direction.len() - 1.0).abs() < 1e-12);

        // A disc: one thin band of the barrel. Its centre is found, its direction kept.
        let thin: Vec<usize> =
            all.iter().copied().filter(|&t| scan.corners(t).is_some_and(|c| (c[0] - truth.point).dot(truth.direction) < 5.1)).collect();
        let disc = axis_on_scan(&scan, &start, &thin);
        assert_eq!(disc.direction, start.direction, "too short to lean an axis by");
        assert!(off_at(&disc, 2.5) < 0.02, "centred where the disc is: {}", off_at(&disc, 2.5));

        // Half a barrel does not go round its axis; a start 30 mm off is no fit's.
        let (positions, triangles) = barrel(std::f64::consts::PI, true);
        let half = Scan::new(&positions, &triangles);
        let half_all: Vec<usize> = (0..half.triangle_count()).collect();
        assert_eq!(axis_on_scan(&half, &start, &half_all), start);
        let far = Axis { point: start.point + across * 30.0, direction: start.direction };
        assert_eq!(axis_on_scan(&scan, &far, &all), far);
    }

    fn plane_at(point: Vec3, normal: Vec3, area: f64) -> Face {
        Face { shape: Shape::Plane { point, normal }, area }
    }

    fn cylinder(point: Vec3, axis: Vec3, radius: f64) -> Face {
        Face { shape: Shape::Cylinder { point, axis, radius }, area: 100.0 }
    }

    /// An L-shaped plate 8 thick, its inner top edge (along X at y = 20) chamfered 1.5: the
    /// chamfer is read whichever side of that edge the top's middle lies. A CAD export's top has
    /// its triangles' corners crowded round a hole in the L's other leg, so their middle lies at
    /// y ≈ 26, across the edge (the plate in RulerCraft's fixtures, its chamfer missed).
    #[test]
    fn an_ls_inner_chamfer_is_read_wherever_the_tops_middle_lies() {
        let slope = Vec3::new(0.0, 1.0, 1.0).normalized().unwrap();
        let faces = [
            plane_at(Vec3::new(0.0, 0.0, 8.0), Vec3::Z, 1421.8),
            plane_at(Vec3::new(0.0, 20.0, 0.0), Vec3::Y, 260.0),
            plane_at(Vec3::new(40.0, 19.25, 7.25), slope, 84.9),
            plane_at(Vec3::new(0.0, 0.0, 0.0), -Vec3::Z, 1571.8),
        ];
        let chamfer_middle = Vec3::new(40.0, 19.25, 7.25);
        for top_middle in [Vec3::new(15.26, 26.2, 8.0), Vec3::new(30.0, 10.0, 8.0)] {
            let middles = [top_middle, Vec3::new(40.0, 20.0, 3.25), chamfer_middle, Vec3::new(20.0, 15.0, 0.0)];
            let found = chamfers(&faces, &middles, 80.0, &BTreeSet::new());
            assert_eq!(found.len(), 1, "top's middle at {top_middle:?}: {found:?}");
            assert_eq!(found[0].face, 2);
            assert!((found[0].distance - 1.5).abs() < 1e-9, "{found:?}");
            assert!(found[0].edge.dist(Vec3::new(40.0, 20.0, 8.0)) < 1e-9, "on the sharp edge: {found:?}");
        }
    }

    /// Two faces meeting along Z at 150°, the corner chamfered 1.5 each way. Uneven triangles move
    /// the chamfer's middle off halfway across it: toward one face it lies behind the edge as the
    /// other face sees it, and the chamfer is read all the same.
    #[test]
    fn an_obtuse_corners_chamfer_is_read_with_its_middle_near_either_face() {
        let (u, v) = (Vec3::X, Vec3::new(-0.75f64.sqrt(), 0.5, 0.0));
        let slope = Vec3::new(0.5, 1.0 + 0.75f64.sqrt(), 0.0).normalized().unwrap();
        for share in [0.25, 0.5, 0.75] {
            let middle = (u * share + v * (1.0 - share)) * 1.5;
            let faces = [plane_at(u * 20.0, -Vec3::Y, 400.0), plane_at(v * 20.0, v.cross(Vec3::Z), 400.0), plane_at(middle, slope, 30.0)];
            let middles = [u * 20.0, v * 20.0, middle];
            let found = chamfers(&faces, &middles, 80.0, &BTreeSet::new());
            assert_eq!(found.len(), 1, "middle {share} of the way to u: {found:?}");
            assert_eq!(found[0].face, 2);
            assert!((found[0].distance - 1.5).abs() < 1e-9, "{found:?}");
            assert!(found[0].edge.dist(Vec3::ZERO) < 1e-9, "on the sharp edge: {found:?}");
        }
    }

    /// A box seen from the side is no prism of its own. Faces: the box's front, back, left, right,
    /// bottom and top, two rounds along X on its top edges, and a boss's face standing out along X.
    /// The main stack runs along Z. Along X: the box's outline holding the rounds is a side view;
    /// with the boss's face it is not, nor is it without a round (it holds no edge round to
    /// fillet); a prism read 2.4° off Z the other way is the main stack's (T-LESS 29).
    #[test]
    fn a_box_seen_from_the_side_holding_its_rounds_is_a_side_view() {
        let faces = [
            plane_at(Vec3::new(0.0, -20.0, 0.0), -Vec3::Y, 800.0),
            plane_at(Vec3::new(0.0, 20.0, 0.0), Vec3::Y, 800.0),
            plane_at(Vec3::new(-30.0, 0.0, 0.0), -Vec3::X, 600.0),
            plane_at(Vec3::new(30.0, 0.0, 0.0), Vec3::X, 600.0),
            plane_at(Vec3::new(0.0, 0.0, -10.0), -Vec3::Z, 2400.0),
            plane_at(Vec3::new(0.0, 0.0, 10.0), Vec3::Z, 2400.0),
            cylinder(Vec3::new(0.0, -17.0, 7.0), Vec3::X, 3.0),
            cylinder(Vec3::new(0.0, 17.0, 7.0), Vec3::X, 3.0),
            plane_at(Vec3::new(40.0, 0.0, 0.0), Vec3::X, 900.0),
        ];
        let rounds: BTreeSet<usize> = [6, 7].into();
        let prism = |direction: Vec3, walls: Vec<usize>, ends: [usize; 2]| Prism {
            direction,
            origin: Vec3::ZERO,
            low: 0.0,
            high: 10.0,
            ends,
            walls,
            open: false,
            draft: 0.0,
            other: None,
        };
        let main = prism(Vec3::Z, vec![0, 1, 2, 3], [4, 5]);
        let side = prism(Vec3::X, vec![0, 1, 4, 5, 6, 7], [2, 3]);
        assert_eq!(side_views(&[main.clone(), side.clone()], &faces, &rounds), [1]);
        let boss = prism(Vec3::X, vec![0, 1, 4, 5, 6, 7], [3, 8]);
        assert!(side_views(&[main.clone(), boss], &faces, &rounds).is_empty());
        let no_round = prism(Vec3::X, vec![0, 1, 4, 5], [2, 3]);
        assert!(side_views(&[main.clone(), no_round], &faces, &rounds).is_empty());
        let off = prism(Vec3::new(0.01, -0.04, -1.0).normalized().unwrap_or(Vec3::Z), vec![0, 1, 2, 3, 6, 7], [5, 5]);
        assert!(side_views(&[main, off], &faces, &rounds).is_empty());
    }

    /// A wheel's spokes: five alike faces evenly round the axis (each a spoke's flank, tilted to it)
    /// are found as five places; the same faces strewn unevenly are none.
    #[test]
    fn spokes_evenly_round_the_axis_are_found() {
        let axis = Axis { point: Vec3::ZERO, direction: Vec3::Z };
        let flank = |degrees: f64| {
            let (s, c) = degrees.to_radians().det_sin_cos();
            plane_at(Vec3::new(60.0 * c, 60.0 * s, 10.0), Vec3::new(-s, c, 0.3), 400.0)
        };
        let round = vec![cylinder(Vec3::ZERO, Vec3::Z, 100.0), cylinder(Vec3::ZERO, Vec3::Z, 30.0)];
        let mut faces = round.clone();
        faces.extend([0.0, 72.0, 144.0, 216.0, 288.0].map(flank));
        let found = spokes_about(&faces, &axis, &[0, 1]).expect("five spokes");
        assert_eq!((found.count, found.faces.clone()), (5, vec![2, 3, 4, 5, 6]), "{found:?}");
        let mut strewn = round;
        strewn.extend([0.0, 30.0, 100.0, 200.0, 250.0].map(flank));
        assert!(spokes_about(&strewn, &axis, &[0, 1]).is_none());
    }

    /// The five spokes' flanks, and a second face of each spoke Find All read on four of them
    /// (a cylinder 20° on from each flank): the four are the spokes' faces too, at four of the
    /// five places; four faces strewn anywhere else are not, nor three of five.
    #[test]
    fn a_spoke_face_found_on_all_but_one_spoke_is_a_spokes_face() {
        let axis = Axis { point: Vec3::ZERO, direction: Vec3::Z };
        let flank = |degrees: f64| {
            let (s, c) = degrees.to_radians().det_sin_cos();
            plane_at(Vec3::new(60.0 * c, 60.0 * s, 10.0), Vec3::new(-s, c, 0.3), 400.0)
        };
        let side = |degrees: f64| {
            let (s, c) = degrees.to_radians().det_sin_cos();
            Face { shape: Shape::Cylinder { point: Vec3::new(80.0 * c, 80.0 * s, 0.0), axis: Vec3::Z, radius: 12.0 }, area: 300.0 }
        };
        let mut faces = vec![cylinder(Vec3::ZERO, Vec3::Z, 100.0), cylinder(Vec3::ZERO, Vec3::Z, 30.0)];
        faces.extend([0.0, 72.0, 144.0, 216.0, 288.0].map(flank));
        let mut four = faces.clone();
        four.extend([20.0, 92.0, 164.0, 236.0].map(side));
        let found = spokes_about(&four, &axis, &[0, 1]).expect("five spokes");
        assert_eq!((found.count, found.faces.clone()), (5, vec![2, 3, 4, 5, 6, 7, 8, 9, 10]), "{found:?}");
        let mut strewn = faces.clone();
        strewn.extend([20.0, 60.0, 164.0, 250.0].map(side));
        assert_eq!(spokes_about(&strewn, &axis, &[0, 1]).expect("five spokes").faces, vec![2, 3, 4, 5, 6]);
        let mut three = faces;
        three.extend([20.0, 92.0, 164.0].map(side));
        assert_eq!(spokes_about(&three, &axis, &[0, 1]).expect("five spokes").faces, vec![2, 3, 4, 5, 6]);
    }

    /// How far a box from `low` to `high` runs along `direction`, least and most.
    fn along(low: Vec3, high: Vec3, direction: Vec3) -> (f64, f64) {
        (0..8)
            .map(|c| {
                Vec3::new(if c & 1 == 0 { low.x } else { high.x }, if c & 2 == 0 { low.y } else { high.y }, if c & 4 == 0 { low.z } else { high.z })
                    .dot(direction)
            })
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(least, most), d| (least.min(d), most.max(d)))
    }

    fn read(given: &[(Face, Vec3, Vec3)], size: f64) -> Vec<Prism> {
        let faces: Vec<Face> = given.iter().map(|g| g.0).collect();
        extrusions(
            &faces,
            &|k, d| given.get(k).map(|g| along(g.1, g.2, d)),
            &|_, _| (false, false),
            size,
            &BTreeSet::new(),
            &BTreeSet::new(),
            1.0,
            true,
        )
    }

    /// A plane face facing `normal` across the box from `low` to `high`.
    fn rect(normal: Vec3, low: Vec3, high: Vec3) -> (Face, Vec3, Vec3) {
        let d = high - low;
        let mut sides = [d.x, d.y, d.z];
        sides.sort_by(|a, b| b.total_cmp(a));
        (plane_at((low + high) * 0.5, normal, sides[0] * sides[1]), low, high)
    }

    fn block() -> Vec<(Face, Vec3, Vec3)> {
        let (x, y, z) = (20.0, 15.0, 10.0);
        vec![
            rect(Vec3::Z, Vec3::new(-x, -y, z), Vec3::new(x, y, z)),
            rect(-Vec3::Z, Vec3::new(-x, -y, -z), Vec3::new(x, y, -z)),
            rect(Vec3::X, Vec3::new(x, -y, -z), Vec3::new(x, y, z)),
            rect(-Vec3::X, Vec3::new(-x, -y, -z), Vec3::new(-x, y, z)),
            rect(Vec3::Y, Vec3::new(-x, y, -z), Vec3::new(x, y, z)),
            rect(-Vec3::Y, Vec3::new(-x, -y, -z), Vec3::new(x, -y, z)),
        ]
    }

    #[test]
    fn prisms_alike_in_a_row_are_one_repeat_but_never_the_main_body() {
        // The main body, then four tabs 3 deep along Z, 12 apart along X, and one tab unlike them.
        let wall = |x: f64| plane_at(Vec3::new(x, 0.0, 0.0), Vec3::X, 30.0);
        let mut faces = vec![plane_at(Vec3::ZERO, Vec3::Z, 1000.0)];
        let mut prisms = vec![Prism {
            direction: Vec3::Z,
            origin: Vec3::ZERO,
            low: -5.0,
            high: 0.0,
            ends: [0, 0],
            walls: vec![0],
            open: false,
            draft: 0.0,
            other: None,
        }];
        for (k, x) in [0.0, 12.0, 24.0, 36.0, 60.0].into_iter().enumerate() {
            faces.push(wall(x));
            faces.push(wall(x + 2.0));
            let depth = if k == 4 { 6.0 } else { 3.0 };
            prisms.push(Prism {
                direction: Vec3::Z,
                origin: Vec3::new(x + 1.0, 0.0, 0.0),
                low: 0.0,
                high: depth,
                ends: [0, 0],
                walls: vec![faces.len() - 2, faces.len() - 1],
                open: false,
                draft: 0.0,
                other: None,
            });
        }
        let found = prism_repeats(&faces, &prisms);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].members, vec![1, 2, 3, 4]);
        let Layout::Linear { step } = found[0].layout else { panic!("{found:?}") };
        assert!((step.len() - 12.0).abs() < 1e-9, "{step:?}");
    }

    #[test]
    fn a_block_is_one_extrusion_along_its_largest_faces() {
        let found = read(&block(), 60.0);
        assert_eq!(found.len(), 1, "{found:?}");
        let top = &found[0];
        assert!((top.depth() - 20.0).abs() < 1e-9 && top.direction.dot(Vec3::Z).abs() > 0.999, "{top:?}");
        assert_eq!(top.walls.len(), 4);
        assert!(top.middle().z.abs() < 1e-9 && top.ends.contains(&0) && top.ends.contains(&1) && !top.open);
    }

    /// A plate 60 × 40 from z 0 to 4 with a boss 20 × 20 on it up to z 12: the plate, then the boss
    /// from the plate's top.
    #[test]
    fn a_plate_under_a_boss_is_the_plate_and_then_the_boss() {
        let plate = (Vec3::new(-30.0, -20.0, 0.0), Vec3::new(30.0, 20.0, 4.0));
        let boss = (Vec3::new(-10.0, -10.0, 4.0), Vec3::new(10.0, 10.0, 12.0));
        let side = |normal: Vec3, (low, high): (Vec3, Vec3)| {
            let (mut a, mut b) = (low, high);
            if normal.x > 0.5 {
                a.x = high.x
            } else if normal.x < -0.5 {
                b.x = low.x
            } else if normal.y > 0.5 {
                a.y = high.y
            } else {
                b.y = low.y
            }
            rect(normal, a, b)
        };
        let mut given = vec![
            rect(-Vec3::Z, plate.0, Vec3::new(30.0, 20.0, 0.0)),
            rect(Vec3::Z, Vec3::new(-30.0, -20.0, 4.0), plate.1),
            rect(Vec3::Z, Vec3::new(-10.0, -10.0, 12.0), boss.1),
        ];
        for n in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y] {
            given.push(side(n, plate));
            given.push(side(n, boss));
        }
        let found = read(&given, 80.0);
        assert_eq!(found.len(), 2, "{found:?}");
        let depths: Vec<f64> = found.iter().map(|p| p.depth()).collect();
        assert!(depths.iter().any(|d| (d - 4.0).abs() < 1e-9) && depths.iter().any(|d| (d - 8.0).abs() < 1e-9), "{depths:?}");
    }

    /// A bolt hole whose wall noise broke into two cylinders, a little apart in radius and tilt,
    /// is one hole, read from the larger; a hole of the same size elsewhere is another.
    #[test]
    fn a_hole_read_twice_is_one_hole() {
        let tilted = Vec3::new(0.03, 0.008, 1.0).normalized().unwrap();
        let mut faces = vec![
            cylinder(Vec3::new(0.0, -22.0, 4.0), Vec3::Z, 2.94),
            cylinder(Vec3::new(0.24, -22.1, 3.2), tilted, 2.81),
            cylinder(Vec3::new(22.0, 0.0, 4.0), Vec3::Z, 2.99),
        ];
        faces[1].area = 40.0;
        let span = |_: usize, _: Vec3| Some((0.0, 8.0));
        let found = holes(&faces, &|_| true, &BTreeSet::new(), &[], &span, Vec3::new(0.0, 0.0, 20.0), 0.75);
        let kept: Vec<usize> = found.iter().map(|h| h.face).collect();
        assert_eq!(kept, vec![0, 2], "{found:?}");
    }

    #[test]
    fn holes_in_a_row_round_a_flange_and_in_a_grid_are_repeats() {
        let row: Vec<Face> = [0.0, 15.0, 30.0, 45.0].iter().map(|&x| cylinder(Vec3::new(x, 5.0, 2.0), Vec3::Z, 3.0)).collect();
        let found = repeats(&row);
        assert_eq!(found.len(), 1);
        assert!(matches!(found[0].layout, Layout::Linear { step } if (step.len() - 15.0).abs() < 1e-9));
        let ring: Vec<Face> = (0..6)
            .map(|k| f64::from(k) * TAU / 6.0)
            .map(|a| cylinder(Vec3::new(40.0 * a.det_cos(), 40.0 * a.det_sin(), 7.0), Vec3::Z, 4.0))
            .collect();
        let found = repeats(&ring);
        assert!(matches!(found[0].layout, Layout::Circular { angle, .. } if (angle - TAU / 6.0).abs() < 1e-9), "{found:?}");
        let grid: Vec<Face> =
            (0..3).flat_map(|r| (0..4).map(move |c| cylinder(Vec3::new(10.0 * f64::from(c), 8.0 * f64::from(r), 0.0), Vec3::Z, 2.0))).collect();
        let found = repeats(&grid);
        assert!(matches!(found[0].layout, Layout::Grid { columns: 4, rows: 3, .. } | Layout::Grid { columns: 3, rows: 4, .. }), "{found:?}");
        let plans = pattern_plans(&grid, &found, &BTreeSet::new());
        assert_eq!(plans.len(), 1);
        assert!(plans[0].off < 1e-9 && plans[0].rest.len() == 11);
    }

    /// A bolt circle of four whose fourth hole the scanner never saw: three holes found at 0°, 90°
    /// and 180° are a ring of four places, the fourth filled, while nothing of the scan lies where
    /// it would be; with the flange's face scanned across that place, there is no hole there and no
    /// ring. Two holes drilled along a shaft's radius 120° apart, the third place unscanned, are a
    /// ring of three; one hole is no ring, and two opposite holes would fill as many places as were
    /// found, which is not enough.
    #[test]
    fn a_ring_of_holes_runs_on_across_places_the_scanner_missed() {
        let axis = Axis { point: Vec3::ZERO, direction: Vec3::Z };
        let at = |degrees: f64, r: f64, z: f64| {
            let a = degrees.to_radians();
            Vec3::new(r * a.det_cos(), r * a.det_sin(), z)
        };
        // A disc 60 across and 8 thick, scanned on both faces except within 6 of each place given.
        let faces_points = |missing: &[f64]| -> Vec<Vec3> {
            let mut points = Vec::new();
            for i in -30..=30 {
                for j in -30..=30 {
                    let (x, y) = (f64::from(i), f64::from(j));
                    let p = Vec3::new(x, y, 0.0);
                    if x.det_hypot(y) < 30.0 && !missing.iter().any(|&d| p.dist(at(d, 22.0, 0.0)) < 6.0) {
                        points.extend([p, Vec3::new(x, y, 8.0)]);
                    }
                }
            }
            points
        };
        let bolts: Vec<Face> = [0.0, 90.0, 180.0].iter().map(|&d| cylinder(at(d, 22.0, 0.0), Vec3::Z, 3.0)).collect();
        let span = |_: usize, _: Vec3| Some((0.0, 8.0));
        let ring = |positions: &[Vec3], faces: &[Face], span: &dyn Fn(usize, Vec3) -> Option<(f64, f64)>| {
            let scan = Scan::new(positions, &[]);
            with_unscanned_places(&scan, faces, Vec::new(), Some(axis), &|_| true, span, 0.05)
        };
        let unscanned = faces_points(&[0.0, 90.0, 180.0, 270.0]);
        let found = ring(&unscanned, &bolts, &span);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].members.len(), found[0].places), (3, 4));
        assert!(matches!(found[0].layout, Layout::Circular { angle, .. } if (angle - TAU / 4.0).abs() < 1e-9));
        let solid = faces_points(&[0.0, 90.0, 180.0]);
        assert!(ring(&solid, &bolts, &span).is_empty(), "a face across the fourth place: no hole there");

        // A shaft 40 across, scanned all round but near the places given, two holes along its radius.
        let shaft_points = |missing: &[f64]| -> Vec<Vec3> {
            (0..360)
                .flat_map(|d| (0..=25).map(move |z| at(f64::from(d), 20.0, f64::from(z))))
                .filter(|p| !missing.iter().any(|&d| p.dist(at(d, 20.0, 12.5)) < 6.0))
                .collect()
        };
        let drilled = |degrees: &[f64]| -> Vec<Face> { degrees.iter().map(|&d| cylinder(at(d, 14.0, 12.5), at(d, 1.0, 0.0), 3.0)).collect() };
        // Each hole's wall from 8 to 20 out along its own axis (its point is 14 out).
        let along = |_: usize, _: Vec3| Some((8.0, 20.0));
        let found = ring(&shaft_points(&[0.0, 120.0, 240.0]), &drilled(&[0.0, 120.0]), &along);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].members.len(), found[0].places), (2, 3));
        assert!(ring(&shaft_points(&[0.0, 120.0]), &drilled(&[0.0, 120.0]), &along).is_empty(), "the third place scanned solid");
        assert!(ring(&shaft_points(&[0.0, 90.0, 180.0, 270.0]), &drilled(&[0.0, 180.0]), &along).is_empty(), "two found, two to fill");
        assert!(ring(&shaft_points(&[0.0, 120.0, 240.0]), &drilled(&[0.0]), &along).is_empty(), "one hole");
    }

    /// Three holes drilled along the radius round a shaft about Z: a ring about the shaft's axis.
    #[test]
    fn holes_drilled_along_the_radius_are_a_ring() {
        let faces: Vec<Face> = (0..3)
            .map(|k| f64::from(k) * TAU / 3.0)
            .map(|a| cylinder(Vec3::new(14.0 * a.det_cos(), 14.0 * a.det_sin(), 20.0), Vec3::new(a.det_cos(), a.det_sin(), 0.0), 3.0))
            .collect();
        let found = repeats(&faces);
        assert_eq!(found.len(), 1, "{found:?}");
        let Layout::Circular { centre, axis, angle } = found[0].layout else { panic!() };
        assert!(centre.dist(Vec3::new(0.0, 0.0, 20.0)) < 1e-9 && axis.dot(Vec3::Z).abs() > 0.999 && (angle - TAU / 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_stepped_shaft_is_a_revolve_and_a_block_is_not() {
        let faces = vec![
            Face { shape: Shape::Cylinder { point: Vec3::ZERO, axis: Vec3::Z, radius: 20.0 }, area: 2500.0 },
            Face { shape: Shape::Cylinder { point: Vec3::new(0.0, 0.0, 30.0), axis: -Vec3::Z, radius: 10.0 }, area: 1200.0 },
            Face { shape: Shape::Plane { point: Vec3::ZERO, normal: -Vec3::Z }, area: 1250.0 },
            Face { shape: Shape::Plane { point: Vec3::new(0.0, 0.0, 20.0), normal: Vec3::Z }, area: 940.0 },
            Face { shape: Shape::Plane { point: Vec3::new(0.0, 0.0, 40.0), normal: Vec3::Z }, area: 310.0 },
        ];
        let found = revolve(&faces, 90.0).unwrap();
        assert_eq!(found.members.len(), 5);
        assert!(found.axis.direction.dot(Vec3::Z).abs() > 0.9999 && (found.axis.point - Vec3::Z * found.axis.point.z).len() < 1e-6);
        let block: Vec<Face> = block().into_iter().map(|g| g.0).collect();
        assert!(revolve(&block, 60.0).is_none());
    }

    /// A box's floor, and one side of it read as a sliver of a wide round (as Find All reads a
    /// fillet on a noisy scan): the shapes alone make an open prism, but its slice halfway runs on
    /// the round for one short arc and on nothing else of it, so Extrude from Scan could not build it.
    /// Reconstruct leaves it out and counts it.
    #[test]
    fn walls_that_go_round_nothing_are_no_prism() {
        let n = 8;
        let (positions, triangles) = crate::test_meshes::fine_cuboid(Vec3::ZERO, Vec3::new(20.0, 20.0, 10.0), n);
        let scan = Scan::new(&positions, &triangles);
        // The sides in `fine_cuboid`'s order: −X, +X, −Y, +Y, −Z, +Z.
        let side = |k: usize| -> Vec<usize> { (k * 2 * (n * n) as usize..(k + 1) * 2 * (n * n) as usize).collect() };
        let segment = |triangles: Vec<usize>, shape: Shape| Segment { triangles, shape: Some(shape), area: 200.0, rms: 0.0 };
        let outcome = Outcome {
            segments: vec![
                segment(side(4), Shape::Plane { point: Vec3::ZERO, normal: -Vec3::Z }),
                segment(side(0), Shape::Cylinder { point: Vec3::new(30.0, 10.0, 0.0), axis: Vec3::Z, radius: 30.0 }),
            ],
            noise: 0.0,
            tolerance: 0.01,
            in_shapes: 0.3,
            cancelled: false,
        };
        let faces: Vec<Face> = outcome.segments.iter().map(|s| Face { shape: s.shape.unwrap(), area: s.area }).collect();
        let span_of = |k: usize, d: Vec3| outcome.segments.get(k).and_then(|s| span(&scan, s, d));
        assert_eq!(
            extrusions(&faces, &span_of, &|_, _| (false, false), scan.extent(), &BTreeSet::new(), &BTreeSet::new(), 1.0, true).len(),
            1,
            "the shapes alone make a prism"
        );
        let reading = super::read(&scan, &outcome);
        assert!(reading.prisms.is_empty(), "{:?}", reading.prisms);
        assert_eq!(reading.unread_prisms, 1);
    }

    /// A block whose −Y side Find All found as two planes (a parting line across it), the smaller
    /// fitted a little turned: one surface, read as the larger, so the prism has the block's four
    /// sides and its profile four lines, not a fifth wall bridged across.
    #[test]
    fn a_side_found_in_two_pieces_is_one_wall() {
        let n = 8;
        let (positions, triangles) = crate::test_meshes::fine_cuboid(Vec3::ZERO, Vec3::new(20.0, 20.0, 10.0), n);
        let scan = Scan::new(&positions, &triangles);
        // The sides in `fine_cuboid`'s order: −X, +X, −Y, +Y, −Z, +Z.
        let per = 2 * (n * n) as usize;
        let side = |k: usize| -> Vec<usize> { (k * per..(k + 1) * per).collect() };
        let segment = |triangles: Vec<usize>, shape: Shape, area: f64| Segment { triangles, shape: Some(shape), area, rms: 0.0 };
        let plane = |point: Vec3, normal: Vec3| Shape::Plane { point, normal };
        let turned = Vec3::new(0.3f64.to_radians().det_sin(), -0.3f64.to_radians().det_cos(), 0.0);
        let outcome = Outcome {
            segments: vec![
                segment(side(4), plane(Vec3::ZERO, -Vec3::Z), 400.0),
                segment(side(5), plane(Vec3::new(0.0, 0.0, 10.0), Vec3::Z), 400.0),
                segment(side(0), plane(Vec3::ZERO, -Vec3::X), 200.0),
                segment(side(1), plane(Vec3::new(20.0, 0.0, 0.0), Vec3::X), 200.0),
                segment(side(3), plane(Vec3::new(0.0, 20.0, 0.0), Vec3::Y), 200.0),
                segment(side(2)[..per / 2].to_vec(), plane(Vec3::ZERO, -Vec3::Y), 100.0),
                segment(side(2)[per / 2..].to_vec(), plane(Vec3::new(10.0, 0.01, 5.0), turned), 99.0),
            ],
            noise: 0.0,
            tolerance: 0.05,
            in_shapes: 1.0,
            cancelled: false,
        };
        let reading = super::read(&scan, &outcome);
        assert_eq!(reading.same, vec![0, 1, 2, 3, 4, 5, 5], "{:?}", reading.same);
        assert_eq!(reading.faces[5].area, 199.0);
        assert_eq!(reading.faces[6].area, 0.0);
        let prism = reading.prisms.iter().find(|p| p.direction.dot(Vec3::Z).abs() > 0.99).expect("a prism along Z");
        assert!(!prism.walls.contains(&6), "{prism:?}");
        let (_, outlines) = crate::profile::prism_profile(&scan, &outcome, &reading, prism).unwrap();
        assert_eq!(outlines.len(), 1, "{outlines:?}");
        assert_eq!(outlines[0].pieces, vec![crate::profile::Piece::Line; 4], "{:?}", outlines[0]);
    }

    /// A washer's bore goes all the way round its axis and is a hole to cut. A quarter of it, as
    /// the round in an inside corner shows on a scan, is hollow too, but no hole: Reconstruct
    /// proposed cutting such strips through a scanned case (3 mm bores 30 mm long).
    #[test]
    fn a_hollow_strip_less_than_half_round_is_no_hole() {
        let sides = 48;
        let (positions, triangles) = crate::test_meshes::revolved(&[[0.0, 5.0], [10.0, 5.0], [10.0, 10.0], [0.0, 10.0]], sides, true);
        let scan = Scan::new(&positions, &triangles);
        let bore = Shape::Cylinder { point: Vec3::ZERO, axis: Vec3::Z, radius: 5.0 };
        // The bore is the first pair of rings: two triangles each step round.
        let segment = |steps: u32| Segment { triangles: (0..2 * steps as usize).collect(), shape: Some(bore), area: 100.0, rms: 0.0 };
        let (whole, quarter) = (segment(sides), segment(sides / 4));
        let sign = outward(&scan);
        assert!(is_round_hole(&scan, &whole, sign) && is_round_hole(&scan, &quarter, sign), "both are hollow");
        assert!(is_hole_to_cut(&scan, &whole, sign));
        assert!(!is_hole_to_cut(&scan, &quarter, sign));
    }
}
