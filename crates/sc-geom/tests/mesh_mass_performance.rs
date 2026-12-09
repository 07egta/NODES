use solidcraft_geom::{MassProperties, Mesh, Vec3};
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::hint::black_box;
use std::time::Instant;

fn box_mesh(origin: Vec3, size: Vec3) -> Mesh {
    let positions = [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.], [0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]]
        .map(|[x, y, z]| origin + Vec3::new(x * size.x, y * size.y, z * size.z));
    Mesh {
        positions: positions.to_vec(),
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
        ..Mesh::default()
    }
}

fn near(got: f64, expected: f64, rel: f64) {
    assert!(got.is_finite() && (got - expected).abs() <= rel * expected.abs(), "got {got:e}, expected {expected:e}");
}

#[test]
fn boxes_at_tiny_huge_and_translated_scales() {
    for (s, origin) in
        [(1e-50, Vec3::ZERO), (1e-8, Vec3::ZERO), (1.0, Vec3::new(2_f64.powi(40), -2_f64.powi(40), 2_f64.powi(40))), (1e50, Vec3::ZERO)]
    {
        let size = Vec3::new(s, 2. * s, 3. * s);
        let mut mesh = box_mesh(origin, size);
        mesh.positions.push(Vec3::new(1e300, 0., 0.)); // Unreferenced.
        for _ in 0..2 {
            let (got, area) = mesh.mass_properties_with_area().unwrap();
            let volume = 6. * s.powi(3);
            near(got.volume, volume, 2e-13);
            near(area, 22. * s.powi(2), 2e-13);
            let expected = origin + size * 0.5;
            assert!((got.centroid - expected).len() <= 2e-13 * s);
            for (i, m) in [6.5, 5., 2.5].into_iter().enumerate() {
                near(got.inertia[i][i], m * s.powi(5), 3e-13);
            }
            for (i, j) in [(0, 1), (0, 2), (1, 2)] {
                assert_eq!(got.inertia[i][j], got.inertia[j][i]);
                assert!(got.inertia[i][j].abs() <= 3e-13 * s.powi(5));
            }
            assert_eq!(mesh.mass_properties().unwrap(), got);
            for t in &mut mesh.triangles {
                t.swap(1, 2);
            }
        }
    }
}

#[test]
fn long_box_keeps_small_axial_inertia() {
    let got = box_mesh(Vec3::ZERO, Vec3::new(1e12, 2., 3.)).mass_properties().unwrap();
    near(got.inertia[0][0], 6e12 * 13. / 12., 1e-12);
}

#[test]
fn closed_validation_and_signed_cavity() {
    let unit = box_mesh(Vec3::ZERO, Vec3::new(1., 1., 1.));
    let mut open = unit.clone();
    open.triangles.pop();
    assert!(open.mass_properties_with_area().is_none());
    let mut bad = unit.clone();
    bad.triangles[0][0] = u32::MAX;
    assert!(bad.mass_properties_with_area().is_none());
    let mut bad = unit.clone();
    bad.positions[0].x = f64::NAN;
    assert!(bad.mass_properties_with_area().is_none());
    let mut bad = unit.clone();
    bad.triangles.push(bad.triangles[0]);
    assert!(bad.mass_properties_with_area().is_none());
    let mut bad = unit.clone();
    bad.triangles[0].swap(1, 2);
    assert!(bad.mass_properties_with_area().is_none());
    let mut bad = unit;
    bad.triangles.push([0, 0, 0]);
    assert!(bad.mass_properties_with_area().is_none());

    let mut shell = box_mesh(Vec3::ZERO, Vec3::new(3., 3., 3.));
    let mut hole = box_mesh(Vec3::new(1., 1., 1.), Vec3::new(1., 1., 1.));
    for t in &mut hole.triangles {
        t.swap(1, 2);
    }
    shell.append(&hole, 0);
    let (p, area) = shell.mass_properties_with_area().unwrap();
    near(p.volume, 26., 1e-13);
    near(area, 60., 1e-13);
    near(p.inertia[0][0], 40.5 - 1. / 6., 1e-13);
    assert!((p.centroid - Vec3::new(1.5, 1.5, 1.5)).len() < 1e-13);
}

// Closed regular n-gonal prism. The polygon, not the ideal circle, has an
// analytic area, volume and inertia. Generation is outside the timed region.
fn prism(n: usize) -> Mesh {
    let mut positions = Vec::with_capacity(2 * n + 2);
    for z in [0., 2.] {
        for i in 0..n {
            let (sin, cos) = (TAU * i as f64 / n as f64).sin_cos();
            positions.push(Vec3::new(cos, sin, z));
        }
    }
    positions.extend([Vec3::ZERO, Vec3::Z * 2.]);
    let mut triangles = Vec::with_capacity(4 * n);
    let n = u32::try_from(n).unwrap();
    for i in 0..n {
        let j = (i + 1) % n;
        triangles.extend([[2 * n, j, i], [2 * n + 1, i + n, j + n], [i, j, j + n], [i, j + n, i + n]]);
    }
    Mesh { positions, triangles, ..Mesh::default() }
}

fn expected_prism(n: usize) -> (f64, f64, f64) {
    let theta = TAU / n as f64;
    let v = n as f64 * theta.sin(); // polygon area * height 2
    let area = v + 4. * n as f64 * (theta / 2.).sin();
    let iz = v * (2. + theta.cos()) / 6.;
    (v, area, iz)
}

fn check_prism(p: MassProperties, area: f64, n: usize) {
    let (v, a, iz) = expected_prism(n);
    near(p.volume, v, 2e-8);
    near(area, a, 2e-8);
    near(p.inertia[2][2], iz, 2e-8);
    near(p.inertia[0][0], iz / 2. + v / 3., 2e-8);
    near(p.inertia[1][1], iz / 2. + v / 3., 2e-8);
    assert!((p.centroid - Vec3::Z).len() < 2e-8);
}

#[test]
fn large_closed_prism_matches_polygon_integrals() {
    let n = 32_769;
    let mesh = prism(n);
    let (p, area) = mesh.mass_properties_with_area().unwrap();
    check_prism(p, area, n);
    assert_eq!(mesh.mass_properties().unwrap(), p);
}

// Baseline: the exact pre-change directed-edge validation and integration
// formula from main f19b5ba, plus one independent area pass.
fn baseline(mesh: &Mesh) -> Option<(MassProperties, f64)> {
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    for t in &mesh.triangles {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *edges.entry((a, b)).or_insert(0) += 1;
        }
    }
    if edges.is_empty() || edges.iter().any(|(&(a, b), n)| *n != 1 || edges.get(&(b, a)) != Some(&1)) {
        return None;
    }
    let origin = mesh.tri(mesh.triangles.first()?)?[0];
    let xyz = |v: Vec3| [v.x, v.y, v.z];
    let (mut v6, mut first, mut second) = (0.0, Vec3::ZERO, [[0.0f64; 3]; 3]);
    for t in &mesh.triangles {
        let [a, b, c] = mesh.tri(t)?.map(|p| p - origin);
        let det = a.dot(b.cross(c));
        v6 += det;
        first += (a + b + c) * det;
        let (p, s) = ([xyz(a), xyz(b), xyz(c)], xyz(a + b + c));
        for (i, row) in second.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell += det / 120.0 * (p.iter().map(|q| q[i] * q[j]).sum::<f64>() + s[i] * s[j]);
            }
        }
    }
    if !(v6.abs() / 6.0 > 1e-12) {
        return None;
    }
    let volume = v6.abs() / 6.;
    let c = first / (4. * v6);
    let xyz = xyz(c);
    let mut about = [[0.; 3]; 3];
    for (i, row) in about.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = v6.signum() * second[i][j] - volume * xyz[i] * xyz[j];
        }
    }
    let trace = about[0][0] + about[1][1] + about[2][2];
    let inertia = std::array::from_fn(|i| std::array::from_fn(|j| (if i == j { trace } else { 0. }) - about[i][j]));
    let area = mesh.triangles.iter().filter_map(|t| mesh.tri(t)).map(|[a, b, c]| (b - a).cross(c - a).len() * 0.5).sum();
    Some((MassProperties { volume, centroid: origin + c, inertia }, area))
}

fn timed(f: impl Fn() -> (MassProperties, f64), runs: usize, n: usize) -> f64 {
    let mut times = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        let (p, a) = black_box(f());
        times.push(start.elapsed().as_secs_f64());
        check_prism(p, a, n);
    }
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

/// Run separately for 1M and 10M triangles with adequate RAM:
/// NODES_MASS_TRIANGLES=1000000 cargo test --release --locked -p solidcraft-geom --test mesh_mass_performance benchmark -- --ignored --nocapture
/// NODES_MASS_TRIANGLES=10000000 cargo test --release --locked -p solidcraft-geom --test mesh_mass_performance benchmark -- --ignored --nocapture
#[test]
#[ignore = "opt-in large memory/release benchmark; legacy table has 3 directed edges per triangle"]
fn benchmark() {
    let triangles = std::env::var("NODES_MASS_TRIANGLES").ok().and_then(|s| s.parse::<usize>().ok()).unwrap_or(1_000_000);
    assert!((4..=10_000_000).contains(&triangles) && triangles % 4 == 0);
    let n = triangles / 4;
    let mesh = prism(n);
    let runs = 3;
    let old = timed(|| baseline(black_box(&mesh)).unwrap(), runs, n);
    let new = timed(|| black_box(&mesh).mass_properties_with_area().unwrap(), runs, n);
    eprintln!("triangles={triangles}, runs={runs}, baseline_median_s={old:.6}, candidate_median_s={new:.6}, speedup={:.3}", old / new);
}
