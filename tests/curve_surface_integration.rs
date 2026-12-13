//! Independent analytic checks at the curve/surface kernel boundary.
use nodes::{
    curve_geometry::{CurveGeometry, NurbsCurve},
    engine::Evaluator,
    model::{Curve, Graph, NodeKind as K, Value},
    persistence,
    surface_kernel::{NurbsSurface, Surface},
};
use std::f64::consts::{PI, TAU};

fn near(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "{a} != {b}, tolerance {tol}");
}
fn point_near(a: [f64; 3], b: [f64; 3], tol: f64) {
    for i in 0..3 {
        near(a[i], b[i], tol);
    }
}
fn curve(g: CurveGeometry, steps: usize) -> Curve {
    Curve {
        points: g.preview(steps, &|| false).unwrap(),
        closed: g.closed().unwrap(),
        geometry: Some(g),
    }
}
fn first(e: &nodes::engine::Evaluation, id: u64) -> &Value {
    e.outputs[&id]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .next()
        .unwrap()
}

#[test]
fn circle_extrusion_uses_exact_controls_not_preview_samples() {
    for segments in [8., 16., 96., 256.] {
        let mut graph = Graph::default();
        let c = graph.add(K::Circle, [0.; 2]).unwrap();
        graph
            .node_mut(c)
            .unwrap()
            .params
            .extend([("radius".into(), 3.), ("segments".into(), segments)]);
        let s = graph.add(K::SurfaceExtrude, [0.; 2]).unwrap();
        graph
            .node_mut(s)
            .unwrap()
            .params
            .insert("height".into(), 7.);
        graph.connect(c, s, "curve").unwrap();
        let iso = graph.add(K::SurfaceIsoCurve, [0.; 2]).unwrap();
        graph.node_mut(iso).unwrap().params.extend([
            ("axis".into(), 1.),
            ("t".into(), 0.4),
            ("steps".into(), 8.),
        ]);
        graph.connect(s, iso, "surface").unwrap();
        let length = graph.add(K::CurveLength, [0.; 2]).unwrap();
        graph.connect(iso, length, "curve").unwrap();
        let e = Evaluator::default().evaluate(&graph, &|| false);
        let Value::Surface(surface) = first(&e, s) else {
            panic!("surface expected")
        };
        for i in 0..=32 {
            let p = surface
                .geometry()
                .evaluate(i as f64 / 32., 0.4)
                .unwrap()
                .point;
            near(p[0].hypot(p[1]), 3., 2e-13);
            near(p[2], 2.8, 2e-13);
        }
        let Value::Curve(iso) = first(&e, iso) else {
            panic!("curve expected")
        };
        assert!(iso.geometry.is_some());
        assert_eq!(iso.points.len(), 8);
        near(first(&e, length).number().unwrap(), 3. * TAU, 1e-8);
    }
}

#[test]
fn rational_tensor_isocurves_preserve_native_knots_and_derivatives() {
    let w = 0.5_f64.sqrt();
    let n = NurbsSurface::new(
        3,
        2,
        2,
        1,
        vec![2., 2., 2., 5., 5., 5.],
        vec![-2., -2., 3., 3.],
        vec![
            [1., 0., 0.],
            [1., 0., 4.],
            [1., 1., 0.],
            [1., 1., 4.],
            [0., 1., 0.],
            [0., 1., 4.],
        ],
        vec![1., 1., w, w, 1., 1.],
    )
    .unwrap();
    for fixed_u in [false, true] {
        for fixed in [0., 0.21, 1.] {
            let iso = n.iso_curve(fixed_u, fixed).unwrap();
            for i in 0..=20 {
                let t = i as f64 / 20.;
                let sample = if fixed_u {
                    n.evaluate(fixed, t)
                } else {
                    n.evaluate(t, fixed)
                }
                .unwrap();
                let derivatives = iso.derivatives(t).unwrap();
                point_near(derivatives[0], sample.point, 2e-13);
                point_near(
                    derivatives[1],
                    if fixed_u { sample.dv } else { sample.du },
                    2e-12,
                );
            }
        }
    }
}

#[test]
fn analytic_isocurve_loci_lengths_and_poles_are_explicit() {
    let cases = [
        (Surface::sphere(3.).unwrap(), true, 0.3, 3. * PI),
        (Surface::sphere(3.).unwrap(), false, 0.5, 3. * TAU),
        (Surface::torus(7., 2.).unwrap(), true, 0.4, 2. * TAU),
        (Surface::torus(7., 2.).unwrap(), false, 0., 9. * TAU),
        (Surface::frustum(3., 5., 4.).unwrap(), false, 0.5, 4. * TAU),
        (
            Surface::frustum(3., 5., 4.).unwrap(),
            true,
            0.4,
            20_f64.sqrt(),
        ),
    ];
    for (s, constant_u, t, expected) in cases {
        let g = s.iso_geometry(constant_u, t).unwrap();
        near(g.length_table(&|| false).unwrap().total(), expected, 1e-7);
        let a = if constant_u {
            s.evaluate(t, 0.)
        } else {
            s.evaluate(0., t)
        }
        .unwrap()
        .point;
        let b = if constant_u {
            s.evaluate(t, 1.)
        } else {
            s.evaluate(1., t)
        }
        .unwrap()
        .point;
        point_near(g.point(0.).unwrap(), a, 1e-12);
        point_near(g.point(1.).unwrap(), b, 1e-12);
    }
    let sphere = Surface::sphere(3.).unwrap();
    assert!(sphere.iso_geometry(false, 0.).is_err());
    assert!(sphere.iso_geometry(false, 1.).is_err());
    assert!(sphere.iso_curve(true, 0.2, 8, &|| true).is_err());
}

#[test]
fn ruled_rational_surface_is_euclidean_linear_in_v() {
    let g = CurveGeometry::circle([0.; 3], [0., 0., 1.], 2.).unwrap();
    let h = g.affine(|p| [2. * p[0] + 1., 2. * p[1] - 3., 5.]).unwrap();
    let a = curve(g.clone(), 4);
    let b = curve(h.clone(), 128);
    let surface = NurbsSurface::ruled(&a, &b, false).unwrap();
    for i in 0..=24 {
        let u = i as f64 / 24.;
        for v in [0., 0.2, 0.7, 1.] {
            let p = g.point(u).unwrap();
            let q = h.point(u).unwrap();
            point_near(
                surface.evaluate(u, v).unwrap().point,
                std::array::from_fn(|k| (1. - v) * p[k] + v * q[k]),
                2e-12,
            );
        }
    }
    let backwards = curve(h.reversed(), 16);
    let aligned = NurbsSurface::ruled(&a, &backwards, true).unwrap();
    point_near(
        aligned.evaluate(0.32, 0.6).unwrap().point,
        surface.evaluate(0.32, 0.6).unwrap().point,
        2e-12,
    );
    let trimmed = curve(g.subcurve(0.1, 0.8).unwrap(), 16);
    assert!(NurbsSurface::ruled(&trimmed, &b, false).is_err());
    let unequal = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[0., 0., 0.], [1., 1., 0.], [2., 0., 0.]],
            vec![1., 2., 1.],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .unwrap(),
    );
    let equal = CurveGeometry::nurbs(
        NurbsCurve::bezier(vec![[0., 0., 2.], [1., 1., 2.], [2., 0., 2.]]).unwrap(),
    );
    assert!(NurbsSurface::ruled(&curve(unequal, 16), &curve(equal, 16), false).is_err());
}

#[test]
fn exact_curve_surface_workflow_survives_save_and_recompute() {
    let mut project = persistence::Project::new("Exact curve and surface", Graph::default());
    let c = project.graph.add(K::Circle, [0.; 2]).unwrap();
    let s = project.graph.add(K::SurfaceExtrude, [0.; 2]).unwrap();
    project.graph.connect(c, s, "curve").unwrap();
    let i = project.graph.add(K::SurfaceIsoCurve, [0.; 2]).unwrap();
    project
        .graph
        .node_mut(i)
        .unwrap()
        .params
        .insert("axis".into(), 1.);
    project.graph.connect(s, i, "surface").unwrap();
    let path =
        std::env::temp_dir().join(format!("nodes-exact-surface-{}.morph", std::process::id()));
    persistence::save(&path, &project).unwrap();
    let mut loaded = persistence::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let mut evaluator = Evaluator::default();
    let before = evaluator.evaluate(&loaded.graph, &|| false);
    loaded
        .graph
        .node_mut(c)
        .unwrap()
        .params
        .insert("radius".into(), 11.);
    let after = evaluator.evaluate(&loaded.graph, &|| false);
    assert_ne!(first(&before, i), first(&after, i));
    let Value::Curve(c) = first(&after, i) else {
        panic!("curve expected")
    };
    near(
        c.geometry
            .as_ref()
            .unwrap()
            .length_table(&|| false)
            .unwrap()
            .total(),
        11. * TAU,
        1e-7,
    );
}

#[test]
fn editable_exact_cylinder_example_loads_and_evaluates() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/surface-exact-cylinder.morph");
    let project = persistence::load(&path).unwrap();
    let e = Evaluator::default().evaluate(&project.graph, &|| false);
    for (id, result) in &e.outputs {
        assert!(result.is_ok(), "example node {id}: {result:?}");
    }
    near(first(&e, 4).number().unwrap(), 24. * TAU, 1e-7);
    assert_eq!(e.outputs[&3].as_ref().unwrap().item_count(), 16);
}

#[test]
fn surface_tessellation_preserves_nonuniform_polyline_corners() {
    use nodes::curve_geometry::{cross, norm, sub};
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0., 0., 0.], [4., 0., 0.], [4., 2., 0.]],
            vec![1.; 3],
            vec![0., 0., 0.23, 1., 1.],
        )
        .unwrap(),
    );
    let h = g.affine(|p| [p[0], p[1], 3.]).unwrap();
    let surface = Surface::nurbs(NurbsSurface::ruled(&curve(g, 4), &curve(h, 16), false).unwrap());
    let mesh = surface.tessellate(4, 4, &|| false).unwrap();
    assert!(mesh.vertices.contains(&[4., 0., 0.]));
    let area: f64 = mesh
        .triangles
        .iter()
        .map(|&[i, j, k]| {
            norm(cross(
                sub(mesh.vertices[j as usize], mesh.vertices[i as usize]),
                sub(mesh.vertices[k as usize], mesh.vertices[i as usize]),
            )) / 2.
        })
        .sum();
    near(area, 18., 1e-11);
}

// Test-only composition of the existing point adapters. This is not a
// production Pullback/Pushup implementation or a continuous error bound.
fn pull_sample(surface: &Value, point: [f64; 3]) -> [f64; 2] {
    let point = Value::Point(point);
    let output =
        nodes::gh_curve_surface::run_item(K::SurfaceClosestUv, &[surface, &point], &|| false)
            .unwrap();
    assert_eq!(output.len(), 2);
    [output[0].number().unwrap(), output[1].number().unwrap()]
}

fn roundtrip_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

fn check_uv_path(
    surface: Surface,
    oracle: impl Fn(f64, f64) -> [f64; 3],
    uv_tol: f64,
    xyz_tol: f64,
) {
    let value = Value::Surface(std::sync::Arc::new(
        nodes::surface_kernel::SurfaceValue::new(surface.clone(), &|| false).unwrap(),
    ));
    let mut max_error = 0_f64;
    for reversed in [false, true] {
        // A non-isoparametric quadratic UV path, away from ambiguous poles
        // and seams. Reversed traversal must preserve point correspondence.
        let mut previous_u: Option<f64> = None;
        for i in 0..=16 {
            let t = (if reversed { 16 - i } else { i }) as f64 / 16.;
            let u = 0.125 + 0.5 * t;
            let v = 0.2 + 0.6 * t * t;
            let expected = oracle(u, v);
            let pushed = surface.evaluate(u, v).unwrap().point;
            point_near(pushed, expected, 1e-11);

            // UV->XYZ->UV and independent XYZ->UV->XYZ.
            for point in [pushed, expected] {
                let [actual_u, actual_v] = pull_sample(&value, point);
                near(actual_u, u, uv_tol);
                near(actual_v, v, uv_tol);
                let back = surface.evaluate(actual_u, actual_v).unwrap().point;
                let error = roundtrip_distance(back, expected);
                assert!(error <= xyz_tol, "round-trip error {error} > {xyz_tol}");
                max_error = max_error.max(error);
            }
            let actual_u = pull_sample(&value, expected)[0];
            if let Some(previous) = previous_u {
                assert!(if reversed {
                    actual_u < previous
                } else {
                    actual_u > previous
                });
            }
            previous_u = Some(actual_u);
        }
    }
    println!(
        "{} sampled round-trip max XYZ error: {max_error:e}",
        surface.name()
    );
}

#[test]
fn uv_curve_roundtrip_skew_plane_and_native_nurbs() {
    let plane = Surface::from_plane(
        nodes::surface_kernel::PlaneSurface::new([1., -2., 3.], [4., 2., 0.], [-1., 3., 2.])
            .unwrap(),
    );
    check_uv_path(
        plane,
        |u, v| [1. + 4. * u - v, -2. + 2. * u + 3. * v, 3. + 2. * v],
        1e-10,
        1e-9,
    );

    let n = NurbsSurface::new(
        2,
        2,
        1,
        1,
        vec![2., 2., 5., 5.],
        vec![-3., -3., 7., 7.],
        vec![[0., 0., 0.], [0., 6., 0.], [4., 0., 0.], [4., 6., 0.]],
        vec![1.; 4],
    )
    .unwrap();
    assert_eq!(n.native_domain(), [[2., 5.], [-3., 7.]]);
    let s = Surface::nurbs(n);
    assert_eq!(s.domain(), [[0., 1.], [0., 1.]]);
    check_uv_path(s, |u, v| [4. * u, 6. * v, 0.], 1e-7, 1e-6);
}

#[test]
fn uv_curve_roundtrip_cylinder_and_sphere() {
    check_uv_path(
        Surface::frustum(3., 3., 5.).unwrap(),
        |u, v| [3. * (TAU * u).cos(), 3. * (TAU * u).sin(), 5. * v],
        1e-7,
        1e-6,
    );
    check_uv_path(
        Surface::sphere(3.).unwrap(),
        |u, v| {
            let latitude = PI * (v - 0.5);
            [
                3. * latitude.cos() * (TAU * u).cos(),
                3. * latitude.cos() * (TAU * u).sin(),
                3. * latitude.sin(),
            ]
        },
        1e-7,
        1e-6,
    );
}

#[test]
fn uv_curve_roundtrip_distinguishes_projection_from_invalid_pushup_domain() {
    let surface = Surface::plane(8., 6.).unwrap();
    let value = Value::Surface(std::sync::Arc::new(
        nodes::surface_kernel::SurfaceValue::new(surface.clone(), &|| false).unwrap(),
    ));
    // Pullback projects an off-surface point to the bounded support; it
    // cannot recover the normal offset in the subsequent pushup.
    let original = [5., 0., 2.];
    let [u, v] = pull_sample(&value, original);
    near(u, 1., 1e-12);
    near(v, 0.5, 1e-12);
    let back = surface.evaluate(u, v).unwrap().point;
    point_near(back, [4., 0., 0.], 1e-12);
    near(roundtrip_distance(original, back), 5_f64.sqrt(), 1e-12);

    for [u, v] in [
        [-0.01, 0.5],
        [1.01, 0.5],
        [0.5, -0.01],
        [0.5, 1.01],
        [f64::NAN, 0.5],
        [0.5, f64::INFINITY],
    ] {
        assert!(surface.evaluate(u, v).is_err());
    }
    for [u, v] in [[0., 0.], [1., 0.], [0., 1.], [1., 1.]] {
        point_near(
            surface.evaluate(u, v).unwrap().point,
            [-4. + 8. * u, -3. + 6. * v, 0.],
            1e-12,
        );
    }
    let point = Value::Point(original);
    assert!(
        nodes::gh_curve_surface::run_item(K::SurfaceClosestUv, &[&value, &point], &|| true)
            .is_err()
    );
}

#[test]
fn uv_curve_pushup_chord_error_is_not_zero_even_with_exact_vertices() {
    let surface = Surface::frustum(3., 3., 5.).unwrap();
    // Quarter circle at constant V: a polygon with N equal angle segments
    // has analytically known maximum sagitta at each segment midpoint.
    let mut previous = f64::INFINITY;
    for segments in [8, 32, 128] {
        let mut maximum = 0_f64;
        for i in 0..segments {
            let a = 0.125 + 0.25 * i as f64 / segments as f64;
            let b = 0.125 + 0.25 * (i + 1) as f64 / segments as f64;
            let p = surface.evaluate(a, 0.4).unwrap().point;
            let q = surface.evaluate(b, 0.4).unwrap().point;
            let chord_midpoint = std::array::from_fn(|k| (p[k] + q[k]) / 2.);
            let angle = TAU * (a + b) / 2.;
            let exact_midpoint = [3. * angle.cos(), 3. * angle.sin(), 2.];
            maximum = maximum.max(roundtrip_distance(chord_midpoint, exact_midpoint));
        }
        let expected = 3. * (1. - (PI / (4. * segments as f64)).cos());
        near(maximum, expected, 1e-12);
        assert!(maximum > 0. && maximum < previous);
        println!("{segments} cylinder segments: chord sagitta {maximum:e}");
        previous = maximum;
    }
}
