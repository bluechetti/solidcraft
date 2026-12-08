//! A run of a scan's section as lines and arcs (SurfaceCraft's chain fitter, a sketch read off a
//! section): the run is cut where its curvature changes, each piece fitted by least squares
//! as a line or a circle, neighbours one line or circle fits joined, and each end put where its fit
//! meets the next one's. A piece averages its points, so the scan's noise does not stay in what it
//! makes, and a corner is where its two sides meet.
//!
//! A closed run starts where its curvature changes most (a corner, or where a line meets an arc),
//! so its seam falls on a joint; a closed run one circle fits is that circle.

use std::f64::consts::TAU;

use solidcore_record::Vec2;
use solidcraft_geom::prelude::*;

/// The most of a turn one arc may sweep: the rest of a whole loop is a second arc.
const MOST_SWEEP: f64 = 0.86 * TAU;

/// A line or an arc of the chain, end to end with the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece {
    Line {
        from: Vec2,
        to: Vec2,
    },
    /// Round `center` from `from` to `to`, counter-clockwise when `ccw`.
    Arc {
        center: Vec2,
        radius: f64,
        from: Vec2,
        to: Vec2,
        ccw: bool,
    },
}

impl Piece {
    pub fn from(&self) -> Vec2 {
        match *self {
            Piece::Line { from, .. } | Piece::Arc { from, .. } => from,
        }
    }

    pub fn to(&self) -> Vec2 {
        match *self {
            Piece::Line { to, .. } | Piece::Arc { to, .. } => to,
        }
    }

    /// The way it runs at its start (`at_end` false) or its end, unit.
    pub fn direction(&self, at_end: bool) -> Option<Vec2> {
        match *self {
            Piece::Line { from, to } => (to - from).normalized(),
            Piece::Arc { center, from, to, ccw, .. } => {
                let radial = if at_end { to - center } else { from - center };
                let along = radial.perp();
                (if ccw { along } else { -along }).normalized()
            }
        }
    }
}

/// What a whole closed run is: a circle, or a chain of pieces.
#[derive(Clone, Debug, PartialEq)]
pub enum Outline {
    Circle { center: Vec2, radius: f64 },
    Chain(Vec<Piece>),
}

/// A line or a circle fitted to a run of points.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fit {
    Line { point: Vec2, direction: Vec2 },
    Circle { center: Vec2, radius: f64 },
}

impl Fit {
    fn distance(self, p: Vec2) -> f64 {
        match self {
            Fit::Line { point, direction } => (p - point).cross(direction).abs(),
            Fit::Circle { center, radius } => (p.dist(center) - radius).abs(),
        }
    }

    fn nearest(self, p: Vec2) -> Vec2 {
        match self {
            Fit::Line { point, direction } => point + direction * (p - point).dot(direction),
            Fit::Circle { center, radius } => center + (p - center).normalized().unwrap_or(Vec2::new(1.0, 0.0)) * radius,
        }
    }
}

/// A run of the points `from..=to` and the fit that holds it.
#[derive(Clone, Copy, Debug)]
struct Span {
    from: usize,
    to: usize,
    fit: Fit,
    /// The farthest of its points from the fit.
    off: f64,
}

fn det3(m: &[[f64; 3]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// The total least-squares line through `points`, and the farthest of them from it, if they run
/// along it one after another (going back by no more than the tolerance allows).
fn line_fit(points: &[Vec2], tolerance: f64) -> Option<(Fit, f64)> {
    let n = points.len() as f64;
    let mean = points.iter().fold(Vec2::new(0.0, 0.0), |s, p| s + *p) / n;
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for p in points {
        let d = *p - mean;
        xx += d.x * d.x;
        xy += d.x * d.y;
        yy += d.y * d.y;
    }
    // The way the points spread most: the larger eigenvector of their scatter.
    let mut direction = Vec2::from_angle(0.5 * (2.0 * xy).atan2(xx - yy));
    if direction.dot(points[points.len() - 1] - points[0]) < 0.0 {
        direction = -direction;
    }
    let line = Fit::Line { point: mean, direction };
    let (mut last, mut off) = (f64::NEG_INFINITY, 0.0f64);
    for p in points {
        let along = (*p - mean).dot(direction);
        if !(along >= last - 3.0 * tolerance) {
            return None;
        }
        last = last.max(along);
        off = off.max(line.distance(*p));
    }
    Some((line, off))
}

/// The circle that fits `points` best: an algebraic fit (Kåsa), then Gauss–Newton on the
/// distances themselves, which the algebraic fit leans small on a short noisy arc.
pub(crate) fn best_circle(points: &[Vec2], tolerance: f64) -> Option<(Vec2, f64)> {
    if points.len() < 3 {
        return None;
    }
    let n = points.len() as f64;
    let mean = points.iter().fold(Vec2::new(0.0, 0.0), |s, p| s + *p) / n;
    // x² + y² + D x + E y + F = 0 in least squares, about the mean.
    let (mut normal, mut right) = ([[0.0f64; 3]; 3], [0.0f64; 3]);
    for p in points {
        let d = *p - mean;
        let row = [d.x, d.y, 1.0];
        for i in 0..3 {
            for j in 0..3 {
                normal[i][j] += row[i] * row[j];
            }
            right[i] -= row[i] * d.len2();
        }
    }
    if !(det3(&normal).abs() > 1e-18 * n.powi(3)) {
        return None;
    }
    let [d, e, f] = crate::symmetry::solve3(&normal, right)?;
    let mut center = Vec2::new(-d / 2.0, -e / 2.0);
    let mut radius = (center.len2() - f).max(0.0).sqrt();
    center += mean;
    for _ in 0..8 {
        let (mut jtj, mut jtr) = ([[0.0f64; 3]; 3], [0.0f64; 3]);
        for p in points {
            let d = *p - center;
            let length = d.len().max(1e-300);
            let row = [-d.x / length, -d.y / length, -1.0];
            let residual = length - radius;
            for i in 0..3 {
                for j in 0..3 {
                    jtj[i][j] += row[i] * row[j];
                }
                jtr[i] += row[i] * residual;
            }
        }
        let Some(step) = crate::symmetry::solve3(&jtj, jtr) else { break };
        center -= Vec2::new(step[0], step[1]);
        radius -= step[2];
        if (step[0] * step[0] + step[1] * step[1] + step[2] * step[2]).sqrt() < 1e-12 * radius.abs().max(1.0) {
            break;
        }
    }
    let extent = points.iter().map(|p| p.dist(points[0])).fold(points[0].dist(points[points.len() - 1]), f64::max);
    (radius.is_finite() && radius > 0.0 && radius < 1000.0 * extent.max(tolerance)).then_some((center, radius))
}

/// An arc bends at least this many tolerances away from its chord at its middle (its sagitta).
/// One that bends less lies within the tolerance of a line, and is a line: a run that failed as a
/// line by a hair and passed as a circle of a huge radius was drawn as an arc (a CAD mesh's
/// straight sides, each run a facet or two into the round at its end, came out as arcs of r 787,
/// 808 and 3,366 mm bending 0.06 mm: scan audit of 2026-12-02). The line is tested first, by the
/// farthest of the points from their least-squares line, which for an arc is two thirds of its
/// sagitta: a line holds every arc of up to 1.5 tolerances of bend, so none falls between the two
/// rules. (Tested by half the range of the points across the line, a line holds an arc of two
/// tolerances and the rule here would be 2; that line sits midway between its farthest points,
/// not through their middle, and a silhouette traced in steps came out a hair past its tolerance.)
const ARC_SAGITTAS: f64 = 1.5;

/// An arc's radius is at most this many times its chord: past that it turns under 1.2° from end
/// to end, a line to any use a sketch has for it, whatever the tolerance.
const MOST_RADIUS_CHORDS: f64 = 50.0;

/// Whether a circle of `radius` swept through `swept` radians by a run is an arc and not a line
/// drawn round: its sagitta over the run above [`ARC_SAGITTAS`] tolerances and its radius within
/// [`MOST_RADIUS_CHORDS`] chords.
fn bends(radius: f64, swept: f64, tolerance: f64) -> bool {
    if swept >= std::f64::consts::PI {
        return true;
    }
    // r (1 - cos(swept / 2)), written so that a huge radius does not cancel.
    let sagitta = 2.0 * radius * (0.25 * swept).sin().powi(2);
    let chord = 2.0 * radius * (0.5 * swept).sin();
    sagitta > ARC_SAGITTAS * tolerance && radius <= MOST_RADIUS_CHORDS * chord
}

/// The area a closed run of points encloses, either way round.
fn enclosed(points: &[Vec2]) -> f64 {
    let n = points.len();
    (0..n).map(|k| points[k].cross(points[(k + 1) % n])).sum::<f64>().abs() / 2.0
}

/// Which way the points go round `center`: +1 counter-clockwise.
fn turn(points: &[Vec2], center: Vec2) -> f64 {
    points.windows(2).map(|w| (w[0] - center).cross(w[1] - center)).sum::<f64>().signum()
}

/// [`best_circle`], if the points run round it in order by less than [`MOST_SWEEP`], it
/// [`bends`] as an arc does, and the points lie closely enough along it to show it.
fn circle_fit(points: &[Vec2], tolerance: f64) -> Option<(Fit, f64)> {
    let (center, radius) = best_circle(points, tolerance)?;
    let way = turn(points, center);
    let start = (points[0] - center).angle();
    let slack = 3.0 * tolerance / radius;
    let (mut last, mut swept) = (0.0f64, 0.0f64);
    for p in points {
        let along = (way * ((*p - center).angle() - start)).rem_euclid(TAU);
        // Just behind the start reads as nearly a whole turn.
        let along = if along > TAU - slack { along - TAU } else { along };
        if !(along >= last - slack) {
            return None;
        }
        last = last.max(along);
        swept = swept.max(along);
    }
    if !(swept < MOST_SWEEP) || !bends(radius, swept, tolerance) {
        return None;
    }
    // The points show the arc only where they are: between two of them the arc stands off their
    // chord by the chord's own sagitta, and where that is more than the tolerance nothing says
    // the run is round there. A span from a round on across a straight side to the next round
    // (a mesh's side is two or three points 20 mm apart) fitted a circle through the side's ends
    // and the rounds' first points, bulging half a millimetre off the side between them. Such a
    // run is not one arc: the span ends at the side.
    let widest = points.windows(2).map(|w| w[0].dist(w[1])).fold(0.0, f64::max);
    if widest * widest > 8.0 * radius * tolerance {
        return None;
    }
    let circle = Fit::Circle { center, radius };
    Some((circle, points.iter().map(|p| circle.distance(*p)).fold(0.0, f64::max)))
}

/// Whether `run` turns sharply at a point between two long chords: a corner, which no arc
/// holds, however well a circle fits so few points (three points always fit one). A CAD mesh's
/// cut has a point or two along each side, and its corners were rounded into arcs: an L bracket's
/// became a half circle of r 7.6 (2026-11-29). A dense scan's chords are shorter than the
/// tolerance, and are not asked.
fn cornered(run: &[Vec2], tolerance: f64) -> bool {
    run.windows(3).any(|w| {
        let (a, b) = (w[1] - w[0], w[2] - w[1]);
        let (la, lb) = (a.len(), b.len());
        la > 2.0 * tolerance && lb > 2.0 * tolerance && a.dot(b) < ARC_TURN.cos() * la * lb
    })
}

/// An arc's points turn at most this much from one long chord to the next.
const ARC_TURN: f64 = 45.0 * std::f64::consts::PI / 180.0;

/// The run `from..=to` as a line if one holds it within `tolerance`, else as an arc if a circle
/// does and the run bends as an arc does ([`bends`]) with no corner in it. Neither: the run is
/// more than one piece, and [`longest`] ends the span where the line still held, which on a side
/// running into a round is the corner.
fn fitted(points: &[Vec2], from: usize, to: usize, tolerance: f64) -> Option<Span> {
    let run = &points[from..=to];
    if run.len() == 2 {
        let direction = (run[1] - run[0]).normalized()?;
        return Some(Span { from, to, fit: Fit::Line { point: run[0], direction }, off: 0.0 });
    }
    let line = line_fit(run, tolerance).filter(|(_, off)| *off <= tolerance);
    let (fit, off) = line.or_else(|| circle_fit(run, tolerance).filter(|(_, off)| *off <= tolerance && !cornered(run, tolerance)))?;
    Some(Span { from, to, fit, off })
}

/// The longest run from `from` one fit holds: doubling, then halving back.
fn longest(points: &[Vec2], from: usize, tolerance: f64) -> Option<Span> {
    let last = points.len() - 1;
    let mut good = fitted(points, from, from + 1, tolerance)?;
    let (mut step, mut bad) = (2, None);
    while good.to < last {
        let to = (from + step).min(last);
        match fitted(points, from, to, tolerance) {
            Some(span) => good = span,
            None => {
                bad = Some(to);
                break;
            }
        }
        step *= 2;
    }
    if let Some(mut bad) = bad {
        while bad - good.to > 1 {
            let middle = good.to + (bad - good.to) / 2;
            match fitted(points, from, middle, tolerance) {
                Some(span) => good = span,
                None => bad = middle,
            }
        }
    }
    Some(good)
}

/// Where a closed run of `points` starts: where its curvature changes most.
fn seam(points: &[Vec2]) -> usize {
    let n = points.len();
    let reach = 3.max(n / 60).min(n / 4).max(1);
    let k: Vec<f64> = (0..n)
        .map(|i| {
            let window: Vec<Vec2> = (0..=2 * reach).map(|j| points[(i + n + j - reach) % n]).collect();
            match best_circle(&window, f64::INFINITY) {
                Some((center, radius)) => turn(&window, center) / radius,
                None => 0.0,
            }
        })
        .collect();
    let change = |i: usize| (k[(i + reach) % n] - k[(i + n - reach) % n]).abs() + k[i].abs() * 1e-3;
    (0..n).max_by(|&a, &b| change(a).total_cmp(&change(b))).unwrap_or(0)
}

/// The sine of the angle under which a line or circle meeting a circle is taken to touch it, not
/// cross it: there the crossing runs off along the two, and the place they touch is the joint.
const TOUCHING: f64 = 0.25;

/// Where two fits beside each other meet, near `at` where the points pass from one to the other:
/// where they touch or cross, else where they come nearest.
fn joint(a: Fit, b: Fit, at: Vec2, near: f64) -> Vec2 {
    let crossings: Vec<Vec2> = match (a, b) {
        (Fit::Line { point: p, direction: u }, Fit::Line { point: q, direction: v }) => {
            let across = u.cross(v);
            if across.abs() > 0.5f64.to_radians().sin() { vec![p + u * ((q - p).cross(v) / across)] } else { Vec::new() }
        }
        (Fit::Line { point, direction }, Fit::Circle { center, radius }) | (Fit::Circle { center, radius }, Fit::Line { point, direction }) => {
            let foot = point + direction * (center - point).dot(direction);
            let half = radius * radius - foot.dist(center).powi(2);
            if half >= 0.0 && half.sqrt() > TOUCHING * radius {
                vec![foot - direction * half.sqrt(), foot + direction * half.sqrt()]
            } else {
                vec![foot]
            }
        }
        (Fit::Circle { center: c, radius: r }, Fit::Circle { center: d, radius: s }) => {
            let apart = c.dist(d);
            if apart > 1e-12 {
                let along = (apart * apart + r * r - s * s) / (2.0 * apart);
                let axis = (d - c) / apart;
                let base = c + axis * along;
                let half = r * r - along * along;
                if half >= 0.0 && half.sqrt() > TOUCHING * r.min(s) {
                    vec![base - axis.perp() * half.sqrt(), base + axis.perp() * half.sqrt()]
                } else {
                    // Touching: on the line through the centres, on the first circle, the joint's side.
                    let side = if (at - c).dot(axis) >= 0.0 { axis } else { -axis };
                    vec![c + side * r]
                }
            } else {
                Vec::new()
            }
        }
    };
    crossings
        .into_iter()
        .filter(|p| p.dist(at) <= near)
        .min_by(|p, q| p.dist(at).total_cmp(&q.dist(at)))
        .unwrap_or_else(|| (a.nearest(at) + b.nearest(at)) / 2.0)
}

/// A circle held tangent to a line may be this many times larger or smaller than the one fitted
/// freely: past that it is another shape than the points showed.
const TANGENT_RESIZE: f64 = 2.0;

/// The rounds of the chain made tangent to the straight sides they run into, where the scan
/// allows it: each arc beside a line is fitted again as a circle that touches the line (both
/// lines, for a round between two sides), and takes that circle where every point of its run is
/// still within `tolerance` of it. A round is drawn tangent to its sides; fitted on its own few
/// points it meets them a few degrees off, a corner no designer drew and one a drafted wall
/// cannot be built through (a cast flange, 2026-12-08: ten drafted loops of nineteen built
/// square for it). Where the scan does not allow it the corner stays.
fn tangent_arcs(spans: &mut [Span], points: &[Vec2], closed: bool, tolerance: f64) {
    let n = spans.len();
    for k in 0..n {
        let Fit::Circle { center, radius } = spans[k].fit else { continue };
        let line = |j: Option<usize>| match j.and_then(|j| spans.get(j)).map(|s| s.fit) {
            Some(Fit::Line { point, direction }) => Some((point, direction)),
            _ => None,
        };
        let around = closed && n > 2;
        let before = if k > 0 { Some(k - 1) } else { around.then(|| n - 1) };
        let after = if k + 1 < n { Some(k + 1) } else { around.then_some(0) };
        let Some(run) = points.get(spans[k].from..=spans[k].to) else { continue };
        let taken = |fit: Option<(Vec2, f64)>| {
            let (c, r) = fit?;
            let sound = c.x.is_finite() && c.y.is_finite() && r.is_finite() && r >= radius / TANGENT_RESIZE && r <= radius * TANGENT_RESIZE;
            let off = run.iter().map(|p| (p.dist(c) - r).abs()).fold(0.0, f64::max);
            (sound && off <= tolerance).then_some((c, r, off))
        };
        let (a, b) = (line(before), line(after));
        let both = a.zip(b).and_then(|(a, b)| taken(touching_two(run, a, b, center, radius)));
        let one =
            || a.and_then(|a| taken(touching_one(run, a, center, radius))).or_else(|| b.and_then(|b| taken(touching_one(run, b, center, radius))));
        if let Some((c, r, off)) = both.or_else(one) {
            spans[k].fit = Fit::Circle { center: c, radius: r };
            spans[k].off = off;
        }
    }
}

/// Rounds of Gauss–Newton a tangent circle settles in.
const TANGENT_ROUNDS: usize = 20;

/// The circle touching the line `(point, direction)` on the side `center` is, that fits `run`
/// best: its touch point along the line and its radius settled from `center` and `radius`.
fn touching_one(run: &[Vec2], (point, direction): (Vec2, Vec2), center: Vec2, radius: f64) -> Option<(Vec2, f64)> {
    let normal = direction.perp();
    let side = (center - point).dot(normal);
    let normal = if side >= 0.0 { normal } else { -normal };
    let (mut along, mut r) = ((center - point).dot(direction), radius);
    for _ in 0..TANGENT_ROUNDS {
        let c = point + direction * along + normal * r;
        let (mut aa, mut ab, mut bb, mut fa, mut fb) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for p in run {
            let q = *p - c;
            let len = q.len();
            if !(len > 1e-12) {
                continue;
            }
            let (f, ja, jb) = (len - r, -q.dot(direction) / len, -q.dot(normal) / len - 1.0);
            aa += ja * ja;
            ab += ja * jb;
            bb += jb * jb;
            fa += ja * f;
            fb += jb * f;
        }
        let det = aa * bb - ab * ab;
        if !(det.abs() > 1e-12) {
            return None;
        }
        let (da, db) = ((bb * fa - ab * fb) / det, (aa * fb - ab * fa) / det);
        along -= da;
        r -= db;
        if !(r > 0.0) || !along.is_finite() {
            return None;
        }
        if da.abs() + db.abs() < 1e-12 {
            break;
        }
    }
    Some((point + direction * along + normal * r, r))
}

/// The circle touching both lines, in the corner between them `center` is in, that fits `run`
/// best: its radius settled from `radius` (between parallel lines, a slot's end, its place
/// along them: its radius is half their distance apart).
fn touching_two(run: &[Vec2], (p1, u1): (Vec2, Vec2), (p2, u2): (Vec2, Vec2), center: Vec2, radius: f64) -> Option<(Vec2, f64)> {
    let facing = |p: Vec2, u: Vec2| {
        let n = u.perp();
        if (center - p).dot(n) >= 0.0 { n } else { -n }
    };
    let (n1, n2) = (facing(p1, u1), facing(p2, u2));
    let across = u1.cross(u2);
    if across.abs() < 1.0f64.to_radians().sin() {
        // Parallel: between them, or not at all.
        let gap = (p2 - p1).dot(n1);
        if !(gap > 0.0) || n1.dot(n2) > 0.0 {
            return None;
        }
        let (r, base) = (gap / 2.0, p1 + n1 * (gap / 2.0));
        let mut along = (center - base).dot(u1);
        for _ in 0..TANGENT_ROUNDS {
            let c = base + u1 * along;
            let (mut jj, mut jf) = (0.0, 0.0);
            for p in run {
                let q = *p - c;
                let len = q.len();
                if len > 1e-12 {
                    let j = -q.dot(u1) / len;
                    jj += j * j;
                    jf += j * (len - r);
                }
            }
            if !(jj > 1e-12) {
                return None;
            }
            along -= jf / jj;
            if (jf / jj).abs() < 1e-12 {
                break;
            }
        }
        return along.is_finite().then(|| (base + u1 * along, r));
    }
    // The corner, and the way the centre runs from it as the radius grows: a radius from each line.
    let corner = p1 + u1 * ((p2 - p1).cross(u2) / across);
    let det = n1.cross(n2);
    if !(det.abs() > 1e-12) {
        return None;
    }
    let way = Vec2::new((n2.y - n1.y) / det, (n1.x - n2.x) / det);
    let mut r = radius;
    for _ in 0..TANGENT_ROUNDS {
        let c = corner + way * r;
        let (mut jj, mut jf) = (0.0, 0.0);
        for p in run {
            let q = *p - c;
            let len = q.len();
            if len > 1e-12 {
                let j = -q.dot(way) / len - 1.0;
                jj += j * j;
                jf += j * (len - r);
            }
        }
        if !(jj > 1e-12) {
            return None;
        }
        r -= jf / jj;
        if !(r > 0.0) {
            return None;
        }
        if (jf / jj).abs() < 1e-12 {
            break;
        }
    }
    Some((corner + way * r, r))
}

/// The span made a piece from `from` to `to`: a line, or the arc round its circle's centre moved
/// square onto the chord between them, the way its points go round.
fn piece(span: &Span, points: &[Vec2], from: Vec2, to: Vec2) -> Piece {
    match span.fit {
        Fit::Line { .. } => Piece::Line { from, to },
        Fit::Circle { center, .. } => {
            let middle = (from + to) / 2.0;
            let square = (to - from).perp().normalized().unwrap_or(Vec2::new(0.0, 1.0));
            let center = middle + square * (center - middle).dot(square);
            let run = &points[span.from..=span.to];
            let ccw = turn(run, center) >= 0.0;
            // The ends are the joints with the neighbours' fits, moved off the span's own points.
            // On a short span they can pass each other: the arc from one to the other the way its
            // points turn then runs nearly the whole circle round (a 0.004 mm speck of a cast
            // flange's outline drawn as a 260 mm circle, 2026-11-29). Such a span is the line
            // between its ends.
            let way = if ccw { 1.0 } else { -1.0 };
            let sweep = |a: Vec2, b: Vec2| (way * ((b - center).angle() - (a - center).angle())).rem_euclid(TAU);
            let (first, last) = (run[0], run[run.len() - 1]);
            if sweep(from, to) > sweep(first, last) + 0.5 * TAU {
                return Piece::Line { from, to };
            }
            Piece::Arc { center, radius: center.dist(from), from, to, ccw }
        }
    }
}

/// `raw`, a run of points in order, as the lines between them: each point a corner, except those
/// within `tolerance` of the line through their neighbours. For a cut too sparse to tell noise
/// from shape (a clean CAD mesh's few vertices), where a circle through three or four points
/// always fits and would round a rectangle's corners. `None` for fewer than two points.
pub fn polyline(raw: &[Vec2], closed: bool, tolerance: f64) -> Option<Outline> {
    // Points within the tolerance of the one before are one: a section near a face's edge has
    // points a hair from each corner, which would otherwise hide it from the collinearity test.
    let mut points: Vec<Vec2> = Vec::new();
    for &p in raw {
        if p.x.is_finite() && p.y.is_finite() && points.last().is_none_or(|l: &Vec2| l.dist(p) > tolerance) {
            points.push(p);
        }
    }
    if closed && points.len() > 1 && points[0].dist(points[points.len() - 1]) <= tolerance {
        points.pop();
    }
    if points.len() < 2 || (closed && points.len() < 3) {
        return None;
    }
    let off = |a: Vec2, p: Vec2, b: Vec2| {
        let ab = b - a;
        let len = ab.len();
        if len > 0.0 { ((p - a).cross(ab) / len).abs() } else { f64::INFINITY }
    };
    // Corners only: drop a point that lies on its neighbours' line.
    let n = points.len();
    let keep: Vec<Vec2> = (0..n)
        .filter(|&i| !closed && (i == 0 || i + 1 == n) || off(points[(i + n - 1) % n], points[i], points[(i + 1) % n]) > tolerance)
        .map(|i| points[i])
        .collect();
    if keep.len() < 2 || (closed && keep.len() < 3) {
        return None;
    }
    let mut pieces: Vec<Piece> = keep.windows(2).map(|w| Piece::Line { from: w[0], to: w[1] }).collect();
    if closed {
        pieces.push(Piece::Line { from: keep[keep.len() - 1], to: keep[0] });
    }
    Some(Outline::Chain(pieces))
}

/// `points`, a run in order, as spans: each the longest one fit holds from where the one before
/// ended, neighbours one fit holds joined, and each joint moved to where its two sides fit best.
fn spans_of(points: &[Vec2], tolerance: f64) -> Option<Vec<Span>> {
    let last = points.len() - 1;
    // Each span the longest one fit holds, from where the one before ended.
    let mut spans = vec![longest(points, 0, tolerance)?];
    while spans[spans.len() - 1].to < last {
        let next = longest(points, spans[spans.len() - 1].to, tolerance)?;
        spans.push(next);
    }
    // Neighbours one fit holds are one; each joint moved to where the two sides fit best.
    for _ in 0..3 {
        let mut k = 0;
        while k + 1 < spans.len() {
            if let Some(joined) = fitted(points, spans[k].from, spans[k + 1].to, tolerance) {
                spans[k] = joined;
                spans.remove(k + 1);
            } else {
                k += 1;
            }
        }
        let mut moved = false;
        for k in 0..spans.len().saturating_sub(1) {
            let (a, b) = (spans[k], spans[k + 1]);
            let reach = 3.max((a.to - a.from).min(b.to - b.from) / 3);
            let (lowest, highest) = ((a.from + 1).max(a.to.saturating_sub(reach)), (b.to - 1).min(a.to + reach));
            let mut best = (a.off.max(b.off), a, b);
            for at in lowest..=highest {
                if at == a.to {
                    continue;
                }
                if let (Some(first), Some(second)) = (fitted(points, a.from, at, tolerance), fitted(points, at, b.to, tolerance))
                    && first.off.max(second.off) < best.0 - 1e-12
                {
                    best = (first.off.max(second.off), first, second);
                }
            }
            if best.1.to != a.to {
                (spans[k], spans[k + 1]) = (best.1, best.2);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    Some(spans)
}

/// `raw`, a run of points in order, as lines and arcs each within `tolerance` of its points, end
/// to end (a closed run ends where it starts; one a circle fits is that circle). `None` for fewer
/// than three points.
pub fn chain(raw: &[Vec2], closed: bool, tolerance: f64) -> Option<Outline> {
    let mut points: Vec<Vec2> = Vec::new();
    for &p in raw {
        if p.x.is_finite() && p.y.is_finite() && points.last().is_none_or(|l: &Vec2| l.dist(p) > 1e-6) {
            points.push(p);
        }
    }
    if closed && points.len() > 1 && points[0].dist(points[points.len() - 1]) <= 1e-6 {
        points.pop();
    }
    if points.len() < 3 || !(tolerance > 0.0) {
        return None;
    }
    if closed {
        // A whole circle only where the run also goes round it: a thin sliver cut where a plane
        // grazes a lip lies within the tolerance of circles of many radii, but holds next to none
        // of their area (a car wheel's lip, 2026-11-29: two slivers drawn as circles of r 65 and 34
        // beside the wheel, extruded as discs).
        if let Some((center, radius)) = best_circle(&points, tolerance)
            && points.iter().all(|p| (p.dist(center) - radius).abs() <= tolerance)
            && (enclosed(&points) - std::f64::consts::PI * radius * radius).abs() <= 2.0 * TAU * radius * tolerance
        {
            return Some(Outline::Circle { center, radius });
        }
        let start = seam(&points);
        points.rotate_left(start);
        points.push(points[0]);
    }
    let mut spans = spans_of(&points, tolerance)?;
    // A closed run's seam was put where its curvature changes most, by a look at a few points
    // either side, and can be a point or two off the joint it stands for: the span that ends
    // there then runs that far into its neighbour, and no joint is moved across the seam (a
    // rounded rectangle's side ended a point into the round, tilted 0.03 mm). The run is begun
    // again at its first joint, which has been put where its two sides fit best, so the old seam
    // is a joint like the others.
    if closed && spans.len() >= 2 && spans[0].to > 0 && spans[0].to < points.len() - 1 {
        let mut again: Vec<Vec2> = points[..points.len() - 1].to_vec();
        again.rotate_left(spans[0].to);
        again.push(again[0]);
        if let Some(better) = spans_of(&again, tolerance) {
            (points, spans) = (again, better);
        }
    }
    // A closed run's last and first spans may be one across the seam.
    if closed && spans.len() > 2 {
        let (first, final_span) = (spans[0], spans[spans.len() - 1]);
        let mut across: Vec<Vec2> = points[final_span.from..].to_vec();
        across.extend_from_slice(&points[1..=first.to]);
        if let Some(joined) = fitted(&across, 0, across.len() - 1, tolerance) {
            let count = points.len() - 1;
            let mut rotated: Vec<Vec2> = points[final_span.from..count].to_vec();
            rotated.extend_from_slice(&points[..final_span.from]);
            rotated.push(rotated[0]);
            let shift = count - final_span.from;
            let mut again = vec![Span { from: 0, to: first.to + shift, ..joined }];
            again.extend(spans[1..spans.len() - 1].iter().map(|r| Span { from: r.from + shift, to: r.to + shift, ..*r }));
            points = rotated;
            spans = again;
        }
    }
    if closed && spans.len() == 1 {
        return None;
    }
    tangent_arcs(&mut spans, &points, closed, tolerance);
    // Each joint where the fits either side meet; an open chain's ends where its first and last
    // points fall on their fits.
    let near = |r: &Span| points[r.from].dist(points[r.to]).max(4.0 * tolerance);
    let joints: Vec<Vec2> = (0..spans.len() - 1)
        .map(|k| joint(spans[k].fit, spans[k + 1].fit, points[spans[k].to], near(&spans[k]).min(near(&spans[k + 1])) / 2.0))
        .collect();
    let (start, end) = if closed {
        let seam = joint(spans[spans.len() - 1].fit, spans[0].fit, points[0], near(&spans[0]).min(near(&spans[spans.len() - 1])) / 2.0);
        (seam, seam)
    } else {
        (spans[0].fit.nearest(points[0]), spans[spans.len() - 1].fit.nearest(points[points.len() - 1]))
    };
    let ends: Vec<Vec2> = std::iter::once(start).chain(joints).chain(std::iter::once(end)).collect();
    Some(Outline::Chain(spans.iter().enumerate().map(|(k, span)| piece(span, &points, ends[k], ends[k + 1])).collect()))
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, PI};

    use super::*;

    /// A clean rounded rectangle 60 × 40 with rounds of r 10, as a CAD mesh's cut gives it: each
    /// straight side its two ends and one point between, each round every 6.4° (a chord 0.0156 mm
    /// inside the round at its middle). Four lines and four arcs of r 10, the sides straight: the
    /// sides were arcs of 800 to 3,400 mm, each running a facet or two into the round.
    #[test]
    fn a_clean_rounded_rectangle_with_three_points_a_side_is_four_lines_and_four_arcs() {
        let (w, h, r) = (60.0, 40.0, 10.0);
        let mut raw = Vec::new();
        let corners = [(w - r, r, -90.0f64), (w - r, h - r, 0.0), (r, h - r, 90.0), (r, r, 180.0)];
        for (k, (cx, cy, from)) in corners.iter().enumerate() {
            for step in 0..=14 {
                let a = (from + 90.0 * f64::from(step) / 14.0).to_radians();
                raw.push(Vec2::new(cx + r * a.cos(), cy + r * a.sin()));
            }
            // The side's middle point, between this round's end and the next round's start.
            let (nx, ny, nfrom) = corners[(k + 1) % 4];
            let end = *raw.last().unwrap();
            let next = Vec2::new(nx + r * nfrom.to_radians().cos(), ny + r * nfrom.to_radians().sin());
            raw.push((end + next) / 2.0);
        }
        for tolerance in [0.1, 0.03] {
            let Some(Outline::Chain(pieces)) = chain(&raw, true, tolerance) else { panic!("a chain at {tolerance}") };
            let lines: Vec<&Piece> = pieces.iter().filter(|p| matches!(p, Piece::Line { .. })).collect();
            let arcs: Vec<f64> = pieces.iter().filter_map(|p| if let Piece::Arc { radius, .. } = p { Some(*radius) } else { None }).collect();
            assert_eq!((lines.len(), arcs.len()), (4, 4), "at {tolerance}: {pieces:?}");
            assert!(arcs.iter().all(|radius| (radius - r).abs() < 0.02), "at {tolerance}: {arcs:?}");
            for line in lines {
                let (a, b) = (line.from(), line.to());
                let side = ((a.x - b.x).abs() < 0.02 && (a.x.abs() < 0.02 || (a.x - w).abs() < 0.02))
                    || ((a.y - b.y).abs() < 0.02 && (a.y.abs() < 0.02 || (a.y - h).abs() < 0.02));
                assert!(side, "at {tolerance}: a line off the sides: {line:?}");
            }
        }
    }

    /// An arc is drawn only where the points show it: three points 10 mm apart on a circle of
    /// r 12 (each chord's own sagitta 1.1 mm) are not an arc at a tolerance of 0.1, the same arc
    /// with a point every millimetre is.
    #[test]
    fn an_arc_is_not_drawn_through_points_too_far_apart_to_show_it() {
        let on =
            |n: usize| -> Vec<Vec2> { (0..=n).map(|k| 1.7 * k as f64 / n as f64).map(|a: f64| Vec2::new(12.0 * a.cos(), 12.0 * a.sin())).collect() };
        let Some(Outline::Chain(sparse)) = chain(&on(2), false, 0.1) else { panic!("a chain") };
        assert!(sparse.iter().all(|p| matches!(p, Piece::Line { .. })), "{sparse:?}");
        let Some(Outline::Chain(dense)) = chain(&on(20), false, 0.1) else { panic!("a chain") };
        assert!(matches!(dense[..], [Piece::Arc { radius, .. }] if (radius - 12.0).abs() < 1e-6), "{dense:?}");
    }

    /// A straight run of noisy points is a line whatever circle fits it better: over 2,000 runs
    /// of 40 points with noise a third of the tolerance, none is an arc (the rule before took any
    /// circle within the tolerance once the line failed).
    #[test]
    fn a_noisy_straight_run_is_never_an_arc() {
        let mut state = 0x2026_1202_u64;
        let mut noise = || {
            // The sum of twelve uniform draws, less six: near enough a unit normal.
            (0..12)
                .map(|_| {
                    state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    (state >> 11) as f64 / (1u64 << 53) as f64
                })
                .sum::<f64>()
                - 6.0
        };
        let tolerance = 0.3;
        let mut arcs = 0;
        for _ in 0..2000 {
            let raw: Vec<Vec2> = (0..40).map(|k| Vec2::new(0.5 * f64::from(k), 0.1 * noise())).collect();
            let Some(Outline::Chain(pieces)) = chain(&raw, false, tolerance) else { panic!("a chain") };
            arcs += pieces.iter().filter(|p| matches!(p, Piece::Arc { .. })).count();
        }
        assert_eq!(arcs, 0);
    }

    /// An arc is told from a line by how far it bends: of r 100, a run 10 long bends 0.125 (under
    /// 1.5 tolerances of 0.1: one line, within 0.09 of every point), a run 12 long bends 0.18 and a
    /// run 40 long 2 (each one arc of r 100). None is split.
    #[test]
    fn a_gentle_arc_is_one_line_under_one_and_a_half_tolerances_of_bend_and_one_arc_above() {
        let run = |length: f64| -> Vec<Vec2> {
            let n = 60;
            (0..=n)
                .map(|k| -0.5 * length / 100.0 + (length / 100.0) * f64::from(k) / f64::from(n))
                .map(|a| Vec2::new(100.0 * a.sin(), 100.0 * a.cos()))
                .collect()
        };
        let Some(Outline::Chain(short)) = chain(&run(10.0), false, 0.1) else { panic!("a chain") };
        assert!(matches!(short[..], [Piece::Line { .. }]), "{short:?}");
        for length in [12.0, 40.0] {
            let Some(Outline::Chain(long)) = chain(&run(length), false, 0.1) else { panic!("a chain") };
            assert!(matches!(long[..], [Piece::Arc { radius, .. }] if (radius - 100.0).abs() < 0.01), "{length}: {long:?}");
        }
        // And a radius past fifty chords is a line at any tolerance.
        assert!(!bends(1000.0, 0.01, 1e-9));
        assert!(bends(1000.0, 0.05, 1e-9));
    }

    /// A rounded rectangle of half sizes `w` and `h`, corners of `r`, counter-clockwise, `per_mm`
    /// points along each millimetre, each moved square to the outline by up to `noise`.
    fn rounded(w: f64, h: f64, r: f64, per_mm: f64, noise: f64) -> Vec<Vec2> {
        let (x, y) = (w - r, h - r);
        let mut out = Vec::new();
        let mut state: u64 = 0x2545_F491_4F6C_DD1D;
        let mut wobble = || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            noise * (((state >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0)
        };
        for (center, start, along, length) in [
            (Vec2::new(x, -y), -FRAC_PI_2, Vec2::new(0.0, 1.0), 2.0 * y),
            (Vec2::new(x, y), 0.0, Vec2::new(-1.0, 0.0), 2.0 * x),
            (Vec2::new(-x, y), FRAC_PI_2, Vec2::new(0.0, -1.0), 2.0 * y),
            (Vec2::new(-x, -y), PI, Vec2::new(1.0, 0.0), 2.0 * x),
        ] {
            let arc = (FRAC_PI_2 * r * per_mm).ceil() as usize;
            for k in 0..arc {
                let d = Vec2::from_angle(start + k as f64 * FRAC_PI_2 / arc as f64);
                out.push(center + d * (r + wobble()));
            }
            let first = center + Vec2::from_angle(start + FRAC_PI_2) * r;
            let count = (length * per_mm).ceil() as usize;
            for k in 0..count {
                out.push(first + along * (length * k as f64 / count as f64) + along.perp() * -wobble());
            }
        }
        out
    }

    /// A noisy rounded rectangle is four lines and four arcs, the arcs of about the corners'
    /// radius, each piece meeting the next where it ends.
    #[test]
    fn a_noisy_rounded_rectangle_is_four_lines_and_four_arcs() {
        let points = rounded(30.0, 20.0, 5.0, 4.0, 0.03);
        let Some(Outline::Chain(pieces)) = chain(&points, true, 0.1) else { panic!("a chain") };
        let lines = pieces.iter().filter(|p| matches!(p, Piece::Line { .. })).count();
        let arcs: Vec<f64> = pieces.iter().filter_map(|p| if let Piece::Arc { radius, .. } = p { Some(*radius) } else { None }).collect();
        assert_eq!((lines, arcs.len()), (4, 4), "{pieces:?}");
        assert!(arcs.iter().all(|r| (r - 5.0).abs() < 0.2), "{arcs:?}");
        for k in 0..pieces.len() {
            assert!(pieces[k].to().dist(pieces[(k + 1) % pieces.len()].from()) < 1e-9, "end to end");
        }
    }

    /// A short arc whose ends, moved onto its neighbours' fits, have passed each other is the line
    /// between them, not the arc the long way round (a cast flange's section, 2026-11-29: a
    /// 0.004 mm speck drawn as a 260 mm circle); with its ends in order it stays an arc.
    /// A noisy rounded rectangle's rounds touch their sides: each arc's centre is its radius from
    /// both lines it runs into, so the walls built on it can be drafted.
    #[test]
    fn a_rounds_arc_is_tangent_to_the_sides_it_runs_into() {
        let Some(Outline::Chain(pieces)) = chain(&rounded(60.0, 40.0, 4.0, 2.5, 0.03), true, 0.1) else { panic!("a chain") };
        let count = pieces.len();
        let mut arcs = 0;
        for (k, piece) in pieces.iter().enumerate() {
            let Piece::Arc { center, radius, .. } = *piece else { continue };
            arcs += 1;
            for side in [pieces[(k + count - 1) % count], pieces[(k + 1) % count]] {
                let Piece::Line { from, to } = side else { panic!("a round between two sides: {pieces:?}") };
                let direction = (to - from).normalized().unwrap();
                let off = (center - from).cross(direction).abs();
                assert!((off - radius).abs() < 1e-9, "tangent: the centre {off} from the side, the radius {radius}");
            }
            assert!((radius - 4.0).abs() < 0.15, "{radius}");
        }
        assert_eq!(arcs, 4, "{pieces:?}");
    }

    #[test]
    fn a_short_arc_whose_ends_crossed_is_a_line_not_a_whole_circle() {
        let r = 129.0;
        let on = |a: f64| Vec2::from_angle(a) * r;
        let points: Vec<Vec2> = [0.0, 0.0005, 0.001].iter().map(|&a| on(a)).collect();
        let span = Span { from: 0, to: 2, fit: Fit::Circle { center: Vec2::new(0.0, 0.0), radius: r }, off: 0.0 };
        assert!(matches!(piece(&span, &points, on(0.0008), on(0.0002)), Piece::Line { .. }), "crossed ends");
        let Piece::Arc { ccw, from, to, .. } = piece(&span, &points, on(-0.0001), on(0.0011)) else { panic!("an arc") };
        assert!(ccw && from.dist(on(-0.0001)) < 1e-9 && to.dist(on(0.0011)) < 1e-9);
    }

    /// A thin closed sliver along an arc (where a plane grazes a wheel's lip) lies within the
    /// tolerance of a circle but does not go round it: it is not that whole circle.
    #[test]
    fn a_thin_sliver_along_an_arc_is_not_a_whole_circle() {
        let (r, width, sweep) = (248.0, 0.3, 30.0 / 248.0);
        let mut points: Vec<Vec2> = (0..=60).map(|k| Vec2::from_angle(sweep * f64::from(k) / 60.0) * r).collect();
        points.extend((0..=60).rev().map(|k| Vec2::from_angle(sweep * f64::from(k) / 60.0) * (r - width)));
        assert!(!matches!(chain(&points, true, 0.2), Some(Outline::Circle { .. })), "{:?}", chain(&points, true, 0.2));
    }

    /// A noisy circle is one circle; too few points is nothing.
    #[test]
    fn a_noisy_circle_is_a_circle() {
        let points: Vec<Vec2> = (0..200)
            .map(|k| {
                let a = TAU * f64::from(k) / 200.0;
                Vec2::new(3.0, -2.0) + Vec2::from_angle(a) * (12.0 + 0.02 * (7.0 * a).sin())
            })
            .collect();
        let Some(Outline::Circle { center, radius }) = chain(&points, true, 0.1) else { panic!("a circle") };
        assert!(center.dist(Vec2::new(3.0, -2.0)) < 0.01 && (radius - 12.0).abs() < 0.01);
        assert!(chain(&points[..2], false, 0.1).is_none());
    }
}
