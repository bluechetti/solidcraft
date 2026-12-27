use super::*;

/// An axis-aligned box as a closed mesh (each side two triangles, counter-clockwise from outside).
fn cuboid(lo: Vec3, hi: Vec3) -> Mesh {
    let v = |x: bool, y: bool, z: bool| Vec3::new(if x { hi.x } else { lo.x }, if y { hi.y } else { lo.y }, if z { hi.z } else { lo.z });
    let quads = [
        [v(false, false, false), v(false, true, false), v(true, true, false), v(true, false, false)],
        [v(false, false, true), v(true, false, true), v(true, true, true), v(false, true, true)],
        [v(false, false, false), v(true, false, false), v(true, false, true), v(false, false, true)],
        [v(false, true, false), v(false, true, true), v(true, true, true), v(true, true, false)],
        [v(false, false, false), v(false, false, true), v(false, true, true), v(false, true, false)],
        [v(true, false, false), v(true, true, false), v(true, true, true), v(true, false, true)],
    ];
    let mut m = Mesh::default();
    for (f, q) in quads.iter().enumerate() {
        let base = m.positions.len() as u32;
        m.positions.extend_from_slice(q);
        m.normals.extend_from_slice(&[Vec3::Z; 4]);
        m.triangles.push([base, base + 1, base + 2]);
        m.triangles.push([base, base + 2, base + 3]);
        m.tri_face.extend([f as u32, f as u32]);
    }
    m
}

#[test]
fn the_tree_finds_the_nearest_point_as_a_search_of_every_triangle_does() {
    // A crumpled sheet of triangles from a fixed pseudo-random sequence.
    let mut seed = 12345u64;
    let mut rnd = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut m = Mesh::default();
    for _ in 0..500 {
        let c = Vec3::new(rnd() * 100.0, rnd() * 50.0, rnd() * 20.0);
        let base = m.positions.len() as u32;
        for _ in 0..3 {
            m.positions.push(c + Vec3::new(rnd() * 6.0 - 3.0, rnd() * 6.0 - 3.0, rnd() * 6.0 - 3.0));
        }
        m.triangles.push([base, base + 1, base + 2]);
    }
    let tree = TriangleTree::new(&m);
    assert_eq!(tree.len(), 500);
    for _ in 0..300 {
        let p = Vec3::new(rnd() * 140.0 - 20.0, rnd() * 90.0 - 20.0, rnd() * 60.0 - 20.0);
        let brute =
            m.triangles.iter().filter_map(|t| m.tri(t)).map(|[a, b, c]| closest_on_triangle(p, a, b, c).dist(p)).fold(f64::INFINITY, f64::min);
        let (d, i) = tree.nearest(p).unwrap();
        assert!((d - brute).abs() < 1e-12, "{d} vs {brute}");
        let [a, b, c] = m.tri(&m.triangles[i as usize]).unwrap();
        assert!((closest_on_triangle(p, a, b, c).dist(p) - d).abs() < 1e-12);
    }
    assert!(TriangleTree::new(&Mesh::default()).nearest(Vec3::ZERO).is_none());
    // The triangles within a radius are those a search of every triangle finds, whatever the radius.
    for radius in [0.0, 0.5, 4.0, 15.0, 1e4] {
        for _ in 0..40 {
            let p = Vec3::new(rnd() * 140.0 - 20.0, rnd() * 90.0 - 20.0, rnd() * 60.0 - 20.0);
            let mut found = Vec::new();
            tree.within(p, radius, &mut found);
            found.sort_unstable();
            let brute: Vec<u32> = (0..m.triangles.len() as u32)
                .filter(|&i| m.tri(&m.triangles[i as usize]).is_some_and(|[a, b, c]| closest_on_triangle(p, a, b, c).dist(p) <= radius))
                .collect();
            assert_eq!(found, brute, "radius {radius} of {p:?}");
        }
    }
    let mut none = Vec::new();
    tree.within(Vec3::ZERO, -1.0, &mut none);
    tree.within(Vec3::new(f64::NAN, 0.0, 0.0), 10.0, &mut none);
    TriangleTree::new(&Mesh::default()).within(Vec3::ZERO, 10.0, &mut none);
    assert!(none.is_empty());
}

/// Whether the surface comes within a radius of a point is what the nearest point's distance says,
/// to the last digit: at exactly that distance it does, a hair under it does not.
#[test]
fn the_tree_reaches_a_point_exactly_when_its_nearest_point_is_within_the_radius() {
    let mut seed = 2468u64;
    let mut rnd = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut m = Mesh::default();
    for _ in 0..800 {
        let c = Vec3::new(rnd() * 100.0, rnd() * 50.0, rnd() * 20.0);
        let base = m.positions.len() as u32;
        for _ in 0..3 {
            m.positions.push(c + Vec3::new(rnd() * 6.0 - 3.0, rnd() * 6.0 - 3.0, rnd() * 6.0 - 3.0));
        }
        m.triangles.push([base, base + 1, base + 2]);
    }
    let tree = TriangleTree::new(&m);
    let reaches = |p: Vec3, radius: f64| tree.any_near(p, radius, |[a, b, c]| (closest_on_triangle(p, a, b, c) - p).len2().sqrt() <= radius);
    for k in 0..2_000 {
        let p = Vec3::new(rnd() * 140.0 - 20.0, rnd() * 90.0 - 20.0, rnd() * 60.0 - 20.0);
        let (d, _) = tree.nearest(p).unwrap();
        let radius = [0.0, 0.3, 2.0, 7.0, 40.0][k % 5] * rnd();
        assert_eq!(reaches(p, radius), d <= radius, "radius {radius}, nearest {d}, at {p:?}");
        assert!(reaches(p, d), "at its own distance {d}");
        assert!(d == 0.0 || !reaches(p, f64::from_bits(d.to_bits() - 1)), "a hair under {d}");
    }
    assert!(!reaches(Vec3::new(f64::NAN, 0.0, 0.0), 10.0) && !reaches(Vec3::ZERO, -1.0) && !reaches(Vec3::ZERO, f64::NAN));
    assert!(!TriangleTree::new(&Mesh::default()).any_near(Vec3::ZERO, 1e9, |_| true));
}

/// A tree reading its corners from the mesh it was built over finds what one with its own copy
/// finds: the same nearest triangle, as far, for any point.
#[test]
fn a_tree_over_a_shared_mesh_finds_what_its_own_copy_finds() {
    let mut seed = 0x1234_5678_9abc_def1u64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut mesh = Mesh::default();
    for _ in 0..3000 {
        let c = Vec3::new(rnd() * 100.0, rnd() * 50.0, rnd() * 20.0);
        let base = mesh.positions.len() as u32;
        for _ in 0..3 {
            mesh.positions.push(c + Vec3::new(rnd() * 6.0 - 3.0, rnd() * 6.0 - 3.0, rnd() * 6.0 - 3.0));
        }
        mesh.triangles.push([base, base + 1, base + 2]);
    }
    mesh.positions.push(Vec3::new(f64::NAN, 0.0, 0.0));
    let n = mesh.positions.len() as u32;
    mesh.triangles.push([0, 1, n - 1]);
    let own = TriangleTree::new(&mesh);
    // Some of its triangles alone (every third, and the one not finite): the tree of those.
    let some: Vec<u32> = (0..mesh.triangles.len() as u32).filter(|i| i % 3 == 0).collect();
    let picked: Vec<[u32; 3]> = some.iter().map(|&i| mesh.triangles[i as usize]).collect();
    let own_some = TriangleTree::of(&mesh.positions, &picked);
    let mesh = std::sync::Arc::new(mesh);
    let shared = TriangleTree::over(mesh.clone());
    let shared_some = TriangleTree::over_some(mesh, &some);
    assert_eq!((shared.len(), own.len()), (3000, 3000), "the triangle with a corner not finite left out");
    assert_eq!((shared_some.len(), own_some.len()), (1000, 1000));
    for _ in 0..500 {
        let p = Vec3::new(rnd() * 140.0 - 20.0, rnd() * 90.0 - 20.0, rnd() * 60.0 - 20.0);
        assert_eq!(shared.nearest(p), own.nearest(p), "{p:?}");
        // The same triangle as far: named by its place in the mesh, not among those picked.
        assert_eq!(shared_some.nearest(p), own_some.nearest(p).map(|(d, t)| (d, some[t as usize])), "{p:?}");
    }
}

/// Of triangles exactly as near, `nearest` gives the first in the mesh, however the tree was
/// built: two faces meeting at an edge, a point out over the edge exactly as far from both.
#[test]
fn of_triangles_exactly_as_near_the_first_in_the_mesh_is_taken() {
    let p = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
    // A floor and a wall meeting along x = 0, the point out over the edge at 45°.
    let positions = vec![p(0.0, 0.0, 0.0), p(0.0, 10.0, 0.0), p(10.0, 0.0, 0.0), p(0.0, 0.0, -10.0)];
    let at = p(-1.0, 5.0, 1.0);
    for triangles in [vec![[0, 2, 1], [0, 1, 3]], vec![[0, 1, 3], [0, 2, 1]]] {
        let tree = TriangleTree::of(&positions, &triangles);
        assert_eq!(tree.nearest(at), Some((2f64.sqrt(), 0)), "the first of the two: {triangles:?}");
    }
}

/// One tree of a mesh's triangles sorted into kinds finds, among some kinds within a reach, what a
/// tree over those triangles alone finds; and its boxes in single precision lose no triangle of a
/// mesh far from the origin.
#[test]
fn a_tree_of_kinds_finds_what_a_tree_of_each_kinds_triangles_finds() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let far = Vec3::new(123_456.789, -98_765.432_1, 5_555.5);
    let mut mesh = Mesh::default();
    let mut kinds = Vec::new();
    for i in 0..4000u32 {
        let c = far + Vec3::new(rnd() * 100.0, rnd() * 50.0, rnd() * 20.0);
        let base = mesh.positions.len() as u32;
        for _ in 0..3 {
            mesh.positions.push(c + Vec3::new(rnd() * 6.0 - 3.0, rnd() * 6.0 - 3.0, rnd() * 6.0 - 3.0));
        }
        mesh.triangles.push([base, base + 1, base + 2]);
        // 27 kinds, and every 40th triangle of none.
        kinds.push(if i % 40 == 0 { u8::MAX } else { (i % 27) as u8 });
    }
    let mesh = std::sync::Arc::new(mesh);
    let all = TriangleTree::over_kinds(mesh.clone(), &kinds);
    let plain = TriangleTree::over(mesh.clone());
    for round in 0..600 {
        let p = far + Vec3::new(rnd() * 140.0 - 20.0, rnd() * 90.0 - 20.0, rnd() * 60.0 - 20.0);
        assert_eq!(all.nearest(p), plain.nearest(p), "{p:?}");
        let want: u32 = if round % 3 == 0 { 1 << (round % 27) } else { (1 << (round % 27)) | (1 << ((round / 3) % 27)) | (1 << 26) };
        let which: Vec<u32> = (0..kinds.len() as u32).filter(|&i| kinds[i as usize] < KINDS && want & (1 << kinds[i as usize]) != 0).collect();
        let alone = TriangleTree::over_some(mesh.clone(), &which);
        let reach = if round % 2 == 0 { f64::INFINITY } else { 4.0 };
        assert_eq!(all.nearest_of(p, want, reach), alone.nearest(p).filter(|(d, _)| *d <= reach), "{p:?} kinds {want:b} reach {reach}");
    }
}

/// A large mesh's tree, its halves split on threads of their own, is the tree one thread makes:
/// its triangles in the same order, every triangle in a leaf, and the same nearest triangle for any point.
#[test]
fn a_tree_split_on_threads_is_the_tree_one_thread_makes() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let (mut positions, mut triangles) = (Vec::new(), Vec::new());
    for _ in 0..(SPLIT_BESIDE * 3) {
        let c = Vec3::new(rnd() * 1000.0, rnd() * 500.0, rnd() * 200.0);
        let base = positions.len() as u32;
        for _ in 0..3 {
            positions.push(c + Vec3::new(rnd() * 6.0 - 3.0, rnd() * 6.0 - 3.0, rnd() * 6.0 - 3.0));
        }
        triangles.push([base, base + 1, base + 2]);
    }
    let split = TriangleTree::of(&positions, &triangles);
    let one = TriangleTree::of_split(&positions, &triangles, 0);
    let deeper = TriangleTree::of_split(&positions, &triangles, 3);
    assert_eq!(split.ids, one.ids, "the same order");
    assert_eq!(deeper.ids, one.ids);
    let used = |tree: &TriangleTree| tree.nodes.iter().filter(|n| n.leaf()).map(|n| (n.b - n.a) as usize).sum::<usize>();
    assert_eq!((used(&split), used(&deeper), used(&one)), (one.len(), one.len(), one.len()), "every triangle in one leaf");
    for _ in 0..500 {
        let p = Vec3::new(rnd() * 1100.0 - 50.0, rnd() * 600.0 - 50.0, rnd() * 300.0 - 50.0);
        assert_eq!(split.nearest(p), one.nearest(p), "{p:?}");
        assert_eq!(deeper.nearest(p), one.nearest(p), "{p:?}");
    }
}

/// A ray looks in a few leaves, not at every triangle; and the tree for rays is small: for a scan
/// of 28 million triangles its nodes and the triangles' order are 150 MB.
#[test]
fn the_tree_for_rays_tries_few_triangles_and_is_small() {
    let n = 300u32;
    // A bumpy sheet, as a scan of a wall gives it.
    let height = |i: u32, j: u32| 0.2 * f64::from((i.wrapping_mul(73_856_093) ^ j.wrapping_mul(19_349_663)) % 1000) / 1000.0;
    let positions = (0..=n).flat_map(|j| (0..=n).map(move |i| Vec3::new(f64::from(i), f64::from(j), height(i, j)))).collect();
    let at = |i: u32, j: u32| j * (n + 1) + i;
    let triangles: Vec<[u32; 3]> = (0..n)
        .flat_map(|j| (0..n).flat_map(move |i| [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]]))
        .collect();
    let mesh = std::sync::Arc::new(Mesh { tri_face: vec![0; triangles.len()], positions, triangles, ..Default::default() });
    let tree = TriangleTree::for_rays(mesh.clone()).unwrap();
    let (mut most, mut met) = (0, 0);
    for k in 0..900u32 {
        let to = Vec3::new(f64::from(k % 30) * 10.0 + 0.37, f64::from(k / 30) * 10.0 + 0.61, 0.1);
        let o = to + Vec3::new(f64::from(k % 7) * 20.0 - 60.0, f64::from(k % 11) * 10.0 - 50.0, 200.0);
        let mut tried = 0;
        let hit = tree.first_along_counted(o, to - o, &mut tried);
        assert_eq!(hit, mesh.raycast(o, to - o), "{o:?} to {to:?}");
        met += usize::from(hit.is_some());
        most = most.max(tried);
    }
    assert_eq!(met, 900);
    assert!(most <= 16 * RAY_LEAF, "a ray tried {most} of {} triangles", mesh.triangles.len());
    // The tree keeps its triangles' order and its nodes, and reads the corners from the mesh.
    assert!(matches!(&tree.tris, Corners::Shared(m) if std::sync::Arc::ptr_eq(m, &mesh)) && tree.kinds.is_empty());
    assert_eq!((tree.ids.len(), tree.nodes.len()), (mesh.triangles.len(), most_nodes(mesh.triangles.len(), RAY_LEAF, &mut HashMap::new())));
    let bytes = |n: usize| n * size_of::<u32>() + most_nodes(n, RAY_LEAF, &mut HashMap::new()) * size_of::<Node>();
    assert_eq!(bytes(28_000_000), 149_748_700);
}

#[test]
fn a_mesh_and_its_copy_are_identical() {
    let a = cuboid(Vec3::ZERO, Vec3::new(40.0, 30.0, 10.0));
    let c = compare(&a, &a.clone(), &CompareOptions::default(), &serial);
    assert!(c.regions.is_empty(), "{:?}", c.regions);
    // The same triangles: nothing but rounding apart.
    assert!(c.a_to_b.max < 1e-9 && c.b_to_a.max < 1e-9, "{} {}", c.a_to_b.max, c.b_to_a.max);
    // Sampled at the requested spacing: the whole surface, and nothing beyond the tolerance.
    assert!((c.a_to_b.area - 2.0 * (1200.0 + 400.0 + 300.0)).abs() < 1e-6, "{}", c.a_to_b.area);
    assert_eq!(c.a_to_b.beyond_area, 0.0);
    assert_eq!(c.spacing, 0.5);
}

#[test]
fn a_box_moved_up_has_material_only_it_has_on_top_and_none_below() {
    // b is a moved 0.3 up: a slab 40 x 30 x 0.3 of each side.
    let a = cuboid(Vec3::ZERO, Vec3::new(40.0, 30.0, 10.0));
    let b = cuboid(Vec3::new(0.0, 0.0, 0.3), Vec3::new(40.0, 30.0, 10.3));
    let c = compare(&a, &b, &CompareOptions::default(), &serial);
    assert_eq!(c.regions.len(), 2, "{:?}", c.regions);
    assert!((c.a_to_b.max - 0.3).abs() < 1e-9 && (c.b_to_a.max - 0.3).abs() < 1e-9);
    for r in &c.regions {
        // Integrated along lines 0.18 mm apart: the slab's rim falls between them.
        assert!((r.volume - 360.0).abs() < 360.0 * 0.01, "{r:?}");
        assert_eq!(r.lines.axis, 2);
        assert_eq!(r.lines.skipped, 0);
        let z = if r.side == Side::OnlyInA { 0.15 } else { 10.15 };
        assert!(r.center.dist(Vec3::new(20.0, 15.0, z)) < 0.1, "{r:?}");
        assert!((r.bbox.min.z - (z - 0.15)).abs() < 1e-9 && (r.bbox.max.z - (z + 0.15)).abs() < 1e-9, "{r:?}");
        // Each slab is bounded by the bottom (top) of both meshes, and by the 0.3 mm of the sides
        // of the one that reaches further, less what lies within the tolerance of the other.
        let (outer, inner) = if r.side == Side::OnlyInA { (r.area_a, r.area_b) } else { (r.area_b, r.area_a) };
        assert!((outer - (1200.0 + 140.0 * 0.29)).abs() < 2.0 && (inner - 39.98 * 29.98).abs() < 2.0, "{r:?}");
    }
    let sides: Vec<Side> = c.regions.iter().map(|r| r.side).collect();
    assert!(sides.contains(&Side::OnlyInA) && sides.contains(&Side::OnlyInB));
}

#[test]
fn a_box_inside_another_is_material_only_the_outer_one_has() {
    // No surface of one is near the other's: one region, the shell between them.
    let a = cuboid(Vec3::ZERO, Vec3::new(20.0, 20.0, 20.0));
    let b = cuboid(Vec3::new(5.0, 5.0, 5.0), Vec3::new(15.0, 15.0, 15.0));
    let c = compare(&a, &b, &CompareOptions::default(), &serial);
    assert_eq!(c.regions.len(), 1, "{:?}", c.regions);
    let r = &c.regions[0];
    assert_eq!(r.side, Side::OnlyInA);
    assert!((r.volume - 7000.0).abs() < 7000.0 * 0.01, "{}", r.volume);
    assert!(r.center.dist(Vec3::new(10.0, 10.0, 10.0)) < 1e-2, "{:?}", r.center);
    assert_eq!(r.faces_a.len(), 6);
    assert_eq!(r.faces_b.len(), 6);
}

#[test]
fn a_tight_budget_coarsens_the_spacing() {
    let a = cuboid(Vec3::ZERO, Vec3::new(400.0, 300.0, 100.0));
    let o = CompareOptions { max_points: 20_000, ..CompareOptions::default() };
    let c = compare(&a, &a, &o, &serial);
    assert!(c.spacing > 0.5, "{}", c.spacing);
    assert!((5_000..=24_000).contains(&c.a_to_b.points), "{}", c.a_to_b.points);
    assert!(c.regions.is_empty());
}

#[test]
fn compare_until_stops_without_running_unstarted_work() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let a = cuboid(Vec3::ZERO, Vec3::new(40.0, 30.0, 10.0));
    let b = cuboid(Vec3::new(0.0, 0.0, 0.5), Vec3::new(40.0, 30.0, 10.5));
    let checks = AtomicUsize::new(0);
    let ran = AtomicUsize::new(0);
    let each = |n: usize, job: &(dyn Fn(usize) + Sync)| {
        for i in 0..n {
            ran.fetch_add(1, Ordering::Relaxed);
            job(i);
        }
    };
    let res = compare_until(&a, &b, &CompareOptions::default(), &each, &|| checks.fetch_add(1, Ordering::Relaxed) >= 4);
    assert!(res.is_none());
    // Stopped before scheduling later passes (deviate/sided/region_volume): well below full 6+ jobs.
    assert!(ran.load(Ordering::Relaxed) <= 3, "ran {} jobs", ran.load(Ordering::Relaxed));
}
