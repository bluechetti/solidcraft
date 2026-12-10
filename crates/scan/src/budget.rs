//! A scan's tolerance budget: the one tolerance a scan is read against, and every distance the
//! scan tools derive from it, each under its own name. A step that asks "is this still on the
//! scan?", "is this explained?", "is this a feature or noise?" asks here, so two steps cannot
//! answer the same question by different numbers (the rest rounds looked for what was left at
//! five tolerances while the verdict judged at one, so a slab 0.6 mm too tall at 0.2 mm failed
//! the verdict and was never proposed).

use cad_geom::det::DetMath as _;
use crate::selection::Topology;

/// How many tolerances from the body a part of the scan may be and still be explained by it.
pub const EXPLAINED_TOLERANCES: f64 = 5.0;
/// The least distance explained, in mm: a scan's own noise and the rounds of its sharp edges
/// stay within it.
pub const LEAST_EXPLAINED: f64 = 0.5;
/// How many times the explained distance a measurement reaches before a point is too far to read.
pub const REACH_OF_EXPLAINED: f64 = 4.0;
/// The share of the tolerance a body is meshed within to be measured against the scan, whoever
/// measures (Deviation, the verdict, the step gate, the pieces left): two meshes of one body at
/// two chords read two distances for one point, and a step kept at one was judged at the other.
pub const CHORD_OF_TOLERANCE: f64 = 0.1;
/// The share of the tolerance a probe moves at a time to find how far a body stands over a face.
pub const PROBE_OF_TOLERANCE: f64 = 0.25;
/// A region of the scan beyond the tolerance this many of its triangles' edges wide is a
/// feature the model has wrong, not noise or the round of a sharp edge.
pub const FEATURE_EDGES: f64 = 5.0;
/// The rings of triangles a region beyond the tolerance must outlast to be a feature: taken off
/// each side, they leave nothing of a strip under [`FEATURE_EDGES`] wide.
pub const FEATURE_RINGS: i32 = 2;

/// A patch beyond the tolerance is of one depth when its deep end ([`DEEP_SHARE`] of it lies
/// shallower) is no more than this many times its median depth, and its median no more than this
/// many times its shallow end (a deep face with shallow walls joined to it is not: on the known
/// fillet part the missing top, 2 mm, and the rounds' run-outs made one piece of most of the scan).
pub const EVEN_DEPTH: f64 = 1.5;
pub const DEEP_SHARE: f64 = 0.95;
/// A patch with more than this share of its triangles past the explained distance is a deep
/// piece with a rim, not a patch with a deep part.
pub const MOSTLY_PAST: f64 = 0.9;

/// The distances a builder reads a scan by, one for each question it asks (mm). Find All's
/// tolerance answered all of them: on a rim 745 mm across it was 0.745 mm (a thousandth of the
/// size), so the rim was sliced every 1.5 mm, lost every profile under 55 mm² and was guarded at
/// 1.5 mm, then judged at 0.2 mm. Nothing a builder did could meet a tolerance it never saw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measures {
    /// Is this point on this shape? How far a slice's outline, a line, an arc or a lean may be
    /// from the scan and still be it.
    pub form: f64,
    /// Half the least distance between two slices.
    pub step: f64,
    /// The width of the smallest thing built: an outline shorter, or a profile of less area than
    /// a square of it, is a speck.
    pub speck: f64,
    /// A size is rounded to a round number within a share of this.
    pub snap: f64,
    /// How far a body may stand past the scan: guards, skins and margins are multiples of it.
    pub guard: f64,
}

/// A shape is held to a scan within this many times the scan's noise.
pub const FORM_NOISE: f64 = 2.5;

/// What a scan gives a builder to derive its distances from (mm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scanned {
    /// How close Find All held shapes: the noise, a share of the size, the least asked.
    pub find_all: f64,
    pub noise: f64,
    /// The scan's tolerance, what the verdict judges at.
    pub tolerance: f64,
    /// The typical length of a triangle's edge.
    pub edge: f64,
}

/// Which of a builder's questions are answered from what each is about, and which still from Find
/// All's tolerance (as all were).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Own {
    pub form: bool,
    pub step: bool,
    pub speck: bool,
    pub snap: bool,
    pub guard: bool,
}

impl Measures {
    /// Every question answered by one distance, as Find All's tolerance answered them.
    pub fn one(tolerance: f64) -> Measures {
        Measures { form: tolerance, step: tolerance, speck: 10.0 * tolerance, snap: tolerance, guard: tolerance }
    }

    /// Each question in `own` answered from what it is about, the rest from Find All's tolerance:
    /// the form from the scan's noise, no finer than its tolerance; the slices from its
    /// triangles (a slice closer than an edge reads nothing new); a speck as the verdict's
    /// feature, [`FEATURE_EDGES`] edges wide, where the triangles are fine enough to show one; snapping and guards from the tolerance the model
    /// is judged at.
    pub fn of(scan: Scanned, own: Own) -> Measures {
        let one = Measures::one(scan.find_all);
        let pick = |on: bool, own: f64, one: f64| if on && own.is_finite() && own > 0.0 { own } else { one };
        Measures {
            form: pick(own.form, (FORM_NOISE * scan.noise).max(scan.tolerance), one.form),
            // No wider than Find All's answer, as a speck is not: an exact mesh's edges are as
            // long as the part, and a slice every half of one would read a block as one loop.
            step: pick(own.step, (0.5 * scan.edge).min(one.step), one.step),
            // No wider than Find All's answer: an exact mesh with a point or two along each side
            // (a CAD model's) has edges as long as the part, and all of it would be a speck.
            speck: pick(own.speck, (FEATURE_EDGES * scan.edge).min(one.speck), one.speck),
            snap: pick(own.snap, scan.tolerance, one.snap),
            guard: pick(own.guard, scan.tolerance, one.guard),
        }
    }

    /// The least area (mm²) of a profile that is built.
    pub fn speck_area(&self) -> f64 {
        self.speck * self.speck
    }
}

/// The distances read from one tolerance (mm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    /// How far off the scan's surface still counts as on it: what the verdict judges at.
    pub tolerance: f64,
}

impl Budget {
    pub fn new(tolerance: f64) -> Budget {
        Budget { tolerance }
    }

    /// How far from the body a part of the scan may be and still be explained by it, however
    /// narrow: [`EXPLAINED_TOLERANCES`] tolerances, [`LEAST_EXPLAINED`] at the least.
    pub fn explained(&self) -> f64 {
        LEAST_EXPLAINED.max(EXPLAINED_TOLERANCES * self.tolerance)
    }

    /// How far a measurement looks for the other surface.
    pub fn reach(&self) -> f64 {
        REACH_OF_EXPLAINED * self.explained()
    }

    /// The chord a body is meshed within to be measured against the scan.
    pub fn chord(&self) -> f64 {
        CHORD_OF_TOLERANCE * self.tolerance
    }

    /// How far a probe moves at a time to find where a body ends.
    pub fn probe(&self) -> f64 {
        PROBE_OF_TOLERANCE * self.tolerance
    }

    /// The area (mm²) a region beyond the tolerance must have to be a feature, on a scan whose
    /// triangles are `edge` long: a square [`FEATURE_EDGES`] edges wide.
    pub fn feature_area(edge: f64) -> f64 {
        (FEATURE_EDGES * edge).det_powi(2)
    }

    /// The triangles of the scan a body leaves unexplained, from each triangle's signed distance
    /// to the body (`distances`, at its middle): those farther than [`Budget::explained`] however
    /// few, and those beyond the tolerance on one side that are a feature wide (they outlast
    /// [`FEATURE_RINGS`] rings taken off their edge, which noise past the tolerance and the round
    /// of a sharp edge do not; a strip running into such a patch joins it for a few triangles) and
    /// stand clear of anything past the explained distance. A point too far to measure is unexplained.
    pub fn unexplained(&self, topology: &Topology, distances: &[f32]) -> Vec<bool> {
        let count = topology.triangle_count();
        let at = |t: usize| distances.get(t).map_or(f64::NAN, |d| f64::from(*d));
        let far: Vec<bool> = (0..count).map(|t| !(at(t).abs() <= self.explained())).collect();
        let mut off = far.clone();
        for side in [1.0, -1.0] {
            let beyond: Vec<bool> = (0..count).map(|t| side * at(t) > self.tolerance).collect();
            if !beyond.iter().any(|b| *b) {
                continue;
            }
            let mut wide = beyond.clone();
            topology.rings(&mut wide, -FEATURE_RINGS);
            if !wide.iter().any(|w| *w) {
                continue;
            }
            // Grown back a ring at a time within what is beyond, twice the rings taken off: the
            // rings round a corner take more off a patch's own corners than as many give back.
            for _ in 0..2 * FEATURE_RINGS {
                topology.rings(&mut wide, 1);
                for t in 0..count {
                    wide[t] &= beyond[t];
                }
            }
            // A patch that holds or touches a part past the explained distance is one of three
            // things. Mostly past it, it is a deep piece with a rim: the deep part is the piece,
            // as it is. Of one depth throughout with only some of it past (a slab standing about
            // five tolerances proud, in and out of the explained distance by the scan's noise),
            // it is one piece, whole. Deeper in one place than over most of itself, it is that
            // part's own fringe (a missing boss's foot, a fillet's run-out): the part is a piece
            // as it is, and what is left of the fringe once it is built is read then.
            for patch in topology.pieces(&wide) {
                let touches = patch.iter().any(|&t| far[t] || topology.sides(t).is_some_and(|(_, _, next)| next.iter().flatten().any(|&n| far[n])));
                let whole = || {
                    let past = patch.iter().filter(|&&t| far[t]).count();
                    let mut depths: Vec<f64> = patch.iter().map(|&t| at(t).abs()).filter(|d| d.is_finite()).collect();
                    depths.sort_by(f64::total_cmp);
                    let part = |share: f64| depths.get(((depths.len() as f64 - 1.0) * share) as usize).copied().unwrap_or(f64::INFINITY);
                    (past as f64) <= MOSTLY_PAST * patch.len() as f64
                        && part(DEEP_SHARE) <= EVEN_DEPTH * part(0.5)
                        && part(0.5) <= EVEN_DEPTH * part(1.0 - DEEP_SHARE)
                };
                if !touches || whole() {
                    for &t in &patch {
                        off[t] = true;
                    }
                }
            }
        }
        off
    }
}

#[cfg(test)]
mod tests {
    use solidcore_record::Vec3;

    use super::*;
    use crate::Scan;

    /// Each question a builder asks is answered from what it is about when switched on, and from
    /// Find All's tolerance when not; a speck is never wider than Find All's answer, so a mesh
    /// with edges as long as the part still has something to build.
    #[test]
    fn a_builders_distances_come_from_what_each_is_about() {
        let rim = Scanned { find_all: 0.745, noise: 0.04, tolerance: 0.2, edge: 0.8 };
        assert_eq!(Measures::of(rim, Own::default()), Measures::one(0.745));
        let own = Measures::of(rim, Own { form: true, step: true, speck: true, snap: true, guard: true });
        assert_eq!((own.form, own.step, own.speck, own.snap, own.guard), (0.2, 0.4, 4.0, 0.2, 0.2));
        let some = Measures::of(rim, Own { guard: true, ..Own::default() });
        assert_eq!((some.guard, some.form, some.speck), (0.2, 0.745, 7.45));
        let cad = Scanned { find_all: 0.1, noise: 0.0, tolerance: 0.1, edge: 40.0 };
        assert_eq!(Measures::of(cad, Own { speck: true, ..Own::default() }).speck, 1.0);
        let unread = Scanned { find_all: 0.3, noise: 0.0, tolerance: 0.1, edge: 0.0 };
        assert_eq!(Measures::of(unread, Own { step: true, speck: true, ..Own::default() }), Measures::one(0.3));
    }

    /// A flat grid of `n` by `n` squares, 1 mm each, two triangles a square.
    fn grid(n: usize) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let positions: Vec<Vec3> = (0..=n).flat_map(|y| (0..=n).map(move |x| Vec3::new(x as f64, y as f64, 0.0))).collect();
        let at = |x: usize, y: usize| (y * (n + 1) + x) as u32;
        let triangles = (0..n)
            .flat_map(|y| (0..n).flat_map(move |x| [[at(x, y), at(x + 1, y), at(x + 1, y + 1)], [at(x, y), at(x + 1, y + 1), at(x, y + 1)]]))
            .collect();
        (positions, triangles)
    }

    /// The distances every threshold comes from are the tolerance's own multiples, with half a
    /// millimetre explained at the least.
    #[test]
    fn every_distance_comes_from_the_one_tolerance() {
        let b = Budget::new(0.2);
        assert_eq!((b.explained(), b.reach(), b.probe()), (1.0, 4.0, 0.05));
        assert!((b.chord() - 0.02).abs() < 1e-12);
        assert_eq!(Budget::new(0.05).explained(), 0.5, "half a millimetre at the least");
        assert_eq!(Budget::feature_area(0.5), 6.25);
    }

    /// At a tolerance of 0.2 mm: a wide patch 0.6 mm off is unexplained though it is under the
    /// five tolerances explained; a strip two triangles wide at the same 0.6 mm (the round of a
    /// sharp edge) and lone triangles past the tolerance (noise) are not; a lone triangle past
    /// the explained distance is; and a patch off on the other side is found the same way.
    #[test]
    fn a_feature_wide_patch_beyond_the_tolerance_is_unexplained_a_strip_and_noise_are_not() {
        let n = 40;
        let (positions, triangles) = grid(n);
        let scan = Scan::new(&positions, &triangles);
        let topology = Topology::new(&scan);
        let budget = Budget::new(0.2);
        let mut d = vec![0.02f32; topology.triangle_count()];
        let middle = |t: usize| topology.middle(t);
        for (t, d) in d.iter_mut().enumerate() {
            let m = middle(t);
            if (5.0..17.0).contains(&m.x) && (5.0..17.0).contains(&m.y) {
                *d = 0.6; // a 12 mm patch
            } else if (25.0..37.0).contains(&m.x) && (25.0..37.0).contains(&m.y) {
                *d = -0.6; // the same on the other side
            } else if (20.0..21.0).contains(&m.x) {
                *d = 0.6; // a strip 1 mm wide, the whole way up
            } else if t % 97 == 0 && (18.0..24.0).contains(&m.y) && m.x > 22.0 {
                *d = 0.3; // noise past the tolerance
            }
        }
        let far = (0..d.len()).find(|&t| middle(t).x > 38.0 && middle(t).y < 2.0).unwrap();
        d[far] = 1.5;
        // A patch round a part past the explained distance is that part's fringe: the part alone.
        let core = |t: usize| (27.0..30.0).contains(&middle(t).x) && (8.0..11.0).contains(&middle(t).y);
        // A patch of one depth, part of it just past the explained distance, is one piece whole.
        let slab = |t: usize| (3.0..15.0).contains(&middle(t).x) && (22.0..34.0).contains(&middle(t).y);
        for (t, d) in d.iter_mut().enumerate() {
            let m = middle(t);
            if core(t) {
                *d = 1.5;
            } else if (23.0..34.0).contains(&m.x) && (4.0..15.0).contains(&m.y) {
                *d = 0.6;
            } else if slab(t) {
                *d = if t % 3 == 0 { 1.03 } else { 0.97 };
            }
        }
        let off = budget.unexplained(&topology, &d);
        let inside = |t: usize, low: f64, high: f64| (low..high).contains(&middle(t).x) && (low..high).contains(&middle(t).y);
        for (t, (got, d)) in off.iter().zip(&d).enumerate() {
            let want = inside(t, 5.0, 17.0) || inside(t, 25.0, 37.0) || t == far || core(t) || slab(t);
            assert_eq!(*got, want, "triangle {t} at {:?}, {d} mm", middle(t));
        }
        // With nothing beyond the tolerance, nothing is unexplained.
        assert!(budget.unexplained(&topology, &vec![0.19f32; d.len()]).iter().all(|o| !*o));
        // A point too far to measure is unexplained.
        d[0] = f32::NAN;
        assert!(budget.unexplained(&topology, &d)[0]);
    }
}
