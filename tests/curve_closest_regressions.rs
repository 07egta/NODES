//! Independent line/arc expectations for endpoint projection and geometric closure.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use std::{cell::Cell, f64::consts::FRAC_PI_2};

fn line() -> CurveGeometry {
    CurveGeometry::nurbs(NurbsCurve::polyline(vec![[0.; 3], [1., 0., 0.]], false).unwrap())
}

fn near(a: f64, b: f64, tolerance: f64) {
    assert!(
        (a - b).abs() <= tolerance,
        "{a} != {b}; tolerance {tolerance}"
    );
}

#[test]
fn closest_line_projects_near_both_ends() {
    let curve = line();
    for t in [0.000001, 0.001, 0.002, 0.998, 0.999, 0.999999] {
        // Orthogonal projection on the x axis has the query's x coordinate.
        let actual = curve.closest_parameter([t, 0., 0.], &|| false).unwrap();
        near(actual, t, 1e-8);
    }
}

#[test]
fn closest_obeys_trimmed_and_reversed_domains() {
    let curve = line().subcurve(0.2, 0.8).unwrap().reversed();
    for (query_x, expected_t) in [(0.7994, 0.001), (0.2006, 0.999)] {
        let actual = curve
            .closest_parameter([query_x, 0., 0.], &|| false)
            .unwrap();
        near(actual, expected_t, 1e-8);
        near(curve.point(actual).unwrap()[0], query_x, 1e-8);
    }
}

#[test]
fn closest_rational_line_respects_nonuniform_parameter_speed() {
    let curve = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [1., 0., 0.]],
            vec![1., 4.],
            vec![0., 0., 1., 1.],
        )
        .unwrap(),
    );
    for x in [0.001, 0.004, 0.9995] {
        // Rational linear curve: x(t)=4t/(1+3t), hence t=x/(4-3x).
        let expected = x / (4. - 3. * x);
        let actual = curve.closest_parameter([x, 0., 0.], &|| false).unwrap();
        near(actual, expected, 1e-8);
    }
}

#[test]
fn closest_arc_preserves_near_endpoint_minima() {
    let curve = CurveGeometry::arc([0.; 3], [2., 0., 0.], [0., 2., 0.], 0., FRAC_PI_2).unwrap();
    for angle in [0.001_f64, FRAC_PI_2 - 0.001] {
        let query = [2. * angle.cos(), 2. * angle.sin(), 0.];
        let parameter = curve.closest_parameter(query, &|| false).unwrap();
        let point = curve.point(parameter).unwrap();
        for axis in 0..3 {
            near(point[axis], query[axis], 5e-8);
        }
    }
}

#[test]
fn closest_outside_curve_and_invalid_queries() {
    let curve = line();
    for (x, expected) in [(-1., 0.), (0., 0.), (1., 1.), (2., 1.)] {
        assert_eq!(
            curve.closest_parameter([x, 0., 0.], &|| false).unwrap(),
            expected
        );
    }
    assert!(
        curve
            .closest_parameter([f64::NAN, 0., 0.], &|| false)
            .is_err()
    );
    assert!(
        curve
            .closest_parameter([f64::INFINITY, 0., 0.], &|| false)
            .is_err()
    );
    assert!(curve.closest_parameter([0.001, 0., 0.], &|| true).is_err());
}

#[test]
fn closest_refinement_can_be_cancelled() {
    let curve = CurveGeometry::arc([0.; 3], [2., 0., 0.], [0., 2., 0.], 0., FRAC_PI_2).unwrap();
    let calls = Cell::new(0);
    let stop = || {
        let count = calls.get() + 1;
        calls.set(count);
        // The 129 initial sample points complete; cancellation then reaches
        // the newly required endpoint refinement instead of returning early.
        count > 129
    };
    assert!(curve.closest_parameter([2., 0.001, 0.], &stop).is_err());
}

fn nonuniform_open_curve(first_span: f64) -> CurveGeometry {
    CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [1., 0., 0.], [2., 0., 0.]],
            vec![1.; 3],
            vec![0., 0., first_span, 1., 1.],
        )
        .unwrap(),
    )
}

#[test]
fn closure_uses_geometry_instead_of_extreme_knot_speed() {
    for first_span in [0.5, 1e-15, 1e-100] {
        let curve = nonuniform_open_curve(first_span);
        assert!(!curve.closed().unwrap(), "first span {first_span}");
        assert!(
            !curve.reversed().closed().unwrap(),
            "reversed span {first_span}"
        );
    }
}

#[test]
fn open_curve_preview_keeps_final_endpoint() {
    let curve = nonuniform_open_curve(1e-15);
    let preview = curve.preview(16, &|| false).unwrap();
    assert_eq!(preview.first(), Some(&[0.; 3]));
    assert_eq!(preview.last(), Some(&[2., 0., 0.]));
}

#[test]
fn closure_supports_periodic_curves_and_small_open_trims() {
    let curve =
        CurveGeometry::helix([0.; 3], [1., 0., 0.], [0., 1., 0.], [0.; 3], 100., 0.).unwrap();
    assert!(curve.closed().unwrap());
    assert!(curve.subcurve(0.01, 0.02).unwrap().closed().unwrap());
    assert!(!line().subcurve(0.5, 0.5 + 1e-14).unwrap().closed().unwrap());
    let periodic = CurveGeometry::nurbs(
        NurbsCurve::uniform(
            vec![[0.; 3], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            3,
            true,
        )
        .unwrap(),
    );
    assert!(periodic.closed().unwrap());
}

fn weighted_line(weights: [f64; 2]) -> CurveGeometry {
    CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [100., 0., 0.]],
            weights.to_vec(),
            vec![0., 0., 1., 1.],
        )
        .unwrap(),
    )
}

#[test]
fn rational_projection_resolves_a_near_endpoint_parameter() {
    let weight = 1e-12;
    let curve = weighted_line([weight, 1.]);
    for fraction in [0.25, 0.5, 0.75] {
        let p = [100. * fraction, 1., 0.];
        let expected = fraction * weight / (1. - fraction + fraction * weight);
        let t = curve.closest_parameter(p, &|| false).unwrap();
        assert!(
            (t - expected).abs() <= expected * 2e-15,
            "t={t} vs {expected}"
        );
        let q = curve.point(t).unwrap();
        assert!((q[0] - p[0]).abs() < 1e-9, "{q:?} vs {p:?}");
        assert_eq!([q[1], q[2]], [0., 0.]);
    }
}

#[test]
fn reversed_extreme_weights_choose_a_representable_nearby_point() {
    let curve = weighted_line([1e-12, 1.]).reversed();
    let t = curve.closest_parameter([25., 1., 0.], &|| false).unwrap();
    assert!(t < 1. && t > 0.999_999_999);
    let error = |t| (curve.point(t).unwrap()[0] - 25.).abs();
    assert!(error(t) < 0.01, "t={t}, error={}", error(t));
    assert!(error(t) <= error(t.next_down()) && error(t) <= error(t.next_up()));
}

#[test]
fn trimmed_projection_finds_the_nearest_segment_not_just_the_nearest_knot() {
    let curve = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [100., 0., 0.], [100., 50., 0.]],
            vec![1e-12, 1., 0.5],
            vec![0., 0., 0.5, 1., 1.],
        )
        .unwrap(),
    )
    .subcurve(0., 0.8)
    .unwrap();
    for (query, expected) in [
        ([25., 1., 0.], [25., 0., 0.]),
        ([98., 12., 0.], [100., 12., 0.]),
    ] {
        let t = curve.closest_parameter(query, &|| false).unwrap();
        let q = curve.point(t).unwrap();
        assert!(
            q.into_iter()
                .zip(expected)
                .all(|(p, e)| (p - e).abs() < 1e-9),
            "{q:?} vs {expected:?}"
        );
    }
}

#[test]
fn projection_handles_flat_spans_endpoints_invalid_values_and_cancellation() {
    let curve = weighted_line([1e-12, 1.]);
    for (x, t) in [(-1., 0.), (101., 1.)] {
        assert_eq!(curve.closest_parameter([x, 1., 0.], &|| false).unwrap(), t);
    }
    let flat = CurveGeometry::nurbs(
        NurbsCurve::polyline(vec![[0.; 3], [0.; 3], [100., 0., 0.]], false).unwrap(),
    );
    assert_eq!(
        flat.closest_parameter([-1., 0., 0.], &|| false).unwrap(),
        0.
    );
    for query in [[f64::NAN, 0., 0.], [0., f64::INFINITY, 0.], [f64::MAX; 3]] {
        assert!(curve.closest_parameter(query, &|| false).is_err());
    }
    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() > 2
    };
    assert!(flat.closest_parameter([30., 0., 0.], &stop).is_err());
}

// Regression: a no-op Curve Seam move at 0 or 1 keeps the exact analytical curve.
mod curve_seam_endpoints {
    use nodes::engine::Evaluator;
    use nodes::gh_curve_surface::run_item;
    use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Value};
    use nodes::persistence::{Project, decode_project};
    use std::sync::Arc;

    fn node(graph: &mut Graph, kind: K) -> NodeId {
        graph.add(kind, [0.; 2]).unwrap()
    }

    fn item(result: &nodes::engine::Evaluation, id: NodeId) -> &Value {
        result.outputs[&id]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap()
    }

    #[test]
    fn closed_seam_endpoints_preserve_exact_curve_after_serialization() {
        let mut graph = Graph::default();
        let circle = node(&mut graph, K::Circle);
        graph
            .node_mut(circle)
            .unwrap()
            .params
            .insert("radius".into(), 5.);
        let mut cases = Vec::new();
        for position in [0., -0., 1., 0.25] {
            let seam = node(&mut graph, K::CurveSeam);
            graph.connect(circle, seam, "curve").unwrap();
            graph
                .node_mut(seam)
                .unwrap()
                .params
                .insert("position".into(), position);
            let degree = node(&mut graph, K::CurveDegree);
            graph.connect(seam, degree, "curve").unwrap();
            let length = node(&mut graph, K::CurveLength);
            graph.connect(seam, length, "curve").unwrap();
            cases.push((position, seam, degree, length));
        }
        let saved = serde_json::to_vec(&Project::new("Exact seam QA", graph)).unwrap();
        let graph = decode_project(&saved).unwrap().graph;
        let result = Evaluator::default().evaluate(&graph, &|| false);
        let Value::Curve(original) = item(&result, circle) else {
            panic!("expected circle")
        };
        for (position, seam, degree, length) in cases {
            let Value::Curve(curve) = item(&result, seam) else {
                panic!("expected a curve")
            };
            let measured_degree = item(&result, degree).number().unwrap();
            let measured_length = item(&result, length).number().unwrap();
            if position == 0. || position == 1. {
                assert_eq!(measured_degree, 2.);
                assert!((measured_length - 5. * std::f64::consts::TAU).abs() < 1e-8);
                assert!(Arc::ptr_eq(curve, original));
            } else {
                assert_eq!(measured_degree, 1.);
                assert!((measured_length - 5. * std::f64::consts::TAU).abs() < 0.001);
                assert!(curve.points[0][0].abs() < 1e-8);
                assert!((curve.points[0][1] - 5.).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn open_curve_is_still_rejected_at_both_endpoints() {
        let open = Value::Curve(Arc::new(Curve {
            points: vec![[0., 0., 0.], [3., 0., 0.]],
            closed: false,
            geometry: None,
        }));
        for p in [0., 1.] {
            assert!(run_item(K::CurveSeam, &[&open, &Value::Number(p)], &|| false).is_err());
        }
    }
}
