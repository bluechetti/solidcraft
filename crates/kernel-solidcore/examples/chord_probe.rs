//! How far a wrap's display mesh really lies from its patches. The patches (one a line, 16
//! control points, as `wrap_bench`'s `WRAP_DUMP` writes them) are sewn as Wrap Scan sews them and
//! meshed as the verdict meshes its model (`Body::mesh` at a chord); every triangle's middle is
//! then measured to its own patch by a closest point of this file's own (a grid, then
//! Gauss-Newton), not the kernel's.
//!
//! ```sh
//! cargo run --release -p solidcraft-kernel --example chord_probe -- nets.txt [chord, default 0.025]
//! ```
#![allow(clippy::print_stderr, clippy::print_stdout)]

use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;
use solidcraft_kernel_solidcore::{EdgeSpec, FaceSpec, MeshTolerance, SurfSpec, sew_network};

type Net = [Vec3; 16];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let chord: f64 = args.get(2).and_then(|c| c.parse().ok()).unwrap_or(0.025);
    let text = std::fs::read_to_string(&args[1]).expect("the nets");
    let nets: Vec<Net> = text
        .lines()
        .map(|l| {
            let v: Vec<f64> = l.split_whitespace().map(|x| x.parse().expect("a number")).collect();
            std::array::from_fn(|k| Vec3::new(v[3 * k], v[3 * k + 1], v[3 * k + 2]))
        })
        .collect();
    let faces: Vec<FaceSpec> = nets.iter().map(face).collect();
    let body = sew_network(&faces).expect("sewn");
    println!("{} patches sewn, {:.0} mm across; chord {chord}", nets.len(), body.size());
    let t = std::time::Instant::now();
    let (_, stats) = solidcore_tess::plan(body.record(), &MeshTolerance::chord(chord), body.size()).expect("planned");
    println!(
        "the plan's own stats ({:.1} s): over tolerance {} (worst sag {:.4}), lenient {}, unmeshed {}",
        t.elapsed().as_secs_f64(),
        stats.over_tolerance.len(),
        stats.over_tolerance.iter().map(|o| o.sag).fold(0.0, f64::max),
        stats.lenient.len(),
        stats.unmeshed.len()
    );
    let t = std::time::Instant::now();
    let mesh = body.mesh(&MeshTolerance::chord(chord)).expect("meshed");
    println!("meshed: {} triangles in {:.1} s", mesh.triangles.len(), t.elapsed().as_secs_f64());
    // Each face's worst triangle middle, by threads.
    let mut by_face: Vec<Vec<usize>> = vec![Vec::new(); nets.len()];
    for (k, f) in mesh.tri_face.iter().enumerate() {
        if let Some(list) = by_face.get_mut(*f as usize) {
            list.push(k);
        }
    }
    let threads = std::thread::available_parallelism().map_or(1, |t| t.get());
    let t = std::time::Instant::now();
    let mut worst: Vec<(f64, usize, Vec3)> = Vec::new();
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|k| {
                let (nets, by_face, mesh) = (&nets, &by_face, &mesh);
                scope.spawn(move || {
                    let mut out = Vec::new();
                    for f in (k..nets.len()).step_by(threads) {
                        let mut w = (0.0f64, f, Vec3::new(0.0, 0.0, 0.0));
                        for &ti in &by_face[f] {
                            let tr = mesh.triangles[ti];
                            let [a, b, c] = [mesh.positions[tr[0] as usize], mesh.positions[tr[1] as usize], mesh.positions[tr[2] as usize]];
                            let x = (a + b + c) * (1.0 / 3.0);
                            let d = dist(&nets[f], x, 8);
                            if d > w.0 {
                                w = (d, f, x);
                            }
                        }
                        // A face past the chord is measured again from a finer grid: a coarse start can
                        // end on the wrong fold of a wavy patch.
                        if w.0 > chord {
                            w.0 = dist(&nets[f], w.2, 64);
                        }
                        out.push(w);
                    }
                    out
                })
            })
            .collect();
        for h in handles {
            worst.extend(h.join().expect("measured"));
        }
    });
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    let over = |k: f64| worst.iter().filter(|w| w.0 > k * chord).count();
    println!(
        "measured in {:.1} s: faces whose mesh lies past the chord {} of {}, past 2 chords {}, past 5 chords {}; worst {:.4} mm",
        t.elapsed().as_secs_f64(),
        over(1.0),
        worst.len(),
        over(2.0),
        over(5.0),
        worst.first().map_or(0.0, |w| w.0)
    );
    let named: Vec<usize> = stats.over_tolerance.iter().map(|o| o.face).collect();
    for w in worst.iter().take(10) {
        println!(
            "  face {}: {:.4} mm at ({:.2}, {:.2}, {:.2}); {} triangles; named over tolerance by the plan: {}",
            w.1,
            w.0,
            w.2.x,
            w.2.y,
            w.2.z,
            by_face[w.1].len(),
            named.contains(&w.1)
        );
    }
    // The kernel's exact nearest face asked at triangle middles: on the worst faces and on an even
    // sample of the rest. This file's distance is to the triangle's own patch, so the exact one may
    // be less (another patch nearer) and never more: more means the solve stopped short.
    if let Some(n) = std::env::var("CHORD_EXACT").ok().and_then(|n| n.parse::<usize>().ok()) {
        let step = (worst.len() / n.max(1)).max(1);
        let picked: Vec<&(f64, usize, Vec3)> = worst.iter().take(n).chain(worst.iter().skip(n).step_by(step)).collect();
        let t = std::time::Instant::now();
        let (mut more, mut none, mut less, mut worst_more) = (0usize, 0usize, 0usize, 0.0f64);
        for (k, w) in picked.iter().enumerate() {
            match body.nearest_face_within(w.2, w.0 + 1e-6) {
                Some((exact, _)) if exact > w.0 + 1e-7 => {
                    more += 1;
                    worst_more = worst_more.max(exact - w.0);
                }
                Some((exact, _)) => less += usize::from(exact < w.0 - 1e-7),
                None => {
                    none += 1;
                    if none <= 5 {
                        println!(
                            "  no face within {:.6} of ({:.3}, {:.3}, {:.3}) (face {}, {} of the picked)",
                            w.0 + 1e-6,
                            w.2.x,
                            w.2.y,
                            w.2.z,
                            w.1,
                            k
                        );
                    }
                }
            }
        }
        println!(
            "exact against this file's own closest point at {} triangle middles ({:.0} ms each): the same {}, exact nearer (another patch) {less}, exact farther {more} (by {worst_more:.6} at most), no face found within this file's distance {none}",
            picked.len(),
            1e3 * t.elapsed().as_secs_f64() / picked.len().max(1) as f64,
            picked.len() - less - more - none
        );
    }
    if let Some(out) = std::env::var_os("CHORD_OUT") {
        let text: String = worst.iter().map(|w| format!("{} {:.6} {} {} {}\n", w.1, w.0, w.2.x, w.2.y, w.2.z)).collect();
        std::fs::write(out, text).expect("written");
    }
}

/// The distance from `x` to the patch: the nearest of an `n` by `n` grid of its points, then
/// Gauss-Newton to the closest point.
fn dist(net: &Net, x: Vec3, n: usize) -> f64 {
    let (mut u, mut v, mut best) = (0.5, 0.5, f64::INFINITY);
    for j in 0..=n {
        for i in 0..=n {
            let (a, b) = (i as f64 / n as f64, j as f64 / n as f64);
            let d = (at(net, a, b).0 - x).len();
            if d < best {
                (u, v, best) = (a, b, d);
            }
        }
    }
    for _ in 0..16 {
        let (p, pu, pv) = at(net, u, v);
        let r = p - x;
        let (a, b, c) = (pu.dot(pu), pu.dot(pv), pv.dot(pv));
        let det = a * c - b * b;
        if !(det.abs() > 1e-18) {
            break;
        }
        let (gu, gv) = (pu.dot(r), pv.dot(r));
        u = (u - (c * gu - b * gv) / det).clamp(0.0, 1.0);
        v = (v - (a * gv - b * gu) / det).clamp(0.0, 1.0);
    }
    (at(net, u, v).0 - x).len().min(best)
}

/// The patch as a face to sew: its net and its four sides, counter-clockwise about its normal.
fn face(net: &Net) -> FaceSpec {
    let side = |idx: [usize; 4]| EdgeSpec::Chain { degree: 3, ctrl: idx.iter().map(|&i| net[i]).collect::<Vec<_>>().into() };
    FaceSpec {
        loops: vec![vec![side([0, 1, 2, 3]), side([3, 7, 11, 15]), side([15, 14, 13, 12]), side([12, 8, 4, 0])]],
        surface: SurfSpec::Bicubic { net: Box::new(*net) },
        probe: None,
    }
}

fn bez(t: f64) -> ([f64; 4], [f64; 4]) {
    let s = 1.0 - t;
    ([s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t], [-3.0 * s * s, 3.0 * s * s - 6.0 * s * t, 6.0 * s * t - 3.0 * t * t, 3.0 * t * t])
}

/// The point and its two derivatives of a bicubic net (u fastest) at (u, v).
fn at(net: &Net, u: f64, v: f64) -> (Vec3, Vec3, Vec3) {
    let ((bu, du), (bv, dv)) = (bez(u), bez(v));
    let (mut p, mut pu, mut pv) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 0.0));
    for j in 0..4 {
        for i in 0..4 {
            let c = net[j * 4 + i];
            p += c * (bu[i] * bv[j]);
            pu += c * (du[i] * bv[j]);
            pv += c * (bu[i] * dv[j]);
        }
    }
    (p, pu, pv)
}
