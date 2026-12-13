//! Independent analytic node-adapter oracles, not Rhino/GH runtime results.
use nodes::{
    engine::Evaluator,
    model::{Graph, NodeKind as K, Value},
    surface_kernel::{NurbsSurface, Surface, SurfaceValue},
    surface_nodes,
};
use std::{
    f64::consts::{PI, TAU},
    sync::Arc,
};

fn value(s: Surface) -> Value {
    Value::Surface(Arc::new(SurfaceValue::new(s, &|| false).unwrap()))
}

fn call(k: K, s: &Value, parameters: &[f64]) -> Result<Vec<Value>, String> {
    let numbers: Vec<_> = parameters.iter().copied().map(Value::Number).collect();
    let args: Vec<_> = std::iter::once(s).chain(numbers.iter()).collect();
    surface_nodes::run(k, &args, &|| false)
}

fn point(k: K, s: &Value, parameters: &[f64]) -> [f64; 3] {
    let out = call(k, s, parameters).unwrap();
    let Value::Point(p) = &out[0] else {
        panic!("expected a point");
    };
    *p
}

fn scalar(k: K, s: &Value, parameters: &[f64]) -> f64 {
    call(k, s, parameters).unwrap()[0].number().unwrap()
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() <= 2e-10, "{actual} != {expected}");
}

fn near_point(actual: [f64; 3], expected: [f64; 3]) {
    for (a, b) in actual.into_iter().zip(expected) {
        near(a, b);
    }
}

#[test]
fn native_uv_respects_knots_and_legacy_normalized_evaluation() {
    // Piecewise-linear U: [2,3] spans 100 units, [3,6] spans 3.
    let s = value(Surface::nurbs(
        NurbsSurface::new(
            3,
            2,
            1,
            1,
            vec![2., 2., 3., 6., 6.],
            vec![-8., -8., 12., 12.],
            vec![
                [0., 0., 0.],
                [0., 10., 0.],
                [100., 0., 0.],
                [100., 10., 0.],
                [103., 0., 0.],
                [103., 10., 0.],
            ],
            vec![1.; 6],
        )
        .unwrap(),
    ));
    for (u, x) in [(2., 0.), (2.5, 50.), (3., 100.), (4.5, 101.5), (6., 103.)] {
        for (v, y) in [(-8., 0.), (-3., 2.5), (2., 5.), (12., 10.)] {
            near_point(point(K::EvaluateSurface, &s, &[u, v, 1.]), [x, y, 0.]);
            near_point(
                point(K::EvaluateSurface, &s, &[(u - 2.) / 4., (v + 8.) / 20.]),
                [x, y, 0.],
            );
        }
    }
    for args in [
        [1.5, 0., 1.],
        [6.5, 0., 1.],
        [3., -9., 1.],
        [3., 13., 1.],
        [3., 0., 0.],
        [0.5, 0.5, 0.5],
        [f64::NAN, 0., 1.],
        [3., f64::INFINITY, 1.],
    ] {
        assert!(call(K::EvaluateSurface, &s, &args).is_err(), "{args:?}");
    }
}

#[test]
fn native_uv_refuses_collapsed_interior_parameter() {
    let s = value(Surface::nurbs(
        NurbsSurface::new(
            3,
            2,
            1,
            1,
            vec![-1., -1., 0., 1., 1.],
            vec![0., 0., 1., 1.],
            vec![
                [0., 0., 0.],
                [0., 1., 0.],
                [1., 0., 0.],
                [1., 1., 0.],
                [2., 0., 0.],
                [2., 1., 0.],
            ],
            vec![1.; 6],
        )
        .unwrap(),
    ));
    // Native 2^-55 cannot survive the [-1,1] -> [0,1] -> [-1,1]
    // binary64 round trip. Returning the knot point would be misleading.
    assert!(call(K::EvaluateSurface, &s, &[2_f64.powi(-55), 0.5, 1.]).is_err());
    near_point(point(K::EvaluateSurface, &s, &[0., 0.5, 1.]), [1., 0.5, 0.]);
}

#[test]
fn analytic_surface_nodes_preserve_scale_orientation_and_periodic_seams() {
    for radius in [0.01, 5., 10_000.] {
        let plane = value(Surface::plane(2. * radius, 4. * radius).unwrap());
        let sphere = value(Surface::sphere(radius).unwrap());
        let cylinder = value(Surface::frustum(radius, radius, 3. * radius).unwrap());
        let torus = value(Surface::torus(4. * radius, radius).unwrap());
        for u in [0., 0.125, 0.5, 0.875, 1.] {
            let (sin_u, cos_u) = (TAU * u).sin_cos();
            for v in [0., 0.25, 0.5, 0.75, 1.] {
                let (sin_v, cos_v) = (TAU * v).sin_cos();
                let (sin_lat, cos_lat) = (PI * (v - 0.5)).sin_cos();
                for (s, xyz, normal, k_u, k_v) in [
                    (&plane, [2. * u - 1., 4. * v - 2., 0.], [0., 0., 1.], 0., 0.),
                    (
                        &sphere,
                        [cos_lat * cos_u, cos_lat * sin_u, sin_lat],
                        [cos_lat * cos_u, cos_lat * sin_u, sin_lat],
                        -1.,
                        -1.,
                    ),
                    (
                        &cylinder,
                        [cos_u, sin_u, 3. * v],
                        [cos_u, sin_u, 0.],
                        -1.,
                        0.,
                    ),
                    (
                        &torus,
                        [(4. + cos_v) * cos_u, (4. + cos_v) * sin_u, sin_v],
                        [cos_v * cos_u, cos_v * sin_u, sin_v],
                        -cos_v / (4. + cos_v),
                        -1.,
                    ),
                ] {
                    for mode in [0., 1.] {
                        let p = point(K::EvaluateSurface, s, &[u, v, mode]);
                        near_point(p.map(|x| x / radius), xyz);
                    }
                    near_point(point(K::SurfaceDirection, s, &[u, v, 0.]), normal);
                    if std::ptr::eq(s, &sphere) && (v == 0. || v == 1.) {
                        for k in [
                            K::SurfaceGaussianCurvature,
                            K::SurfaceMeanCurvature,
                            K::SurfacePrincipalCurvatures,
                            K::SurfaceUvCondition,
                        ] {
                            assert!(call(k, s, &[u, v]).is_err());
                        }
                        assert!(call(K::SurfaceNormalCurvature, s, &[u, v, 30.]).is_err());
                        continue;
                    }
                    near(
                        scalar(K::SurfaceGaussianCurvature, s, &[u, v]) * radius * radius,
                        k_u * k_v,
                    );
                    near(
                        scalar(K::SurfaceMeanCurvature, s, &[u, v]) * radius,
                        (k_u + k_v) / 2.,
                    );
                    let ks = call(K::SurfacePrincipalCurvatures, s, &[u, v]).unwrap();
                    assert_eq!(ks.len(), 2);
                    near(ks[0].number().unwrap() * radius, k_u.min(k_v));
                    near(ks[1].number().unwrap() * radius, k_u.max(k_v));
                    for angle in [0_f64, 30., 45., 90., 135., -45.] {
                        let (sa, ca) = angle.to_radians().sin_cos();
                        near(
                            scalar(K::SurfaceNormalCurvature, s, &[u, v, angle]) * radius,
                            k_u * ca * ca + k_v * sa * sa,
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn old_graph_without_mode_preserves_default_and_invalid_uv_stays_an_error() {
    let mut graph = Graph::default();
    let plane = graph.add(K::PlaneSurface, [0., 0.]).unwrap();
    let eval = graph.add(K::EvaluateSurface, [0., 0.]).unwrap();
    graph.connect(plane, eval, "surface").unwrap();
    graph.node_mut(eval).unwrap().params.remove("uv_mode");
    let mut evaluator = Evaluator::default();
    let before = evaluator.evaluate(&graph, &|| false);
    assert!(before.outputs[&eval].is_ok());
    graph
        .node_mut(eval)
        .unwrap()
        .params
        .insert("uv_mode".into(), 1.);
    let after = evaluator.evaluate(&graph, &|| false);
    assert_eq!(before.outputs[&eval], after.outputs[&eval]);
    graph.node_mut(eval).unwrap().params.insert("u".into(), 2.);
    let invalid = evaluator.evaluate(&graph, &|| false);
    assert!(invalid.outputs[&eval].is_err());
}
