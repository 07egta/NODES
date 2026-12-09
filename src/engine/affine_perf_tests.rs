//! Regression and opt-in native measurements for the affine item path.
use super::*;
use std::cell::Cell;
use std::hint::black_box;

fn mesh_value(mesh: Mesh) -> Value {
    Value::Mesh(Arc::new(mesh))
}

fn triangle() -> Value {
    mesh_value(Mesh {
        vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 3., 0.]],
        triangles: vec![[0, 1, 2]],
    })
}

// Pre-change coordinate formula, including the untouched axis.
fn legacy_rotation(p: [f64; 3], angle: f64, axis: usize) -> [f64; 3] {
    let (s, c) = angle.sin_cos();
    match axis {
        0 => [p[0], p[1] * c - p[2] * s, p[1] * s + p[2] * c],
        1 => [p[0] * c + p[2] * s, p[1], -p[0] * s + p[2] * c],
        _ => [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]],
    }
}

// Reproduce the pre-change mapper including the full vertex revalidation.
fn legacy_map(
    source: &Value,
    f: impl Fn([f64; 3]) -> [f64; 3],
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    let Value::Mesh(mesh) = source else {
        return Err("expected benchmark mesh".into());
    };
    let mut vertices = Vec::with_capacity(mesh.vertices.len());
    for (i, p) in mesh.vertices.iter().enumerate() {
        if i % 256 == 0 {
            cancelled(cancel)?;
        }
        let q = f(*p);
        if !finite_point(q) {
            return Err("変形後の座標が大きすぎます。値を小さくしてください。".into());
        }
        vertices.push(q);
    }
    let out = Mesh {
        vertices,
        triangles: mesh.triangles.clone(),
    };
    validate_mesh(&out, cancel)?;
    Ok(mesh_value(out))
}

fn legacy_mirror(source: &Value, axis: usize, keep: bool) -> Result<Value, String> {
    let Value::Mesh(mesh) = source else {
        return Err("expected benchmark mesh".into());
    };
    let mut out = Mesh::default();
    if keep {
        checked_size(
            mesh.vertices.len().saturating_mul(2),
            mesh.triangles.len().saturating_mul(2),
        )?;
        out.vertices.extend(&mesh.vertices);
        out.triangles.extend(&mesh.triangles);
    }
    let offset = out.vertices.len() as u32;
    for (i, p) in mesh.vertices.iter().enumerate() {
        if i % 256 == 0 {
            cancelled(&|| false)?;
        }
        out.vertices.push(reflect(*p, axis));
    }
    out.triangles.extend(
        mesh.triangles
            .iter()
            .map(|t| [t[0] + offset, t[2] + offset, t[1] + offset]),
    );
    validate_mesh(&out, &|| false)?;
    Ok(mesh_value(out))
}

#[test]
fn prepared_rotation_keeps_coordinate_bits() {
    for axis in 0..4 {
        for angle in [0., -0., 0.37, -1.7, std::f64::consts::PI, 1e6] {
            let prepared = axis_rotation(angle, axis);
            for p in [[0., -0., 3.], [1., 2., 3.], [-1e8, 1e-8, 0.]] {
                assert_eq!(
                    prepared(p).map(f64::to_bits),
                    legacy_rotation(p, angle, axis).map(f64::to_bits)
                );
            }
        }
    }
}

#[test]
fn affine_mesh_matches_old_path_and_preserves_errors() {
    let source = triangle();
    let stop = || false;
    for f in [
        (|p: [f64; 3]| [p[0] + 7., p[1] - 2., p[2] + 3.]) as fn([f64; 3]) -> [f64; 3],
        |p| [2. * p[0], 0.5 * p[1], -p[2]],
        |p| [-p[1] + 10., p[0] - 4., p[2]],
        |p| [p[0], p[1], p[2]],
        |_| [0.; 3],
        |_| [f64::NAN, 0., 0.],
        |_| [f64::INFINITY, 0., 0.],
        |_| [1e9 + 1., 0., 0.],
    ] {
        assert_eq!(
            map_affine_shape(&source, f, &stop),
            legacy_map(&source, f, &stop)
        );
    }
    for invalid in [
        Mesh {
            vertices: vec![[0., 0., 0.]],
            triangles: vec![[0, 1, 2]],
        },
        Mesh {
            vertices: vec![[0., 0., 0.]; 3],
            triangles: vec![[0, 1, 2]],
        },
        Mesh::default(),
    ] {
        let source = mesh_value(invalid);
        assert_eq!(
            map_affine_shape(&source, |p| p, &stop),
            legacy_map(&source, |p| p, &stop)
        );
    }
}

#[test]
fn affine_mesh_keeps_cancellation_and_size_limits() {
    let value = mesh_value(Mesh {
        vertices: vec![[0., 0., 0.]; 513],
        triangles: vec![],
    });
    let calls = Cell::new(0usize);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 2
    };
    assert_eq!(
        map_affine_shape(&value, |p| p, &stop),
        Err("計算を停止しました。".into())
    );
    let oversized = mesh_value(Mesh {
        vertices: vec![[0., 0., 0.]; MAX_VERTICES + 1],
        triangles: vec![],
    });
    assert_eq!(
        map_affine_shape(&oversized, |p| p, &|| false),
        legacy_map(&oversized, |p| p, &|| false)
    );
}

#[test]
fn exact_curve_is_not_downgraded_and_non_affine_stays_unchanged() {
    let curve = as_curve(vec![[0., 0., 0.], [2., 0., 0.], [2., 3., 0.]], false)
        .unwrap()
        .remove(0);
    let rotation = axis_rotation(0.37, 2);
    let mapped = map_affine_shape(&curve, &rotation, &|| false).unwrap();
    let (Value::Curve(before), Value::Curve(after)) = (&curve, mapped) else {
        panic!("expected curves");
    };
    assert_eq!(after.closed, before.closed);
    assert_eq!(
        after.points,
        before
            .points
            .iter()
            .copied()
            .map(&rotation)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        after.geometry,
        Some(
            before
                .geometry
                .as_ref()
                .unwrap()
                .affine(|p| legacy_rotation(p, 0.37, 2))
                .unwrap()
        )
    );
    let Value::Curve(nonlinear) = map_shape(&curve, |p| p, &|| false).unwrap() else {
        panic!("expected curve");
    };
    assert!(nonlinear.geometry.is_none());
}

#[test]
fn mirror_preserves_winding_order_keep_and_limit() {
    let source = triangle();
    for axis in 0..4 {
        for keep in [false, true] {
            let got = mirror(&source, axis, keep, &|| false).unwrap();
            assert_eq!(got, vec![legacy_mirror(&source, axis, keep).unwrap()]);
            let Value::Mesh(m) = &got[0] else {
                panic!("expected mesh");
            };
            let expected = if keep { [3, 5, 4] } else { [0, 2, 1] };
            assert_eq!(m.triangles.last(), Some(&expected));
        }
    }
    let too_large_to_duplicate = mesh_value(Mesh {
        vertices: vec![[0., 0., 0.]; MAX_VERTICES / 2 + 1],
        triangles: vec![],
    });
    assert!(mirror(&too_large_to_duplicate, 0, true, &|| false).is_err());
}

#[test]
fn rotate_and_radial_array_dispatch_match_legacy_results() {
    let source = triangle();
    let angle = Value::Number(37.);
    let axis = Value::Number(2.);
    let stop = || false;
    let rotated = run(NodeKind::Rotate, &[&source, &angle, &axis], &stop).unwrap();
    let expected = legacy_map(
        &source,
        |p| legacy_rotation(p, 37_f64.to_radians(), 2),
        &stop,
    )
    .unwrap();
    assert_eq!(rotated, vec![expected]);

    let count = Value::Number(3.);
    let total = Value::Number(360.);
    let copies = run(NodeKind::RadialArray, &[&source, &count, &total], &stop).unwrap();
    assert_eq!(copies.len(), 3);
    assert_eq!(copies[0], source);
    for (i, copy) in copies.iter().enumerate().skip(1) {
        let rad = 360_f64.to_radians() * i as f64 / 3.;
        let expected = legacy_map(&source, |p| legacy_rotation(p, rad, 2), &stop).unwrap();
        assert_eq!(copy, &expected);
    }
}

fn measure(
    label: &str,
    sources: &[Value],
    before: impl Fn(&Value) -> Result<Value, String>,
    after: impl Fn(&Value) -> Result<Value, String>,
) {
    // Verify all 1,000,000 coordinates and all face indices outside the timer.
    for source in sources {
        assert_eq!(before(source).unwrap(), after(source).unwrap(), "{label}");
    }
    let timed = |f: &dyn Fn(&Value) -> Result<Value, String>| {
        let start = Instant::now();
        for source in sources {
            black_box(f(black_box(source)).unwrap());
        }
        start.elapsed().as_secs_f64() * 1000.
    };
    // Warm up both implementations; alternate order to reduce thermal bias.
    black_box(timed(&before));
    black_box(timed(&after));
    let mut old = Vec::new();
    let mut new = Vec::new();
    for trial in 0..7 {
        if trial % 2 == 0 {
            old.push(timed(&before));
            new.push(timed(&after));
        } else {
            new.push(timed(&after));
            old.push(timed(&before));
        }
    }
    old.sort_by(f64::total_cmp);
    new.sort_by(f64::total_cmp);
    println!(
        "{label}: old={:.3} ms new={:.3} ms speedup={:.3}x (median of 7; exact Value equality)",
        old[3],
        new[3],
        old[3] / new[3]
    );
}

#[test]
#[ignore = "release benchmark; run manually with --ignored --nocapture"]
fn bench_affine_million_vertices() {
    // Four independent 500x500 grids, each within the existing item limits.
    // This is a CPU item-path benchmark, not a single graph or cache benchmark.
    let mut sources = Vec::new();
    for tile in 0..4 {
        let mut m = plane(499., 499., 499, &|| false).unwrap();
        for p in &mut m.vertices {
            p[0] += 500. * f64::from(tile);
        }
        assert_eq!(m.vertices.len(), 250_000);
        assert_eq!(m.triangles.len(), 498_002);
        sources.push(mesh_value(m));
    }
    let stop = || false;
    let translate = |p: [f64; 3]| [p[0] + 5., p[1] - 2., p[2] + 3.];
    measure(
        "Move",
        &sources,
        |v| legacy_map(v, translate, &stop),
        |v| map_affine_shape(v, translate, &stop),
    );
    let angle = 37_f64.to_radians();
    measure(
        "Rotate",
        &sources,
        |v| legacy_map(v, |p| legacy_rotation(p, angle, 2), &stop),
        |v| map_affine_shape(v, axis_rotation(angle, 2), &stop),
    );
    let scale = |p: [f64; 3]| [p[0] * 1.5, p[1] * 1.5, p[2] * 1.5];
    measure(
        "Scale",
        &sources,
        |v| legacy_map(v, scale, &stop),
        |v| map_affine_shape(v, scale, &stop),
    );
    // An orthonormal source/target frame mapping with the same operation order
    // as OrientFrames; frame setup is excluded in both arms.
    let from = [7., 8., 9.];
    let to = [10., 20., 30.];
    let src = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    let dst = [[0., 1., 0.], [-1., 0., 0.], [0., 0., 1.]];
    let orient = |p| {
        let local = sub(p, from);
        let q = src.map(|axis| dot(local, axis));
        std::array::from_fn(|j| to[j] + q[0] * dst[0][j] + q[1] * dst[1][j] + q[2] * dst[2][j])
    };
    measure(
        "OrientFrames",
        &sources,
        |v| legacy_map(v, orient, &stop),
        |v| map_affine_shape(v, orient, &stop),
    );
    measure(
        "Mirror",
        &sources,
        |v| legacy_mirror(v, 0, false),
        |v| Ok(mirror(v, 0, false, &stop)?.remove(0)),
    );
}
