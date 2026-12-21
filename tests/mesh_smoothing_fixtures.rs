//! Independent analytic fixtures for the legacy Laplacian and Taubin APIs.
use nodes::mesh_fabrication::{run_item, smooth};
use nodes::mesh_tools::taubin;
use nodes::model::{Mesh, NodeKind, Value};
use std::sync::Arc;
use std::time::Instant;

fn go() -> bool {
    false
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-12,
        "actual={actual}, expected={expected}"
    );
}

fn fan() -> Mesh {
    Mesh {
        vertices: vec![
            [-1., -1., -0.0],
            [1., -1., 0.],
            [1., 1., 0.],
            [-1., 1., 0.],
            [0., 0., 1.],
            [9., -0.0, 2.],
        ],
        triangles: vec![[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]],
    }
}

fn octahedron() -> Mesh {
    Mesh {
        vertices: vec![
            [1., 0., 0.],
            [0., 1., 0.],
            [-1., 0., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
            [0., 0., -1.],
        ],
        triangles: vec![
            [0, 1, 4],
            [1, 2, 4],
            [2, 3, 4],
            [3, 0, 4],
            [1, 0, 5],
            [2, 1, 5],
            [3, 2, 5],
            [0, 3, 5],
        ],
    }
}

fn same_topology(original: &Mesh, result: &Mesh) {
    assert_eq!(original.vertices.len(), result.vertices.len());
    assert_eq!(original.triangles, result.triangles);
}

fn fixed_bits(original: &Mesh, result: &Mesh, indices: &[usize]) {
    for &i in indices {
        assert_eq!(
            original.vertices[i].map(f64::to_bits),
            result.vertices[i].map(f64::to_bits)
        );
    }
}

fn volume(m: &Mesh) -> f64 {
    // Independent signed tetrahedral determinant, not a production mass API.
    m.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| m.vertices[i as usize]);
            (a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.
        })
        .sum::<f64>()
        .abs()
}

#[test]
fn open_fan_boundary_and_isolated_vertex_are_bitwise_fixed() {
    let m = fan();
    for steps in [1, 2, 5, 20] {
        let result = smooth(&m, steps, 0.25, &go).unwrap();
        same_topology(&m, &result);
        fixed_bits(&m, &result, &[0, 1, 2, 3, 5]);
        near(result.vertices[4][0], 0.);
        near(result.vertices[4][1], 0.);
        near(result.vertices[4][2], 0.75_f64.powi(steps as i32));
    }
    let t = taubin(&m, 2, 0.25, true, &go).unwrap();
    same_topology(&m, &t);
    fixed_bits(&m, &t, &[0, 1, 2, 3, 5]);
    // The only movable vertex sees four fixed neighbors with z=0.
    near(t.vertices[4][2], (49.0_f64 / 52.).powi(2));
    let free = taubin(&m, 1, 0.25, false, &go).unwrap();
    same_topology(&m, &free);
    assert_ne!(free.vertices[0], m.vertices[0]);
    fixed_bits(&m, &free, &[5]);
}

#[test]
fn closed_octahedron_has_analytic_shrinkage_not_exact_volume_preservation() {
    let m = octahedron();
    near(volume(&m), 4. / 3.);
    for steps in [1, 2, 5] {
        let l = smooth(&m, steps, 0.25, &go).unwrap();
        let t = taubin(&m, steps, 0.25, true, &go).unwrap();
        same_topology(&m, &l);
        same_topology(&m, &t);
        let l_scale = 0.75_f64.powi(steps as i32);
        let t_scale = (49.0_f64 / 52.).powi(steps as i32);
        // Every vertex's four neighbors average to the origin.
        for ((original, laplacian), taubin) in m.vertices.iter().zip(&l.vertices).zip(&t.vertices) {
            for ((&p, &a), &b) in original.iter().zip(laplacian).zip(taubin) {
                near(a, p * l_scale);
                near(b, p * t_scale);
            }
        }
        near(volume(&l), (4. / 3.) * l_scale.powi(3));
        near(volume(&t), (4. / 3.) * t_scale.powi(3));
        assert!(volume(&l) < volume(&t) && volume(&t) < volume(&m));
    }
}

#[test]
fn no_op_settings_preserve_all_bits_and_invalid_settings_fail() {
    let mut m = octahedron();
    m.vertices[0][1] = -0.0;
    for (iterations, amount) in [(0, 0.5), (20, 0.)] {
        let out = smooth(&m, iterations, amount, &go).unwrap();
        same_topology(&m, &out);
        fixed_bits(&m, &out, &[0, 1, 2, 3, 4, 5]);
    }
    for (iterations, amount) in [(21, 0.25), (1, -0.1), (1, 1.1), (1, f64::NAN)] {
        assert!(smooth(&m, iterations, amount, &go).is_err());
    }
    // At full strength the octahedron collapses to a single point.
    assert!(smooth(&m, 1, 1., &go).is_err());
    assert!(smooth(&m, 0, 0., &|| true).is_err());
    assert!(taubin(&m, 0, 0.25, true, &go).is_err());
    assert!(taubin(&m, 201, 0.25, true, &go).is_err());
    assert!(taubin(&m, 1, f64::NAN, true, &go).is_err());
    m.triangles[0][0] = 99;
    assert!(smooth(&m, 0, 0., &go).is_err());
}

#[test]
fn node_rejects_non_integer_or_out_of_range_iterations() {
    let mesh = Value::Mesh(Arc::new(fan()));
    let amount = Value::Number(0.25);
    for invalid in [-1., 0.5, 20.5, 21., f64::NAN, f64::INFINITY] {
        assert!(
            run_item(
                NodeKind::MeshSmooth,
                &[&mesh, &Value::Number(invalid), &amount],
                &go,
            )
            .is_err()
        );
    }
    let output = run_item(
        NodeKind::MeshSmooth,
        &[&mesh, &Value::Number(2.), &amount],
        &go,
    )
    .unwrap();
    assert_eq!(output.len(), 1);
    let Value::Mesh(out) = &output[0] else {
        panic!("expected mesh");
    };
    near(out.vertices[4][2], 0.5625);
}

fn checkerboard_grid(side: u32) -> Mesh {
    let mut m = Mesh::default();
    for y in 0..side {
        for x in 0..side {
            let z = if (x + y).is_multiple_of(2) {
                0.25
            } else {
                -0.25
            };
            m.vertices.push([f64::from(x), f64::from(y), z]);
        }
    }
    for y in 0..side - 1 {
        for x in 0..side - 1 {
            let a = y * side + x;
            let b = a + 1;
            let c = a + side;
            let d = c + 1;
            m.triangles.extend([[a, b, d], [a, d, c]]);
        }
    }
    m
}

#[test]
fn medium_grid_twenty_iterations_match_interior_fourier_mode() {
    let side = 64;
    let m = checkerboard_grid(side);
    let start = Instant::now();
    let out = smooth(&m, 20, 0.25, &go).unwrap();
    eprintln!(
        "Laplacian: {} vertices, {} faces, 20 iterations: {:?}",
        m.vertices.len(),
        m.triangles.len(),
        start.elapsed()
    );
    same_topology(&m, &out);
    // More than twenty edges from the boundary: four opposite-sign and two
    // same-sign neighbors, so the checkerboard amplitude scales by 2/3 per pass.
    let center = (32 * side + 32) as usize;
    near(out.vertices[center][0], 32.);
    near(out.vertices[center][1], 32.);
    near(out.vertices[center][2], 0.25 * (2.0_f64 / 3.).powi(20));
    for x in 0..side {
        for i in [x, (side - 1) * side + x, x * side, x * side + side - 1] {
            fixed_bits(&m, &out, &[i as usize]);
        }
    }
}

#[test]
#[ignore = "manual timing; no machine-dependent pass/fail threshold"]
fn benchmark_laplacian_grid() {
    let m = checkerboard_grid(256);
    for iterations in [1, 5, 20] {
        let start = Instant::now();
        let result = smooth(&m, iterations, 0.25, &go).unwrap();
        eprintln!(
            "{} vertices, {} faces, {iterations} iterations: {:?}",
            m.vertices.len(),
            m.triangles.len(),
            start.elapsed()
        );
        same_topology(&m, &result);
    }
}
