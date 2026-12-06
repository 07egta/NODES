//! GH1 public-contract checks for curve/surface adapters (Issue #405).
//! Independent geometric expectations; this is not a Rhino executable oracle.
use nodes::curve_geometry::{self as cg, CurveGeometry, NurbsCurve};
use nodes::engine::Evaluator;
use nodes::model::{Curve, Graph, NodeKind as K, Tree, Value};
use nodes::persistence::{Project, decode_project};
use nodes::surface_kernel::{ExactSurface, NurbsSurface, PlaneSurface, Surface, SurfaceValue};
use nodes::{curve_nodes, gh_curve_surface, surface_nodes};
use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_1_SQRT_2, PI, TAU},
    sync::Arc,
};

fn cv(g: CurveGeometry) -> Value {
    Value::Curve(Arc::new(Curve {
        closed: g.closed().unwrap(),
        points: g.preview(4, &|| false).unwrap(),
        geometry: Some(g),
    }))
}
fn quarter() -> CurveGeometry {
    CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[10., 0., 0.], [10., 10., 0.], [0., 10., 0.]],
            vec![1., FRAC_1_SQRT_2, 1.],
            vec![2., 2., 2., 6., 6., 6.],
        )
        .unwrap(),
    )
}
fn sv(s: Surface) -> Value {
    Value::Surface(Arc::new(SurfaceValue::new(s, &|| false).unwrap()))
}
fn curve(kind: K, args: &[Value]) -> Result<Vec<Value>, String> {
    curve_nodes::run_item(kind, &args.iter().collect::<Vec<_>>(), &|| false)
}
fn gh(kind: K, args: &[Value]) -> Result<Vec<Value>, String> {
    gh_curve_surface::run_item(kind, &args.iter().collect::<Vec<_>>(), &|| false)
}
fn surface(kind: K, args: &[Value]) -> Result<Vec<Value>, String> {
    surface_nodes::run(kind, &args.iter().collect::<Vec<_>>(), &|| false)
}
fn n(x: f64) -> Value {
    Value::Number(x)
}
fn p(v: &Value) -> [f64; 3] {
    let Value::Point(point) = v else {
        panic!("expected point");
    };
    *point
}
fn exact(v: &Value) -> &CurveGeometry {
    let Value::Curve(curve) = v else {
        panic!("expected curve");
    };
    curve.geometry.as_ref().expect("exact curve")
}
fn near(a: [f64; 3], b: [f64; 3]) {
    assert!(cg::norm(cg::sub(a, b)) < 1e-8, "{a:?} != {b:?}");
}
fn circle_point(angle: f64) -> [f64; 3] {
    [10. * angle.cos(), 10. * angle.sin(), 0.]
}

#[test]
fn native_parameter_modes_preserve_reversed_orientation_and_bounds() {
    for reverse in [false, true] {
        let mut g = quarter();
        if reverse {
            g = g.reversed();
        }
        let val = cv(g);
        let args = [val.clone(), n(4.), n(1.)];
        near(
            p(&curve(K::CurveEvaluate, &args).unwrap()[0]),
            circle_point(PI / 4.),
        );
        let direction = if reverse { -1. } else { 1. };
        near(
            p(&curve(K::CurveTangent, &args).unwrap()[0]),
            [-direction * FRAC_1_SQRT_2, direction * FRAC_1_SQRT_2, 0.],
        );
        assert!(
            (curve(K::CurveCurvature, &args).unwrap()[0]
                .number()
                .unwrap()
                - 0.1)
                .abs()
                < 1e-10
        );
        assert!(
            curve(K::CurveTorsion, &args).unwrap()[0]
                .number()
                .unwrap()
                .abs()
                < 1e-10
        );
        let legacy = curve(K::CurveEvaluate, &[val.clone(), n(0.5)]).unwrap();
        near(p(&legacy[0]), circle_point(PI / 4.));
        for bad in [1., 7., f64::NAN] {
            assert!(curve(K::CurveEvaluate, &[val.clone(), n(bad), n(1.)]).is_err());
        }
        assert!(curve(K::CurveEvaluate, &[val, n(0.5), n(0.5)]).is_err());
    }
}

#[test]
fn normalized_length_and_legacy_absolute_length() {
    let c = cv(quarter());
    for fraction in [0., 0.25, 0.5, 0.75, 1.] {
        let normalized = curve(K::CurveEvaluateLength, &[c.clone(), n(fraction), n(1.)]).unwrap();
        let length = exact(&c).length_value(&|| false).unwrap();
        let absolute = curve(K::CurveEvaluateLength, &[c.clone(), n(length * fraction)]).unwrap();
        near(p(&normalized[0]), circle_point(fraction * PI / 2.));
        near(p(&absolute[0]), p(&normalized[0]));
    }
    for bad in [-0.1, 1.01, f64::NAN] {
        assert!(curve(K::CurveEvaluateLength, &[c.clone(), n(bad), n(1.)]).is_err());
    }
    assert!(curve(K::CurveEvaluateLength, &[c, n(0.5), n(2.)]).is_err());
}

#[test]
fn frenet_normal_and_binormal_follow_the_curve_not_world_axes() {
    for reverse in [false, true] {
        let mut g = quarter();
        if reverse {
            g = g.reversed();
        }
        let c = cv(g);
        let args = [c.clone(), n(4.), n(1.), n(1.)];
        near(
            p(&curve(K::CurveFrameX, &args).unwrap()[0]),
            [-FRAC_1_SQRT_2, -FRAC_1_SQRT_2, 0.],
        );
        near(
            p(&curve(K::CurveFrameY, &args).unwrap()[0]),
            [0., 0., if reverse { -1. } else { 1. }],
        );
        let legacy_x = curve(K::CurveFrameX, &[c.clone(), n(0.5)]).unwrap();
        let selected_x = curve(K::CurveFrameX, &[c, n(0.5), n(0.), n(0.)]).unwrap();
        near(p(&legacy_x[0]), p(&selected_x[0]));
    }
    let line = cv(CurveGeometry::nurbs(
        NurbsCurve::polyline(vec![[0.; 3], [1., 0., 0.]], false).unwrap(),
    ));
    assert!(curve(K::CurveFrameX, &[line.clone(), n(0.5), n(1.)]).is_err());
    assert!(curve(K::CurveFrameY, &[line, n(0.5), n(1.)]).is_err());

    let helix = cv(
        CurveGeometry::helix([0.; 3], [3., 0., 0.], [0., 3., 0.], [0., 0., 4.], 1., 0.).unwrap(),
    );
    let args = [helix.clone(), n(0.25), n(1.)];
    near(p(&curve(K::CurveFrameX, &args).unwrap()[0]), [0., -1., 0.]);
    let pitch = 4. / TAU;
    let torsion = curve(K::CurveTorsion, &[helix, n(0.25)]).unwrap();
    assert!((torsion[0].number().unwrap() - pitch / (9. + pitch * pitch)).abs() < 1e-10);
}

#[test]
fn exact_trim_preserves_circle_and_reversed_traversal() {
    for reverse in [false, true] {
        let mut g = quarter();
        if reverse {
            g = g.reversed();
        }
        let c = cv(g);
        let result = gh(
            K::CurveTrimEnds,
            &[c.clone(), n(10. * PI / 12.), n(10. * PI / 6.)],
        )
        .unwrap();
        let trimmed = exact(&result[0]);
        assert_eq!(trimmed.as_nurbs().unwrap().degree(), 2);
        let angle = |x| if reverse { PI / 2. - x } else { x };
        near(trimmed.point(0.).unwrap(), circle_point(angle(PI / 12.)));
        near(trimmed.point(1.).unwrap(), circle_point(angle(PI / 3.)));
        assert!((trimmed.length_value(&|| false).unwrap() - 10. * PI / 4.).abs() < 1e-8);
        let no_op = gh(K::CurveTrimEnds, &[c.clone(), n(0.), n(0.)]).unwrap();
        let (Value::Curve(original), Value::Curve(result)) = (&c, &no_op[0]) else {
            panic!("expected curve");
        };
        assert!(Arc::ptr_eq(original, result));
        assert!(gh(K::CurveTrimEnds, &[c.clone(), n(10.), n(10.)]).is_err());
        assert!(gh(K::CurveTrimEnds, &[c, n(-1.), n(0.)]).is_err());
    }
}

#[test]
fn dashes_are_exact_and_in_traversal_order() {
    for reverse in [false, true] {
        let mut g = quarter();
        if reverse {
            g = g.reversed();
        }
        let c = cv(g);
        let dashes = gh(K::CurveDashPattern, &[c.clone(), n(2.), n(1.), n(0.5)]).unwrap();
        assert_eq!(dashes.len(), 6);
        for (index, dash) in dashes.iter().enumerate() {
            let start = (3. * index as f64 - 0.5).max(0.);
            let end = (3. * index as f64 + 1.5).min(5. * PI);
            let angle = |s: f64| if reverse { PI / 2. - s / 10. } else { s / 10. };
            let exact = exact(dash);
            assert_eq!(exact.as_nurbs().unwrap().degree(), 2);
            near(exact.point(0.).unwrap(), circle_point(angle(start)));
            near(exact.point(1.).unwrap(), circle_point(angle(end)));
            assert!((exact.length_value(&|| false).unwrap() - (end - start)).abs() < 1e-8);
        }
        assert!(gh(K::CurveDashPattern, &[c.clone(), n(0.), n(0.), n(0.)]).is_err());
        assert!(gh(K::CurveDashPattern, &[c, n(0.0001), n(0.), n(0.)]).is_err());
    }
}

#[test]
fn polyline_samples_true_arclength_independently_of_preview() {
    let c = cv(quarter());
    let results = gh(K::CurveToPolyline, &[c.clone(), n(8.)]).unwrap();
    let Value::Curve(polyline) = &results[0] else {
        panic!("expected polyline");
    };
    assert_eq!(polyline.points.len(), 9);
    assert_eq!(exact(&results[0]).as_nurbs().unwrap().degree(), 1);
    for (i, point) in polyline.points.iter().enumerate() {
        near(*point, circle_point(i as f64 * PI / 16.));
    }
    assert!(gh(K::CurveToPolyline, &[c.clone(), n(0.)]).is_err());
    assert!(gh(K::CurveToPolyline, &[c, n(2.5)]).is_err());
}

#[test]
fn uv_grid_segment_counts_and_order_and_surface_frame_axes() {
    let plane =
        Surface::from_plane(PlaneSurface::new([2., 3., 4.], [6., 0., 0.], [3., 8., 0.]).unwrap());
    let s = sv(plane);
    let legacy = surface(K::DivideSurface, &[s.clone(), n(2.), n(3.)]).unwrap();
    assert_eq!(legacy.len(), 6);
    let uv = surface(K::DivideSurface, &[s.clone(), n(1.), n(2.), n(1.), n(2.)]).unwrap();
    let points = surface(K::DivideSurface, &[s.clone(), n(1.), n(2.), n(1.), n(0.)]).unwrap();
    assert_eq!(uv.len(), 6);
    assert_eq!(points.len(), legacy.len());
    for (i, uv) in uv.iter().enumerate() {
        let (u, v) = ((i / 3) as f64, (i % 3) as f64 / 2.);
        near(p(uv), [u, v, 0.]);
        near(p(&points[i]), [2. + 6. * u + 3. * v, 3. + 8. * v, 4.]);
        near(p(&legacy[i]), p(&points[i]));
    }
    for (mode, expected) in [(1., [0., 0., 1.]), (3., [1., 0., 0.]), (4., [0., 1., 0.])] {
        let vectors =
            surface(K::DivideSurface, &[s.clone(), n(1.), n(2.), n(1.), n(mode)]).unwrap();
        assert_eq!(vectors.len(), 6);
        for v in vectors {
            near(p(&v), expected);
        }
    }
    for count in [0., 1., 2.5, 33., f64::NAN] {
        assert!(surface(K::DivideSurface, &[s.clone(), n(count), n(3.)]).is_err());
    }
    assert!(surface(K::DivideSurface, &[s.clone(), n(1.), n(2.), n(1.), n(5.)]).is_err());
    assert!(surface(K::SurfaceDirection, &[s, n(0.5), n(0.5), n(1.5)]).is_err());
}

#[test]
fn isotrim_full_domain_and_one_tile_preserve_analytic_surface() {
    let s = sv(Surface::sphere(10.).unwrap());
    let full = gh(
        K::SurfaceIsotrim,
        &[s.clone(), n(0.), n(1.), n(0.), n(1.), n(2.)],
    )
    .unwrap();
    let single = gh(K::SurfaceTiles, &[s.clone(), n(1.), n(1.), n(2.)]).unwrap();
    let Value::Surface(original) = &s else {
        panic!("expected surface");
    };
    for output in [&full[0], &single[0]] {
        let Value::Surface(result) = output else {
            panic!("expected surface");
        };
        assert!(Arc::ptr_eq(original, result));
        assert_eq!(result.geometry().name(), "Sphere");
    }
    assert!(
        gh(
            K::SurfaceIsotrim,
            &[s.clone(), n(-0.1), n(1.), n(0.), n(1.), n(2.)]
        )
        .is_err()
    );
    assert!(
        gh(
            K::SurfaceIsotrim,
            &[s.clone(), n(0.8), n(0.2), n(0.), n(1.), n(2.)]
        )
        .is_err()
    );
    assert!(gh(K::SurfaceTiles, &[s.clone(), n(0.), n(1.), n(2.)]).is_err());
    assert!(gh(K::SurfaceTiles, &[s, n(1.), n(1.), n(100.)]).is_err());
}

#[test]
fn planar_partial_trim_and_transpose_preserve_uv_mapping() {
    let base =
        Surface::from_plane(PlaneSurface::new([2., 3., 4.], [6., 0., 0.], [3., 8., 0.]).unwrap());
    let s = sv(base.clone());
    let trimmed = gh(
        K::SurfaceIsotrim,
        &[s.clone(), n(0.2), n(0.8), n(0.1), n(0.6), n(2.)],
    )
    .unwrap();
    let transposed = surface(K::SurfaceTranspose, &[s]).unwrap();
    let (Value::Surface(trimmed), Value::Surface(transposed)) = (&trimmed[0], &transposed[0])
    else {
        panic!("expected surfaces");
    };
    for u in [0., 0.25, 0.5, 1.] {
        for v in [0., 0.25, 0.5, 1.] {
            near(
                trimmed.geometry().evaluate(u, v).unwrap().point,
                base.evaluate(0.2 + 0.6 * u, 0.1 + 0.5 * v).unwrap().point,
            );
            near(
                transposed.geometry().evaluate(u, v).unwrap().point,
                base.evaluate(v, u).unwrap().point,
            );
            near(transposed.geometry().normal(u, v).unwrap(), [0., 0., -1.]);
        }
    }
}

#[test]
fn empty_inputs_and_cancelled_grid_or_arclength_fail_cleanly() {
    assert!(curve(K::CurveTorsion, &[]).is_err());
    assert!(gh(K::CurveTrimEnds, &[]).is_err());
    assert!(surface(K::DivideSurface, &[]).is_err());
    let c = cv(quarter());
    let zero = n(0.);
    let one = n(1.);
    assert!(
        gh_curve_surface::run_item(K::CurveDashPattern, &[&c, &one, &one, &zero], &|| true)
            .is_err()
    );
    let s = sv(Surface::plane(2., 3.).unwrap());
    assert!(surface_nodes::run(K::DivideSurface, &[&s, &one, &one, &one], &|| true).is_err());
}

#[test]
fn saved_graph_without_new_flag_uses_old_absolute_length() {
    let mut graph = Graph::default();
    let center = graph.add(K::Point, [0.; 2]).unwrap();
    let arc = graph.add(K::CurveArc, [0.; 2]).unwrap();
    let eval = graph.add(K::CurveEvaluateLength, [0.; 2]).unwrap();
    graph.connect(center, arc, "center").unwrap();
    graph.connect(arc, eval, "curve").unwrap();
    {
        let params = &mut graph.node_mut(arc).unwrap().params;
        params.insert("radius".into(), 10.);
        params.insert("sweep".into(), 90.);
    }
    {
        let params = &mut graph.node_mut(eval).unwrap().params;
        params.insert("length".into(), 0.5);
        params.remove("normalized");
    }
    let bytes = serde_json::to_vec(&Project::new("Legacy length", graph)).unwrap();
    let mut restored = decode_project(&bytes).unwrap();
    let output = |graph: &Graph| {
        let result = Evaluator::default().evaluate(graph, &|| false);
        p(result.outputs[&eval]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap())
    };
    near(output(&restored.graph), circle_point(0.05));
    restored
        .graph
        .node_mut(eval)
        .unwrap()
        .params
        .insert("normalized".into(), 1.);
    near(output(&restored.graph), circle_point(PI / 4.));
}

#[test]
fn rational_surface_isotrim_preserves_degree_weights_and_geometry() {
    let mut points = Vec::new();
    let mut weights = Vec::new();
    for u in 0..4 {
        for v in 0..3 {
            points.push([u as f64 * 2., v as f64 * 3., (u * v) as f64 * 0.4]);
            weights.push(1. + (u + 2 * v) as f64 * 0.15);
        }
    }
    let base = Surface::nurbs(
        NurbsSurface::new(
            4,
            3,
            2,
            2,
            vec![2., 2., 2., 3., 6., 6., 6.],
            vec![-2., -2., -2., 2., 2., 2.],
            points,
            weights,
        )
        .unwrap(),
    );
    let s = sv(base.clone());
    for (u0, u1, v0, v1) in [
        (0.1, 0.8, 0.2, 0.9),
        (0.25, 1., 0., 0.5),
        (0., 0.25, 0., 1.),
        (0.3, 0.7, 0.3, 0.7),
    ] {
        for samples in [2., 8.] {
            let cropped = gh(
                K::SurfaceIsotrim,
                &[s.clone(), n(u0), n(u1), n(v0), n(v1), n(samples)],
            )
            .unwrap();
            let Value::Surface(part) = &cropped[0] else {
                panic!("expected surface");
            };
            let ExactSurface::Nurbs {
                pu, pv, weights, ..
            } = part.geometry().exact_form().unwrap()
            else {
                panic!("expected rational NURBS");
            };
            assert_eq!((pu, pv), (2, 2));
            assert!(weights.iter().any(|w| *w != 1.));
            for i in 0..=10 {
                for j in 0..=10 {
                    let (u, v) = (i as f64 / 10., j as f64 / 10.);
                    near(
                        part.geometry().evaluate(u, v).unwrap().point,
                        base.evaluate(u0 + (u1 - u0) * u, v0 + (v1 - v0) * v)
                            .unwrap()
                            .point,
                    );
                }
            }
        }
    }
    let tiles = gh(K::SurfaceTiles, &[s, n(2.), n(3.), n(2.)]).unwrap();
    assert_eq!(tiles.len(), 6);
    for (k, tile) in tiles.iter().enumerate() {
        let Value::Surface(part) = tile else {
            panic!("expected surface");
        };
        let (i, j) = (k / 3, k % 3);
        for (u, v) in [(0., 0.), (0.5, 0.5), (1., 1.)] {
            near(
                part.geometry().evaluate(u, v).unwrap().point,
                base.evaluate((i as f64 + u) / 2., (j as f64 + v) / 3.)
                    .unwrap()
                    .point,
            );
        }
    }
}

#[test]
fn native_parameters_pass_graph_validation_and_keep_tree_branches() {
    let mut graph = Graph::default();
    let curves = graph.add(K::CurveArc, [0.; 2]).unwrap();
    let t = graph.add(K::Number, [0.; 2]).unwrap();
    let eval = graph.add(K::CurveTangent, [0.; 2]).unwrap();
    graph
        .bake_node(
            curves,
            &Tree {
                branches: BTreeMap::from([
                    (vec![0], vec![cv(quarter()), cv(quarter().reversed())]),
                    (vec![2], vec![cv(quarter())]),
                    (vec![3], vec![]),
                ]),
            },
        )
        .unwrap();
    graph
        .bake_node(
            t,
            &Tree {
                branches: BTreeMap::from([
                    (vec![0], vec![n(4.), n(4.)]),
                    (vec![2], vec![n(4.)]),
                    (vec![3], vec![]),
                ]),
            },
        )
        .unwrap();
    graph.connect(curves, eval, "curve").unwrap();
    graph.connect(t, eval, "t").unwrap();
    graph
        .node_mut(eval)
        .unwrap()
        .params
        .insert("native_domain".into(), 1.);
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let branches = &result.outputs[&eval].as_ref().unwrap().branches;
    assert_eq!(branches[&vec![0]].len(), 2);
    near(
        p(&branches[&vec![0]][0]),
        [-FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0.],
    );
    near(
        p(&branches[&vec![0]][1]),
        [FRAC_1_SQRT_2, -FRAC_1_SQRT_2, 0.],
    );
    assert_eq!(branches[&vec![2]].len(), 1);
    near(
        p(&branches[&vec![2]][0]),
        [-FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0.],
    );
    assert!(branches[&vec![3]].is_empty());
}
