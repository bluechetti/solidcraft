//! Which of a wrap's patches the kernel's validity check refuses, each asked alone. The patches
//! (one a line, 16 control points, as `wrap_bench`'s `WRAP_DUMP` writes them) named on the
//! command line by index, or every one with `all`, are each sewn as a body of one face and
//! checked (`solidcraft_kernel_solidcore::validity`); a refused one is printed with the check's words, its
//! corners' angles and its sides.
//!
//! ```sh
//! cargo run --release -p solidcraft-kernel --example net_validity -- nets.txt all | 12 40 977
//! ```
#![allow(clippy::print_stderr, clippy::print_stdout)]

use cad_geom::det::DetMath as _;
use solidcore_record::Vec3;
use solidcraft_geom::prelude::*;
use solidcraft_kernel_solidcore::{EdgeSpec, FaceSpec, SurfSpec, sew_network};

type Net = [Vec3; 16];

fn face(net: &Net) -> FaceSpec {
    let side = |idx: [usize; 4]| EdgeSpec::Chain { degree: 3, ctrl: idx.iter().map(|&i| net[i]).collect::<Vec<_>>().into() };
    FaceSpec {
        loops: vec![vec![side([0, 1, 2, 3]), side([3, 7, 11, 15]), side([15, 14, 13, 12]), side([12, 8, 4, 0])]],
        surface: SurfSpec::Bicubic { net: Box::new(*net) },
        probe: None,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(&args[1]).expect("the nets");
    let nets: Vec<Net> = text
        .lines()
        .map(|l| {
            let v: Vec<f64> = l.split_whitespace().map(|x| x.parse().expect("a number")).collect();
            std::array::from_fn(|k| Vec3::new(v[3 * k], v[3 * k + 1], v[3 * k + 2]))
        })
        .collect();
    let which: Vec<usize> = if args.get(2).map(String::as_str) == Some("all") {
        (0..nets.len()).collect()
    } else {
        args[2..].iter().filter_map(|a| a.parse().ok()).collect()
    };
    let angle = |a: Vec3, b: Vec3| a.normalized().zip(b.normalized()).map_or(0.0, |(a, b)| a.dot(b).clamp(-1.0, 1.0).det_acos().to_degrees());
    let mut refused = 0;
    for k in which {
        let Some(net) = nets.get(k) else { continue };
        let said = match sew_network(&[face(net)]) {
            Ok(body) => {
                let v = solidcraft_kernel_solidcore::validity(&body);
                if v.ok() {
                    continue;
                }
                format!("{:?} {:?}", v.record.err(), v.smlib).replace('\n', " | ")
            }
            Err(e) => format!("not sewn: {e}"),
        };
        refused += 1;
        let corners = [
            angle(net[1] - net[0], net[4] - net[0]),
            angle(net[2] - net[3], net[7] - net[3]),
            angle(net[13] - net[12], net[8] - net[12]),
            angle(net[14] - net[15], net[11] - net[15]),
        ];
        let sides = [net[0].dist(net[3]), net[3].dist(net[15]), net[15].dist(net[12]), net[12].dist(net[0])];
        println!("net {k}: corners {corners:.2?} sides {sides:.2?}: {}", &said[..said.len().min(260)]);
        if std::env::var_os("NET_PRINT").is_some() {
            println!("   {}", net.iter().map(|p| format!("({:.3} {:.3} {:.3})", p.x, p.y, p.z)).collect::<Vec<_>>().join(" "));
        }
    }
    println!("{refused} refused");
}
