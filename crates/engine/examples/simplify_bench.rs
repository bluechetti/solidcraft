//! The display levels of detail of a scan, timed and measured (`geom::simplify`, as the viewport
//! makes them: a quarter, a sixteenth and a sixty-fourth of its triangles).
//!
//!   simplify_bench SCAN.stl|.obj|.ply [--load-only] [--samples N]
//!
//! Prints the scan's triangles, then for each level: its triangles, its own error bound
//! (`Level::error`), the largest and mean distance of up to N (200 000) of its vertices and
//! triangle centres to the scan, measured here, and the time the levels took. Then the time of
//! `clustered` for a picture. `--load-only` reads the scan and stops (the baseline for peak memory).

use std::{error::Error, time::Instant};

use cad_values::Vec3;
use solidcraft_geom::{Aabb3, Bvh, Vec3Geom as _, compare::closest_on_triangle, simplify};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().ok_or("simplify_bench SCAN [--load-only] [--samples N]")?;
    let samples: usize = args.iter().position(|a| a == "--samples").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(200_000);
    let started = Instant::now();
    let bytes = std::fs::read(path)?;
    let feature = solidcraft_io::mesh_import_feature(&bytes, path)?;
    drop(bytes);
    let solidcraft_doc::FeatureKind::MeshImport { meshes, .. } = feature.kind else { return Err("not a mesh".into()) };
    let mesh = meshes.into_iter().max_by_key(|m| m.triangles.len()).ok_or("no mesh")?;
    let positions: Vec<Vec3> = mesh.positions.as_chunks::<3>().0.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect();
    let triangles: Vec<[u32; 3]> = mesh.triangles.as_chunks::<3>().0.to_vec();
    drop(mesh);
    let n = triangles.len();
    println!("scan {path}: {n} triangles, {} vertices, read in {:.2} s", positions.len(), started.elapsed().as_secs_f64());
    if args.iter().any(|a| a == "--load-only") {
        return Ok(());
    }
    let targets: Vec<usize> = [4, 16, 64].into_iter().map(|d| n / d).filter(|t| *t >= 1).collect();
    let started = Instant::now();
    let levels = simplify::levels_from_indexed_facets(&positions, &triangles, &targets);
    let seconds = started.elapsed().as_secs_f64();
    println!("levels in {seconds:.2} s");
    let original = Original::new(&positions, &triangles);
    for l in &levels {
        let (max, mean) = original.distances(l, samples);
        println!("  level {:>9} triangles  error bound {:.4} mm  measured max {:.4} mm  mean {:.5} mm", l.triangles.len(), l.error, max, mean);
    }
    let mut bounds = Aabb3::EMPTY;
    positions.iter().for_each(|p| bounds.add(*p));
    let started = Instant::now();
    let (_, clustered, _) = simplify::clustered(&positions, &triangles, bounds.diagonal() / 1000.0);
    println!("clustered {} triangles in {:.2} s", clustered.len(), started.elapsed().as_secs_f64());
    Ok(())
}

/// The scan, for measuring how far a level lies from it.
struct Original<'a> {
    positions: &'a [Vec3],
    triangles: &'a [[u32; 3]],
    bvh: Bvh,
}

impl<'a> Original<'a> {
    fn new(positions: &'a [Vec3], triangles: &'a [[u32; 3]]) -> Self {
        let boxes: Vec<Aabb3> = triangles
            .iter()
            .map(|t| {
                let mut b = Aabb3::EMPTY;
                t.iter().for_each(|i| b.add(positions[*i as usize]));
                b
            })
            .collect();
        Original { positions, triangles, bvh: Bvh::new(&boxes) }
    }

    fn distance(&self, p: Vec3) -> f64 {
        let best = std::cell::Cell::new(f64::INFINITY);
        let gap = |b: &Aabb3| {
            let d = |v: f64, lo: f64, hi: f64| (lo - v).max(v - hi).max(0.0);
            Vec3::new(d(p.x, b.min.x, b.max.x), d(p.y, b.min.y, b.max.y), d(p.z, b.min.z, b.max.z)).len()
        };
        self.bvh.visit(
            |b| gap(b) < best.get(),
            |t| {
                let [a, b, c] = self.triangles[t as usize].map(|i| self.positions[i as usize]);
                best.set(best.get().min(closest_on_triangle(p, a, b, c).dist(p)));
            },
        );
        best.get()
    }

    /// The largest and mean distance of up to `samples` of `level`'s vertices and triangle
    /// centres (evenly spread through them) to the scan.
    fn distances(&self, level: &simplify::Level, samples: usize) -> (f64, f64) {
        let centres = level.triangles.iter().map(|t| {
            let [a, b, c] = t.map(|i| level.positions[i as usize]);
            (a + b + c) * (1.0 / 3.0)
        });
        let all = level.positions.len() + level.triangles.len();
        let step = all.div_ceil(samples.max(1)).max(1);
        let points: Vec<Vec3> = level.positions.iter().copied().chain(centres).step_by(step).collect();
        let (mut max, mut sum) = (0.0f64, 0.0);
        for p in &points {
            let d = self.distance(*p);
            max = max.max(d);
            sum += d;
        }
        (max, sum / points.len().max(1) as f64)
    }
}
