use solidcraft_geom::{Aabb3, Bvh, Mesh, MeshIndex, Vec3};
use std::cell::Cell;
use std::hint::black_box;
use std::time::Instant;

fn point_box(x: f64) -> Aabb3 {
    let p = Vec3::new(x, 0., 0.);
    Aabb3 { min: p, max: p }
}

#[test]
fn ray_broad_phase_does_not_drop_extreme_valid_candidates() {
    let tiny = f64::from_bits(1);
    for (o, d, x, expected) in [
        (0., tiny, tiny, 1.),
        (0., -tiny, -tiny, 1.),
        (-f64::MAX, f64::MAX, f64::MAX, 2.),
        (f64::MAX, -f64::MAX, -f64::MAX, 2.),
    ] {
        let index = Bvh::new(&[point_box(x)]);
        assert_eq!(index.nearest(Vec3::new(o, 0., 0.), Vec3::new(d, 0., 0.), |_| Some(expected)), Some((expected, 0)));
    }
    let index = Bvh::new(&[point_box(1.), point_box(1.)]);
    assert_eq!(index.nearest(Vec3::ZERO, Vec3::new(1., 0., 0.), |_| Some(1.)), Some((1., 0)));
    assert_eq!(index.nearest(Vec3::ZERO, Vec3::new(-1., 0., 0.), |_| Some(1.)), None);
}

fn grid(n: u32) -> Mesh {
    let mut mesh = Mesh::default();
    for y in 0..=n {
        for x in 0..=n {
            mesh.positions.push(Vec3::new(f64::from(x), f64::from(y), 0.));
        }
    }
    for y in 0..n {
        for x in 0..n {
            let k = y * (n + 1) + x;
            mesh.triangles.extend([[k, k + 1, k + n + 2], [k, k + n + 2, k + n + 1]]);
        }
    }
    mesh
}

fn bounds(mesh: &Mesh) -> Vec<Aabb3> {
    mesh.triangles.iter().map(|t| t.iter().map(|&i| mesh.positions[i as usize]).collect()).collect()
}

fn box_distance2(b: &Aabb3, p: Vec3) -> f64 {
    let axis = |x: f64, lo: f64, hi: f64| (lo - x).max(x - hi).max(0.);
    let x = axis(p.x, b.min.x, b.max.x);
    let y = axis(p.y, b.min.y, b.max.y);
    let z = axis(p.z, b.min.z, b.max.z);
    x * x + y * y + z * z
}

fn run_queries(mesh: &Mesh, n: u32, samples: usize, fixture: &str) {
    let boxes = bounds(mesh);
    let rays: Vec<_> = (0..16)
        .map(|i| Vec3::new(f64::from((i * 17) % n) + 0.25, f64::from((i * 31) % n) + 0.75, 10.))
        .chain([Vec3::new(-1., -1., 10.)])
        .collect();
    let dir = Vec3::new(0., 0., -1.);
    let regions: Vec<_> = rays
        .iter()
        .map(|p| Aabb3 { min: Vec3::new(p.x - 0.5, p.y - 0.5, -1.), max: Vec3::new(p.x + 0.5, p.y + 0.5, 1.) })
        .collect();
    let mut build = Vec::new();
    let mut ray = Vec::new();
    let mut scan = Vec::new();
    let mut box_build = Vec::new();
    let mut region = Vec::new();
    let mut region_scan = Vec::new();
    let mut nearest = Vec::new();
    let mut nearest_scan = Vec::new();
    let mut candidate_count = 0usize;
    for _ in 0..samples {
        let time = Instant::now();
        let index = MeshIndex::new(black_box(mesh));
        build.push(time.elapsed().as_secs_f64());
        let time = Instant::now();
        let actual: Vec<_> = rays.iter().map(|&p| black_box(index.raycast(mesh, p, dir))).collect();
        ray.push(time.elapsed().as_secs_f64());
        let time = Instant::now();
        let expected: Vec<_> = rays.iter().map(|&p| black_box(mesh.raycast(p, dir))).collect();
        scan.push(time.elapsed().as_secs_f64());
        assert_eq!(actual, expected);

        let time = Instant::now();
        let tree = Bvh::new(black_box(&boxes));
        box_build.push(time.elapsed().as_secs_f64());
        let time = Instant::now();
        let actual: Vec<Vec<u32>> = regions
            .iter()
            .map(|r| {
                let mut found = Vec::new();
                tree.visit(
                    |b| b.meets(r),
                    |id| {
                        if boxes[id as usize].meets(r) {
                            found.push(id);
                        }
                    },
                );
                found.sort_unstable();
                found
            })
            .collect();
        region.push(time.elapsed().as_secs_f64());
        let time = Instant::now();
        let expected: Vec<Vec<u32>> =
            regions.iter().map(|r| boxes.iter().enumerate().filter(|(_, b)| b.meets(r)).map(|(i, _)| i as u32).collect()).collect();
        region_scan.push(time.elapsed().as_secs_f64());
        assert_eq!(actual, expected);
        candidate_count = actual.iter().map(Vec::len).sum();

        // Nearest AABB, not nearest triangle. Include ties when pruning.
        let time = Instant::now();
        let actual: Vec<_> = rays
            .iter()
            .map(|&p| {
                let best = Cell::new((f64::INFINITY, u32::MAX));
                tree.visit(
                    |b| box_distance2(b, p) <= best.get().0,
                    |id| {
                        let candidate = (box_distance2(&boxes[id as usize], p), id);
                        if candidate < best.get() {
                            best.set(candidate);
                        }
                    },
                );
                best.get()
            })
            .collect();
        nearest.push(time.elapsed().as_secs_f64());
        let time = Instant::now();
        let expected: Vec<_> = rays
            .iter()
            .map(|&p| {
                boxes
                    .iter()
                    .enumerate()
                    .map(|(id, b)| (box_distance2(b, p), id as u32))
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                    .unwrap()
            })
            .collect();
        nearest_scan.push(time.elapsed().as_secs_f64());
        assert_eq!(actual, expected);
    }
    for (name, mut values) in [
        ("mesh_build", build),
        ("ray_batch", ray),
        ("ray_scan_batch", scan),
        ("box_build", box_build),
        ("region_batch", region),
        ("region_scan_batch", region_scan),
        ("nearest_aabb_batch", nearest),
        ("nearest_aabb_scan_batch", nearest_scan),
    ] {
        values.sort_by(f64::total_cmp);
        println!(
            "fixture={fixture} triangles={} queries={} candidates={} phase={} samples={} p50_s={:.9} p95_s={:.9} all_s={values:?}",
            mesh.triangles.len(),
            rays.len(),
            candidate_count,
            name,
            samples,
            values[(samples * 50).div_ceil(100) - 1],
            values[(samples * 95).div_ceil(100) - 1]
        );
    }
}

#[test]
fn spatial_query_small_oracle() {
    let mut mesh = grid(12);
    run_queries(&mesh, 12, 1, "flat");
    for p in &mut mesh.positions {
        p.z = (p.x + p.y) * 0.125;
    }
    run_queries(&mesh, 12, 1, "deformed");
}

#[test]
#[ignore = "release timing; large meshes and brute-force oracle"]
fn spatial_query_large_benchmark() {
    for n in [224, 708] {
        let mut mesh = grid(n);
        run_queries(&mesh, n, 7, "flat");
        for p in &mut mesh.positions {
            p.z = (p.x + p.y) * 0.0009765625;
        }
        run_queries(&mesh, n, 7, "deformed");
    }
}
