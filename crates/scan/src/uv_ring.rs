//! A ring of points in a surface's own (u, v), tidied before it trims the surface: a scan's
//! jagged edge carried to a smooth surface folds over itself by a fraction of a triangle, and
//! the kernel refuses a loop that crosses itself.

use cad_geom::det::DetMath as _;
/// The signed area a closed ring holds (shoelace).
fn area(ring: &[[f64; 2]]) -> f64 {
    let n = ring.len();
    (0..n).map(|i| ring[i][0] * ring[(i + 1) % n][1] - ring[(i + 1) % n][0] * ring[i][1]).sum::<f64>() / 2.0
}

/// `ring` with the small loops it makes over itself cut off: where two of its segments cross or
/// touch (a scan's jagged edge, carried to a smooth surface, folds over itself by a fraction of
/// a triangle, and an area's edge that pinches at one point passes it twice), the ring is in two
/// lobes; the smaller is dropped where it holds no more than `least` (mm²), and the ring goes on
/// through the crossing. A crossing whose lobes are both larger is left (the kernel refuses it).
/// Returns the ring, how many loops were cut and the largest one's size across (mm).
pub fn untangled(mut ring: Vec<[f64; 2]>, least: f64) -> (Vec<[f64; 2]>, usize, f64) {
    let side = |p: [f64; 2], q: [f64; 2], x: [f64; 2]| (q[0] - p[0]) * (x[1] - p[1]) - (q[1] - p[1]) * (x[0] - p[0]);
    let (mut cut, mut largest) = (0, 0.0f64);
    let mut left: std::collections::HashSet<(u64, u64, u64, u64)> = std::collections::HashSet::new();
    let key = |p: [f64; 2], q: [f64; 2]| (p[0].to_bits(), p[1].to_bits(), q[0].to_bits(), q[1].to_bits());
    'again: loop {
        let n = ring.len();
        if n < 4 {
            break;
        }
        // Boxes first: a ring of a thousand points has half a million pairs.
        let boxes: Vec<[f64; 4]> = (0..n)
            .map(|i| {
                let (p, q) = (ring[i], ring[(i + 1) % n]);
                [p[0].min(q[0]), p[1].min(q[1]), p[0].max(q[0]), p[1].max(q[1])]
            })
            .collect();
        for i in 0..n {
            for j in i + 2..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                let (x, y) = (boxes[i], boxes[j]);
                if x[0] > y[2] || y[0] > x[2] || x[1] > y[3] || y[1] > x[3] {
                    continue;
                }
                let (a, b, c, d) = (ring[i], ring[i + 1], ring[j], ring[(j + 1) % n]);
                let (s1, s2, s3, s4) = (side(a, b, c), side(a, b, d), side(c, d, a), side(c, d, b));
                if !(s1 * s2 <= 0.0 && s3 * s4 <= 0.0) || (s1 == 0.0 && s2 == 0.0) || left.contains(&key(a, c)) {
                    continue;
                }
                // Where they meet, and the two lobes: i+1 ..= j, and the rest.
                let t = if s3 == s4 { 0.5 } else { s3 / (s3 - s4) };
                let x = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                let mut inner: Vec<[f64; 2]> = ring[i + 1..=j].to_vec();
                inner.push(x);
                let mut outer: Vec<[f64; 2]> = ring[..=i].to_vec();
                outer.push(x);
                outer.extend_from_slice(&ring[j + 1..]);
                let (small, keep) = if area(&inner).abs() <= area(&outer).abs() { (inner, outer) } else { (outer, inner) };
                if area(&small).abs() > least {
                    left.insert(key(a, c));
                    continue;
                }
                let (lo, hi) = small
                    .iter()
                    .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
                largest = largest.max((hi[0] - lo[0]).det_hypot(hi[1] - lo[1]));
                cut += 1;
                ring = keep;
                ring.dedup();
                if ring.len() > 1 && ring.first() == ring.last() {
                    ring.pop();
                }
                continue 'again;
            }
        }
        break;
    }
    (ring, cut, largest)
}
