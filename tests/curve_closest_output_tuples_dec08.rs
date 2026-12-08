//! Analytic tuple checks for the node-local grouped Curve Closest Point API.
//! Stacked on #1119; #1285 independently tests the legacy search entry points.
//! The clock is normalized, not the GH1 native-domain output contract.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::data_tree::MatchMode;
use nodes::model::{Curve, DataType, NodeKind as K, Tree, Value};
use nodes::standard_outputs::solve;
use std::sync::Arc;

const ALIASES: [K; 2] = [K::CurveClosestPoint, K::CurveClosestParameter];

#[derive(Debug)]
struct Hit {
    point: [f64; 3],
    parameter: f64,
    distance: f64,
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tolerance,
        "actual={actual}, expected={expected}, tolerance={tolerance}"
    );
}

fn near_point(actual: [f64; 3], expected: [f64; 3], tolerance: f64) {
    for (a, e) in actual.into_iter().zip(expected) {
        near(a, e, tolerance);
    }
}

fn solve_hits(kind: K, g: &CurveGeometry, queries: &[[f64; 3]]) -> Vec<Hit> {
    let curve = Value::Curve(Arc::new(Curve {
        closed: g.closed().unwrap(),
        points: g.preview(32, &|| false).unwrap(),
        geometry: Some(g.clone()),
    }));
    let path = vec![3, 8];
    let inputs = [
        Tree {
            branches: [(path.clone(), vec![curve])].into(),
        },
        Tree {
            branches: [(
                path.clone(),
                queries.iter().copied().map(Value::Point).collect(),
            )]
            .into(),
        },
    ];
    let outputs = solve(kind, &inputs, MatchMode::Longest, None, &|| false).unwrap();
    let schema = [
        (4, "Point", DataType::Point),
        (5, "Parameter", DataType::Number),
        (6, "Distance", DataType::Number),
    ];
    assert_eq!(outputs.len(), schema.len());
    for ((port, tree), (id, label, ty)) in outputs.iter().zip(schema) {
        assert_eq!((port.id, port.label, port.kind), (id, label, ty));
        assert_eq!(tree.branches.len(), 1);
        assert_eq!(tree.branches[&path].len(), queries.len());
    }
    let mut hits = Vec::new();
    for (i, &query) in queries.iter().enumerate() {
        let Value::Point(point) = &outputs[0].1.branches[&path][i] else {
            panic!("point lane has wrong type");
        };
        let Value::Number(parameter) = &outputs[1].1.branches[&path][i] else {
            panic!("parameter lane has wrong type");
        };
        let Value::Number(distance) = &outputs[2].1.branches[&path][i] else {
            panic!("distance lane has wrong type");
        };
        assert!((0. ..=1.).contains(parameter));
        assert!(*distance >= 0.);
        // Forward evaluation checks tuple association, not global optimality.
        near_point(*point, g.point(*parameter).unwrap(), 1e-10);
        let d = (point[0] - query[0])
            .hypot(point[1] - query[1])
            .hypot(point[2] - query[2]);
        near(*distance, d, 1e-10);
        hits.push(Hit {
            point: *point,
            parameter: *parameter,
            distance: *distance,
        });
    }
    hits
}

fn check(hit: &Hit, point: [f64; 3], parameter: f64, distance: f64, tolerance: f64) {
    near_point(hit.point, point, tolerance);
    near(hit.parameter, parameter, tolerance);
    near(hit.distance, distance, tolerance);
}

#[test]
fn rational_3d_line_output_tuples_preserve_order_and_direction() {
    // For weights 1 and 3, the spatial fraction is 3u/(1+2u).
    // At u=1/4 the point is halfway along the line, not 1/4 along it.
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[1., 2., 3.], [5., 5., 3.]],
            vec![1., 3.],
            vec![2., 2., 10., 10.],
        )
        .unwrap(),
    );
    // (3,-4,12) is perpendicular to (4,3,0) and has length 13.
    let queries = [[6., -0.5, 15.], [-3., -1., 3.], [9., 8., 3.]];
    for kind in ALIASES {
        for (curve, reversed) in [(g.clone(), false), (g.reversed(), true)] {
            let hits = solve_hits(kind, &curve, &queries);
            let t = |u: f64| if reversed { 1. - u } else { u };
            check(&hits[0], [3., 3.5, 3.], t(0.25), 13., 1e-8);
            check(&hits[1], [1., 2., 3.], t(0.), 5., 1e-8);
            check(&hits[2], [5., 5., 3.], t(1.), 5., 1e-8);
            // The native parameter for the first point is 4 in both
            // directions; the grouped API deliberately exposes its clock.
            let native = if reversed {
                10. - 8. * hits[0].parameter
            } else {
                2. + 8. * hits[0].parameter
            };
            near(native, 4., 1e-8);
        }
    }
}

#[test]
fn translated_circle_radial_projection_seam_and_axis_tie() {
    let g = CurveGeometry::circle([2., -1., 3.], [0., 0., 1.], 5.).unwrap();
    assert!(g.closed().unwrap());
    let queries = [[8., 7., 15.], [9., -1., 3.], [2., -1., 7.]];
    // Direction (3/5,4/5) has tan(theta/2)=1/2. For a rational
    // quarter-circle with weight w=sqrt(1/2), u=1/(1+w).
    let t = 0.25 / (1. + 0.5_f64.sqrt());
    for kind in ALIASES {
        for (curve, reversed) in [(g.clone(), false), (g.reversed(), true)] {
            let hits = solve_hits(kind, &curve, &queries);
            let expected = if reversed { 1. - t } else { t };
            check(&hits[0], [5., 3., 3.], expected, 13., 2e-6);

            near_point(hits[1].point, [7., -1., 3.], 2e-6);
            let seam = hits[1].parameter;
            assert!(seam <= 2e-6 || 1. - seam <= 2e-6);
            near(hits[1].distance, 2., 2e-6);

            // Every point on this circle is a minimizer for the axial query.
            let p = hits[2].point;
            near((p[0] - 2.).hypot(p[1] + 1.), 5., 2e-6);
            near(p[2], 3., 2e-6);
            near(hits[2].distance, 41_f64.sqrt(), 2e-6);
        }
    }
}

fn parabola() -> CurveGeometry {
    // x=2u-1, y=x^2, with native domain [2,10].
    CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[-1., 1., 0.], [0., -1., 0.], [1., 1., 0.]],
            vec![1.; 3],
            vec![2., 2., 2., 10., 10., 10.],
        )
        .unwrap(),
    )
}

#[test]
fn open_trimmed_endpoints_and_reversal_keep_all_lanes_aligned() {
    let g = parabola().subcurve(0.25, 0.75).unwrap();
    assert!(!g.closed().unwrap());
    // On x in [-1/2,1/2], y<=1/4. For these queries the respective
    // endpoint minimizes both coordinate differences, hence distance.
    let queries = [[-2., 1., 0.], [2., 1., 0.]];
    let d = 45_f64.sqrt() / 4.;
    for kind in ALIASES {
        for (curve, reversed) in [(g.clone(), false), (g.reversed(), true)] {
            let hits = solve_hits(kind, &curve, &queries);
            let start = if reversed { 1. } else { 0. };
            check(&hits[0], [-0.5, 0.25, 0.], start, d, 2e-6);
            check(&hits[1], [0.5, 0.25, 0.], 1. - start, d, 2e-6);
        }
    }
}

#[test]
fn smooth_equal_minima_require_one_consistent_output_tuple() {
    let g = parabola();
    // D^2=x^4-x^2+10 has equal global minima at x=+/-sqrt(1/2).
    // The public contract does not require a particular winner.
    let x = 0.5_f64.sqrt();
    for kind in ALIASES {
        for (curve, reversed) in [(g.clone(), false), (g.reversed(), true)] {
            let hits = solve_hits(kind, &curve, &[[0., 1., 3.]]);
            let hit = &hits[0];
            assert!(
                [-x, x].into_iter().any(|candidate| {
                    let u = (1. + candidate) / 2.;
                    let expected = if reversed { 1. - u } else { u };
                    (hit.point[0] - candidate).abs() <= 2e-6
                        && (hit.parameter - expected).abs() <= 2e-6
                }),
                "inconsistent tie: {hit:?}"
            );
            near(hit.point[1], 0.5, 2e-6);
            near(hit.point[2], 0., 2e-6);
            near(hit.distance, 9.75_f64.sqrt(), 2e-6);
        }
    }
}
