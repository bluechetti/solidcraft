//! Join Edges (`scan.join_edges`): two open edges of a Free Form joined, by a new face between them
//! or by one put on the other ([`solidcraft_scan::join`]). Edit Surface's Join Edges, an edge's arrow
//! let go on another edge and an edge dragged onto another make them the same way.

use cad_values::Vec3;
use serde_json::Value;
use solidcraft_geom::bspline::NurbsSurface;
pub use solidcraft_scan::join::{Joined, apart};
use solidcraft_scan::network;
use solidcraft_scan::pull::{Edge, Follow};
use solidcraft_scan::symmetric::{self, MirrorPlane};

use super::network_edit::{edit_pairs, joins_for, keep, kept};
use super::surface::{default_reach, editable, shade, write_faces};
use crate::params::bad;
use crate::schema::scan::ScanJoinEdgesResult;
use crate::{EngineError, Result, Session};

const CMD: &str = "scan.join_edges";

/// Edges held one way by hand, each by its two ends.
type Ends = Vec<(Vec3, Vec3)>;

/// The scan a face between was fitted to (`None` with none in the design: it spans smoothly from
/// edge to edge), what was made, and how far the new face is from the scan under it, root mean
/// square and largest.
#[derive(Clone, Debug)]
pub struct Between {
    pub scan: Option<String>,
    pub made: Joined,
    pub off: Option<(f64, f64)>,
}

/// `faces` with a face between the open edges `a` and `b`, fitted to the scan `body` (or the selected
/// or only one) where some lies between them within `reach` (default: a quarter of how far apart
/// they are). `mirror`: the plane the faces are kept a mirror image in, and how near it a point is
/// put onto it.
pub fn face_between(
    s: &Session,
    body: Option<&str>,
    faces: &[NurbsSurface],
    [a, b]: [Edge; 2],
    mirror: Option<(MirrorPlane, f64)>,
    reach: Option<f64>,
) -> Result<Between> {
    let on = match super::curve::projector(s, body, CMD) {
        Ok(on) => Some(on),
        Err(e) if body.is_some() => return Err(e),
        Err(_) => None,
    };
    let reach = reach.unwrap_or_else(|| solidcraft_scan::join::BETWEEN * apart(faces, a, b).unwrap_or(0.0));
    let follow = on.as_ref().map(|(_, on)| Follow::new(on, faces, &[a, b]));
    let made = solidcraft_scan::join::face_between(faces, a, b, mirror, under(follow.as_ref(), reach)).map_err(|e| bad(CMD, e.to_string()))?;
    let off = follow.as_ref().and_then(|f| f.off_under(made.added.and_then(|n| made.faces.get(n)), reach));
    Ok(Between { scan: on.map(|(scan, _)| scan), made, off })
}

/// Places put on the scan `follow` holds, within `reach`: none without one.
fn under<'f>(follow: Option<&'f Follow>, reach: f64) -> impl Fn(&[Vec3], Option<Vec3>) -> Vec<Option<Vec3>> + 'f {
    move |ps, along| ps.iter().map(|p| follow.and_then(|f| f.under(*p, along, reach))).collect()
}

/// `faces` with the open edge `a` put on the open edge `b`: one shared edge from then on, `a`'s face
/// stretched over to it on the scan `body` (or the selected or only one), the faces held tangent across it where they go on from each other within
/// [`network::CONTINUES_DEGREES`] (else it is left a crease) and fitted to `scan` (the scan's points
/// near them) next to it. `keep_creases` and `keep_smooths` are the edges held by hand so far. What was
/// made, and the edges held smooth.
pub fn edge_onto(
    s: &Session,
    body: Option<&str>,
    faces: &[NurbsSurface],
    [a, b]: [Edge; 2],
    mirror: Option<(MirrorPlane, f64)>,
    scan: &[Vec3],
    keep_creases: &[(Vec3, Vec3)],
    keep_smooths: &[(Vec3, Vec3)],
) -> Result<(Joined, Ends)> {
    let refused = |e: String| bad(CMD, e);
    let mut made = {
        let on = super::curve::projector(s, body, CMD).ok();
        let follow = on.as_ref().map(|(_, on)| Follow::new(on, faces, &[a, b]));
        let reach = solidcraft_scan::join::BETWEEN * apart(faces, a, b).unwrap_or(0.0);
        solidcraft_scan::join::edge_onto(faces, a, b, mirror, under(follow.as_ref(), reach))
    }
    .map_err(|e| refused(e.to_string()))?;
    let reach = made.faces.iter().map(default_reach).fold(1.0, f64::max);
    let tolerance = network::ends_tolerance(&made.faces);
    let mut smooths = keep_smooths.to_vec();
    let mut joins = network::joins_keeping(&made.faces, keep_creases, &smooths, tolerance).map_err(|e| refused(e.to_string()))?;
    for &(p, q) in &made.sewn {
        let Some(seam) = network::seam_between(&made.faces, &joins, p, q, tolerance) else { continue };
        if joins.seams.get(seam).is_none_or(|s| network::seam_angle(&made.faces, s) > network::CONTINUES_DEGREES) {
            continue;
        }
        joins = network::with_tangency(&made.faces, &joins, seam);
        // The edge itself stays where it was put; the rows beside it settle.
        let mut held = vec![false; joins.len()];
        if let Some(s) = joins.seams.get(seam) {
            for p in joins.side(&made.faces, s.a, s.a_side) {
                if let Some(h) = held.get_mut(p) {
                    *h = true;
                }
            }
        }
        if let Some(next) = network::refit_near_seam(&made.faces, &joins, seam, scan, reach, &held) {
            made.faces = next;
        }
        smooths.push((p, q));
    }
    if let Some((plane, _)) = mirror.filter(|_| made.mirrored) {
        match symmetric::made_exact(&made.faces, plane, reach) {
            Some(exact) => made.faces = exact,
            None => made.mirrored = false,
        }
    }
    Ok((made, smooths))
}

/// The scan's points near `faces` (the scan `body`, or the selected or only one); none without one.
pub fn points_near(s: &Session, body: Option<&str>, faces: &[NurbsSurface]) -> Vec<Vec3> {
    shade(s, body, faces, CMD).map(|(_, sh)| sh.points.iter().map(|u| u.at).collect()).unwrap_or_default()
}

pub(super) fn join_edges(s: &mut Session, p: &Value) -> Result<Value> {
    let between = match crate::params::str_(p, "how").unwrap_or("face") {
        "face" => true,
        "together" => false,
        other => return Err(bad(CMD, format!("`how` must be face or together, not `{other}`"))),
    };
    let reach = match crate::params::expr(p, "reach") {
        Some(_) => Some(super::length(s, p, "reach", 1.0, CMD)?),
        None => None,
    };
    let target = editable(s, crate::params::str_(p, "surface"), CMD)?;
    let before = joins_for(s, &target, &target.faces, CMD)?;
    let at = p.get("edges").and_then(Value::as_array).filter(|l| l.len() == 2);
    let at = at.ok_or_else(|| bad(CMD, "`edges` must be two points [x, y, z], one on each of the open edges to join"))?;
    let edge = |v: &Value| super::free_form::open_edge_near(&target.faces, &before, v, CMD);
    let edges = match at.as_slice() {
        [a, b] => [edge(a)?, edge(b)?],
        _ => return Err(bad(CMD, "`edges` must be two points")),
    };
    let gap = apart(&target.faces, edges[0], edges[1]).unwrap_or(0.0);
    let (pairs, symmetry) = edit_pairs(s, &target, &before, p, CMD)?;
    let plane = pairs.as_ref().map(|pairs| pairs.plane);
    let body = crate::params::str_(p, "body");
    let near = target.faces.iter().map(default_reach).fold(1.0, f64::max);
    let mirror = plane.map(|pl| (pl, near));
    let (scan, made, off, joins) = if between {
        let Between { scan, made, off } = face_between(s, body, &target.faces, edges, mirror, reach)?;
        let joins = joins_for(s, &target, &made.faces, CMD)?;
        (scan, made, off, joins)
    } else {
        let k = kept(s, &target);
        let scan = points_near(s, body, &target.faces);
        let (made, smooths) = edge_onto(s, body, &target.faces, edges, mirror, &scan, &k.creases, &k.smooths)?;
        let joins = network::joins_keeping(&made.faces, &k.creases, &smooths, network::ends_tolerance(&made.faces));
        (None, made, None, joins.map_err(|e| bad(CMD, e.to_string()))?)
    };
    let symmetry = if plane.is_some() && !made.mirrored { Some(None) } else { symmetry };
    write_faces(s, &target, &made.faces, CMD)?;
    keep(s, &target, &made.faces, &joins, symmetry);
    let reply = ScanJoinEdgesResult {
        surface: target.body,
        faces: made.faces.len(),
        added: made.added,
        twins: made.added.map_or(0, |_| made.faces.len().saturating_sub(target.faces.len() + 1)),
        sewn: made.sewn.len(),
        gap,
        body: scan,
        rms: off.map(|f| f.0),
        max: off.map(|f| f.1),
        kink: network::worst_kink(&made.faces, &joins),
        irregular: joins.irregular().count(),
        feature: target.feature,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}
