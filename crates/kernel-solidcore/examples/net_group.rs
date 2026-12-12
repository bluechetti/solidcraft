//! The smallest group of a wrap's patches that, sewn together, fails the kernel's validity check
//! where each alone passes. The patches (one a line, 16 control points) are sewn as a network
//! that may touch itself; while the group fails, each patch is left out in turn and stays out
//! where the rest still fails. What is left is printed, one a line, with the check's words.
//!
//! ```sh
//! cargo run --release -p solidcraft-kernel --example net_group -- nets.txt > least.txt
//! ```
#![allow(clippy::print_stderr, clippy::print_stdout)]

use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;
use solidcraft_kernel_solidcore::{EdgeSpec, FaceSpec, SmlibCheck, SurfSpec, sew_network_touching};

type Net = [Vec3; 16];

fn face(net: &Net) -> FaceSpec {
    let side = |idx: [usize; 4]| EdgeSpec::Chain { degree: 3, ctrl: idx.iter().map(|&i| net[i]).collect::<Vec<_>>().into() };
    FaceSpec {
        loops: vec![vec![side([0, 1, 2, 3]), side([3, 7, 11, 15]), side([15, 14, 13, 12]), side([12, 8, 4, 0])]],
        surface: SurfSpec::Bicubic { net: Box::new(*net) },
        probe: None,
    }
}

/// The check's words when the group, sewn, fails it.
fn fails(group: &[Net]) -> Option<String> {
    let faces: Vec<FaceSpec> = group.iter().map(face).collect();
    let body = sew_network_touching(&faces).ok()?;
    match solidcraft_kernel_solidcore::validity(&body).smlib {
        Some(SmlibCheck::Invalid(e)) => Some(e.replace('\n', " | ")),
        _ => None,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(path) = args.get(1) else { return eprintln!("usage: net_group nets.txt") };
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut group: Vec<Net> = text
        .lines()
        .filter_map(|l| {
            let v: Vec<f64> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            (v.len() == 48).then(|| std::array::from_fn(|k| Vec3::new(v[3 * k], v[3 * k + 1], v[3 * k + 2])))
        })
        .collect();
    if args.get(2).map(String::as_str) == Some("pairs") {
        // Each two patches that share a side, alone and beside a patch far off (a larger body).
        let key = |p: Vec3| [(p.x * 1e6).round() as i64, (p.y * 1e6).round() as i64, (p.z * 1e6).round() as i64];
        let corners = |n: &Net| [0usize, 3, 12, 15].map(|i| key(n[i]));
        let far = |n: &Net, by: f64| -> Net { n.map(|p| p + Vec3::new(by, by, by)) };
        for i in 0..group.len() {
            for j in i + 1..group.len() {
                if corners(&group[i]).iter().filter(|c| corners(&group[j]).contains(c)).count() < 2 {
                    continue;
                }
                let said: Vec<String> = [0.0, 30.0, 100.0, 300.0, 1000.0]
                    .iter()
                    .map(|&by| {
                        let mut set = vec![group[i], group[j]];
                        if by > 0.0 {
                            set.push(far(&group[i], by));
                        }
                        match fails(&set) {
                            Some(e) => format!("{by}: FAIL {}", e.split("offset=").nth(1).map_or("", |x| x.split(',').next().unwrap_or(""))),
                            None => format!("{by}: pass"),
                        }
                    })
                    .collect();
                eprintln!("pair {i} {j}: {}", said.join("; "));
            }
        }
        return;
    }
    if args.get(2).map(String::as_str) == Some("shells") {
        // All the patches sewn as one body: its regions and shells, each shell's face count and box.
        let faces: Vec<FaceSpec> = group.iter().map(face).collect();
        let Ok(body) = sew_network_touching(&faces) else { return eprintln!("the patches were not sewn") };
        let record = body.record();
        let points_of = |f: u32| -> Vec<[f64; 3]> {
            let Some(face) = record.faces.get(f as usize) else { return Vec::new() };
            face.loops
                .iter()
                .flat_map(|l| match l {
                    solidcore_record::brep::Loop::Edges { edges } => edges.iter().map(|oe| oe.edge).collect::<Vec<_>>(),
                    solidcore_record::brep::Loop::Vertex { .. } => Vec::new(),
                })
                .filter_map(|e| record.edges.get(e as usize))
                .flat_map(|e| e.vertices)
                .filter_map(|v| record.vertices.get(v as usize))
                .map(|v| v.point)
                .collect()
        };
        for (r, region) in record.regions.iter().enumerate() {
            eprintln!("region {r}: void {} shells {:?}", region.void, region.shells);
        }
        for (k, shell) in record.shells.iter().enumerate() {
            if let solidcore_record::brep::Shell::Faces { faces, .. } = shell {
                let pts: Vec<[f64; 3]> = faces.iter().flat_map(|of| points_of(of.face)).collect();
                let lo: [f64; 3] = std::array::from_fn(|i| pts.iter().map(|p| p[i]).fold(f64::INFINITY, f64::min));
                let hi: [f64; 3] = std::array::from_fn(|i| pts.iter().map(|p| p[i]).fold(f64::NEG_INFINITY, f64::max));
                eprintln!("shell {k}: {} faces, box {lo:.1?} to {hi:.1?}", faces.len());
            }
        }
        return eprintln!("validity: {}", fails(&group).unwrap_or_else(|| "pass".to_owned()));
    }
    if args.get(2).map(String::as_str) == Some("whole") {
        // All the patches sewn as one body: whether it passes, with the check's words.
        return eprintln!("{} patches: {}", group.len(), fails(&group).unwrap_or_else(|| "pass".to_owned()));
    }
    if args.get(2).map(String::as_str) == Some("alone") {
        // Each patch sewn alone: its index and whether it passes, one a line, on stdout.
        for (i, net) in group.iter().enumerate() {
            println!("{i} {}", if fails(std::slice::from_ref(net)).is_some() { "FAIL" } else { "pass" });
        }
        return;
    }
    if args.get(2).map(String::as_str) == Some("each") {
        // Each patch alone and beside a copy of itself far off (a larger body, a looser record).
        for (i, net) in group.iter().enumerate() {
            let said: Vec<String> = [0.0, 10.0, 30.0, 100.0, 300.0, 1000.0]
                .iter()
                .map(|&by| {
                    let mut set = vec![*net];
                    if by > 0.0 {
                        set.push(net.map(|p| p + Vec3::new(by, by, by)));
                    }
                    match fails(&set) {
                        Some(e) => format!("{by}: FAIL {}", e.split("offset=").nth(1).map_or("", |x| x.split(',').next().unwrap_or(""))),
                        None => format!("{by}: pass"),
                    }
                })
                .collect();
            eprintln!("patch {i}: {}", said.join("; "));
        }
        return;
    }
    if args.get(2).map(String::as_str) == Some("sides") {
        // Each failing patch with one side at a time drawn straight (its inner points at thirds),
        // and with that side's inner points drawn in towards the thirds by shares.
        for (i, net) in group.iter().enumerate().filter(|(_, n)| fails(std::slice::from_ref(*n)).is_some()) {
            for idx in [[0usize, 1, 2, 3], [3, 7, 11, 15], [15, 14, 13, 12], [12, 8, 4, 0]] {
                let said: Vec<String> = [1.0, 0.5, 0.25, 0.1]
                    .iter()
                    .map(|&share| {
                        let mut straight = *net;
                        let (a, b) = (net[idx[0]], net[idx[3]]);
                        for (k, t) in [(1usize, 1.0 / 3.0), (2, 2.0 / 3.0)] {
                            let third = a + (b - a) * t;
                            straight[idx[k]] = net[idx[k]] + (third - net[idx[k]]) * share;
                        }
                        format!("{share}: {}", if fails(&[straight]).is_some() { "FAIL" } else { "pass" })
                    })
                    .collect();
                let legs: Vec<String> = idx.windows(2).map(|w| format!("{:.3}", (net[w[1]] - net[w[0]]).len())).collect();
                eprintln!("patch {i} side {idx:?} legs {legs:?} straightened by {}", said.join("; "));
            }
        }
        return;
    }
    let Some(first) = fails(&group) else { return eprintln!("the {} patches pass", group.len()) };
    eprintln!("{} patches fail: {first}", group.len());
    let mut k = 0;
    while k < group.len() {
        let mut without = group.clone();
        without.remove(k);
        if !without.is_empty() && fails(&without).is_some() {
            group = without;
        } else {
            k += 1;
        }
    }
    eprintln!("{} patches still fail: {}", group.len(), fails(&group).unwrap_or_default());
    for net in &group {
        println!("{}", net.iter().map(|p| format!("{:?} {:?} {:?}", p.x, p.y, p.z)).collect::<Vec<_>>().join(" "));
    }
}
