use solidcraft_geom::{MassProperties, Mesh, MeshMeasure, Vec3};

const BOX_TRIANGLES: [[u32; 3]; 12] = [
    [0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7],
    [0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5],
    [2, 3, 7], [2, 7, 6], [3, 0, 4], [3, 4, 7],
];

fn append_box(mesh: &mut Mesh, origin: Vec3, [u, v, w]: [Vec3; 3], reverse: bool) {
    let base = u32::try_from(mesh.positions.len()).unwrap();
    mesh.positions.extend([
        origin, origin + u, origin + u + v, origin + v,
        origin + w, origin + u + w, origin + u + v + w, origin + v + w,
    ]);
    mesh.triangles.extend(BOX_TRIANGLES.map(|mut t| {
        if reverse {
            t.swap(1, 2);
        }
        t.map(|i| i + base)
    }));
}

fn box_mesh(origin: Vec3, axes: [Vec3; 3], reverse: bool) -> Mesh {
    let mut mesh = Mesh::default();
    append_box(&mut mesh, origin, axes, reverse);
    mesh
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!((actual - expected).abs() <= tolerance, "actual={actual:e}, expected={expected:e}, tolerance={tolerance:e}");
}

fn vec_close(actual: Vec3, expected: Vec3, tolerance: f64) {
    for (a, b) in [actual.x, actual.y, actual.z].into_iter().zip([expected.x, expected.y, expected.z]) {
        close(a, b, tolerance);
    }
}

#[test]
fn analytic_box_area_volume_centroid_inertia_at_large_offsets() {
    let axes = [Vec3::X * 2.0, Vec3::Y * 3.0, Vec3::Z * 5.0];
    for offset in [Vec3::ZERO, Vec3::new(2_f64.powi(40), -2_f64.powi(40), 2_f64.powi(40))] {
        for reverse in [false, true] {
            let mesh = box_mesh(offset, axes, reverse);
            let expected_center = offset + Vec3::new(1.0, 1.5, 2.5);
            let measure = mesh.measure();
            close(measure.volume, if reverse { -30.0 } else { 30.0 }, 1e-10);
            close(measure.area, 62.0, 1e-10);
            vec_close(measure.centroid, expected_center, 1e-10);
            let (props, area) = mesh.mass_properties_with_area().unwrap();
            assert_eq!(props, mesh.mass_properties().unwrap());
            close(area, 62.0, 1e-10);
            close(props.volume, 30.0, 1e-10);
            vec_close(props.centroid, expected_center, 1e-10);
            for (i, row) in props.inertia.iter().enumerate() {
                for (j, &value) in row.iter().enumerate() {
                    close(value, if i == j { [85.0, 72.5, 32.5][i] } else { 0.0 }, 1e-10);
                    assert_eq!(value, props.inertia[j][i]);
                }
            }
        }
    }
}

#[test]
fn small_box_and_existing_minimum_volume_contract() {
    let scale = 1e-3_f64;
    let mesh = box_mesh(Vec3::ZERO, [Vec3::X * 2.0, Vec3::Y * 3.0, Vec3::Z * 5.0].map(|v| v * scale), false);
    let (props, area) = mesh.mass_properties_with_area().unwrap();
    close(props.volume, 30.0 * scale.powi(3), 1e-20);
    close(area, 62.0 * scale.powi(2), 1e-16);
    vec_close(props.centroid, Vec3::new(1.0, 1.5, 2.5) * scale, 1e-15);
    for (i, row) in props.inertia.iter().enumerate() {
        for (j, &value) in row.iter().enumerate() {
            close(value, if i == j { [85.0, 72.5, 32.5][i] * scale.powi(5) } else { 0.0 }, 1e-25);
        }
    }
    let tiny = box_mesh(Vec3::ZERO, [Vec3::X, Vec3::Y, Vec3::Z].map(|v| v * 1e-5), false);
    assert!(tiny.mass_properties().is_none());
    assert!(tiny.mass_properties_with_area().is_none());
    close(tiny.measure().volume, 1e-15, 1e-28);
}

#[test]
fn open_mesh_keeps_world_origin_definition_and_skips_bad_indices() {
    let o = Vec3::new(2_f64.powi(40), -2_f64.powi(40), 2_f64.powi(40));
    let mut mesh = Mesh {
        positions: vec![o, o + Vec3::X * 2.0, o + Vec3::Y * 3.0],
        triangles: vec![[0, 1, 2], [0, 1, u32::MAX]],
        ..Mesh::default()
    };
    for reverse in [false, true] {
        let m = mesh.measure();
        close(m.volume, if reverse { -o.z } else { o.z }, 1e-6);
        close(m.area, 3.0, 1e-12);
        vec_close(m.centroid, o * 0.75 + Vec3::new(0.5, 0.75, 0.0), 1e-6);
        assert!(mesh.mass_properties_with_area().is_none());
        mesh.triangles[0].swap(1, 2);
    }
    let empty = Mesh::default().measure();
    assert_eq!(empty, MeshMeasure::default());
}

#[test]
fn signed_cavity_and_multiple_reduction_blocks() {
    let origin = Vec3::new(2_f64.powi(38), -2_f64.powi(38), 2_f64.powi(38));
    let one = [Vec3::X, Vec3::Y, Vec3::Z];
    let mut mesh = box_mesh(origin, one.map(|v| v * 3.0), false);
    append_box(&mut mesh, origin + Vec3::new(1.0, 1.0, 1.0), one, true);
    // Add equal positive/negative shells at the same position with independent indices.
    // Edge validation is unchanged, so only their signed moments cancel.
    for i in 0..20 {
        let p = origin + Vec3::X * (4.0 + i as f64 * 2.0);
        append_box(&mut mesh, p, one, false);
        append_box(&mut mesh, p, one, true);
    }
    // Interleave the triangles so paired directed edges do not lie in one summation block.
    mesh.triangles.sort_unstable_by_key(|t| (t[0] % 8, t[1] % 8, t[2] % 8));
    let m = mesh.measure();
    let (p, area) = mesh.mass_properties_with_area().unwrap();
    for v in [m.volume, p.volume] {
        close(v, 26.0, 1e-10);
    }
    for a in [m.area, area] {
        close(a, 54.0 + 6.0 + 40.0 * 6.0, 1e-10);
    }
    for c in [m.centroid, p.centroid] {
        vec_close(c, origin + Vec3::new(1.5, 1.5, 1.5), 1e-10);
    }
    for (i, row) in p.inertia.iter().enumerate() {
        for (j, &value) in row.iter().enumerate() {
            close(value, if i == j { 40.5 - 1.0 / 6.0 } else { 0.0 }, 1e-8);
        }
    }
}

#[test]
fn invalid_closed_geometry_is_not_certified() {
    let mut mesh = box_mesh(Vec3::ZERO, [Vec3::X, Vec3::Y, Vec3::Z], false);
    mesh.positions.push(Vec3::new(f64::NAN, f64::INFINITY, f64::NAN));
    assert!(mesh.mass_properties_with_area().is_some(), "unreferenced points are irrelevant");
    mesh.positions[0].x = f64::NAN;
    assert!(mesh.mass_properties_with_area().is_none());
    mesh.positions[0] = Vec3::ZERO;
    mesh.triangles.pop();
    assert!(mesh.mass_properties_with_area().is_none());
    mesh.triangles.push([3, 4, u32::MAX]);
    assert!(mesh.mass_properties_with_area().is_none());
}

fn legacy_measure(mesh: &Mesh) -> MeshMeasure {
    let (mut v6, mut area, mut c) = (0.0, 0.0, Vec3::ZERO);
    for t in &mesh.triangles {
        let Some([a, b, cc]) = mesh.tri(t) else { continue };
        let d = a.dot(b.cross(cc));
        v6 += d;
        c += (a + b + cc) * d;
        area += (b - a).cross(cc - a).len() * 0.5;
    }
    let centroid = if v6.abs() > 1e-12 { c / (4.0 * v6) } else { mesh.bounds().center() };
    MeshMeasure { volume: v6 / 6.0, area, centroid }
}

// Baseline from main f19b5ba, including identical closed-edge validation.
fn legacy_mass(mesh: &Mesh) -> Option<MassProperties> {
    let mut edges = std::collections::HashMap::<(u32, u32), u32>::new();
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
    let sign = v6.signum();
    let volume = v6.abs() / 6.0;
    let centroid = first / (4.0 * v6);
    let c = xyz(centroid);
    let mut about = [[0.0f64; 3]; 3];
    for (i, row) in about.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = sign * second[i][j] - volume * c[i] * c[j];
        }
    }
    let trace = about[0][0] + about[1][1] + about[2][2];
    let mut inertia = [[0.0f64; 3]; 3];
    for (i, row) in inertia.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = if i == j { trace } else { 0.0 } - about[i][j];
        }
    }
    let centroid = origin + centroid;
    let finite = volume.is_finite() && centroid.is_finite() && inertia.iter().flatten().all(|x| x.is_finite());
    finite.then_some(MassProperties { volume, centroid, inertia })
}

/// Explicit opt-in: the retained topology validator may require substantial memory at 10M.
#[test]
#[ignore = "large release benchmark; run explicitly with --ignored --nocapture"]
fn benchmark_mesh_mass_properties() {
    use std::{hint::black_box, time::Instant};
    let target: usize = std::env::var("NODES_MESH_BENCH_TRIANGLES").ok().and_then(|s| s.parse().ok()).unwrap_or(1_000_000);
    assert!((12..=10_000_000).contains(&target));
    let boxes = target.div_ceil(12);
    let mut mesh = Mesh { positions: Vec::with_capacity(boxes * 8), triangles: Vec::with_capacity(boxes * 12), ..Mesh::default() };
    for i in 0..boxes {
        let o = Vec3::new((i % 128) as f64 * 2.0, ((i / 128) % 128) as f64 * 2.0, (i / (128 * 128)) as f64 * 2.0);
        append_box(&mut mesh, o, [Vec3::X, Vec3::Y, Vec3::Z], false);
    }
    let now = Instant::now();
    let old_measure = black_box(legacy_measure(black_box(&mesh)));
    let old_measure_time = now.elapsed();
    let now = Instant::now();
    let new_measure = black_box(black_box(&mesh).measure());
    let new_measure_time = now.elapsed();
    let now = Instant::now();
    let old = black_box(legacy_mass(black_box(&mesh))).unwrap();
    let old_area = black_box(legacy_measure(black_box(&mesh))).area;
    let old_combined_time = now.elapsed();
    let now = Instant::now();
    let (new, new_area) = black_box(black_box(&mesh).mass_properties_with_area()).unwrap();
    let new_combined_time = now.elapsed();
    let volume = boxes as f64;
    for v in [old_measure.volume, new_measure.volume, old.volume, new.volume] {
        close(v, volume, volume * 1e-9);
    }
    for a in [old_measure.area, new_measure.area, old_area, new_area] {
        close(a, volume * 6.0, volume * 1e-9);
    }
    // Independent analytic reference: each unit cube has inertia 1/6 on its diagonal;
    // add the parallel-axis contribution of its center, using exact half-integer coordinates.
    let (mut first, mut second) = ([0.0; 3], [[0.0; 3]; 3]);
    for i in 0..boxes {
        let c = [(i % 128) as f64 * 2.0 + 0.5, ((i / 128) % 128) as f64 * 2.0 + 0.5, (i / (128 * 128)) as f64 * 2.0 + 0.5];
        for j in 0..3 {
            first[j] += c[j];
            for k in 0..3 {
                second[j][k] += c[j] * c[k];
            }
        }
    }
    let center = Vec3::new(first[0], first[1], first[2]) / volume;
    vec_close(new.centroid, center, 1e-6);
    let mut covariance = [[0.0; 3]; 3];
    for j in 0..3 {
        for k in 0..3 {
            covariance[j][k] = second[j][k] - first[j] * first[k] / volume;
        }
    }
    let expected = [
        [volume / 6.0 + covariance[1][1] + covariance[2][2], -covariance[0][1], -covariance[0][2]],
        [-covariance[0][1], volume / 6.0 + covariance[0][0] + covariance[2][2], -covariance[1][2]],
        [-covariance[0][2], -covariance[1][2], volume / 6.0 + covariance[0][0] + covariance[1][1]],
    ];
    let scale = expected[0][0].max(expected[1][1]).max(expected[2][2]);
    let mut old_error: f64 = 0.0;
    let mut new_error: f64 = 0.0;
    for ((a, b), reference) in new.inertia.iter().flatten().zip(old.inertia.iter().flatten()).zip(expected.iter().flatten()) {
        close(*a, *reference, scale * 1e-9);
        old_error = old_error.max((b - reference).abs());
        new_error = new_error.max((a - reference).abs());
    }
    eprintln!("max absolute inertia error: legacy={old_error:e}, fused={new_error:e}");
    eprintln!(
        "triangles={} vertices={} legacy_measure={old_measure_time:?} new_measure={new_measure_time:?} legacy_mass_plus_area={old_combined_time:?} fused={new_combined_time:?}",
        mesh.triangles.len(), mesh.positions.len()
    );
}
