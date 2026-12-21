//! Independent rational, nonuniform native-parameter oracle for the CCX adapter.
//! The current point-only API cannot publish these parameter pairs.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::kernel_bridge as kb;
use nodes::model::{NodeKind, Value};
use nodes::nurbs_nodes;
use std::sync::Arc;

type P = [f64; 3];

fn near_point(actual: P, expected: P, tolerance: f64) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!(
            (a - b).abs() <= tolerance,
            "{actual:?} != {expected:?}, tolerance {tolerance:e}"
        );
    }
}

fn a_curve(weights: [f64; 3]) -> NurbsCurve {
    NurbsCurve::new(
        1,
        vec![[0., -2., 0.], [2., 2., 0.], [4., -2., 0.]],
        weights.to_vec(),
        vec![2., 2., 3., 7., 7.],
    )
    .unwrap()
}

fn b_curve() -> NurbsCurve {
    NurbsCurve::new(
        1,
        vec![[4., 0., 0.], [0., 0., 0.]],
        vec![2., 5.],
        vec![-8., -8., 4., 4.],
    )
    .unwrap()
}

fn assert_adapter(a: NurbsCurve, b: NurbsCurve, pairs: [(P, f64, f64); 2]) -> Vec<P> {
    assert_eq!(a.domain(), [2., 7.]);
    assert_eq!(b.domain(), [-8., 4.]);
    // These parameters come from the analytic rational-linear formula,
    // not the intersection engine or a closest-point query.
    for (p, ta, tb) in pairs {
        near_point(a.point(ta).unwrap(), p, 1e-12);
        near_point(b.point(tb).unwrap(), p, 1e-12);
    }
    assert!(pairs[0].1 < pairs[1].1);
    assert!(pairs[0].2 > pairs[1].2);

    let a = Arc::new(kb::curve_value(CurveGeometry::nurbs(a), &|| false).unwrap());
    let b = Arc::new(kb::curve_value(CurveGeometry::nurbs(b), &|| false).unwrap());
    let kernel_points = kb::curve_curve(&a, &b, &|| false).unwrap();
    let values = nurbs_nodes::run(
        NodeKind::ExactCurveCurve,
        &[&Value::Curve(a), &Value::Curve(b)],
        &|| false,
    )
    .unwrap();
    let points: Vec<P> = values
        .into_iter()
        .map(|value| match value {
            Value::Point(p) => p,
            other => panic!("expected CCX point, got {other:?}"),
        })
        .collect();

    // The adapter must neither sort, scalarize nor manufacture extra values.
    assert_eq!(points, kernel_points);
    assert_eq!(points.len(), pairs.len());
    for (p, (expected, _, _)) in points.iter().zip(pairs) {
        near_point(*p, expected, 1e-5);
    }
    points
}

#[test]
fn ccx_rational_native_parameters_have_opposite_order() {
    // A: two unequal native knot intervals with nonunit weights.
    // B: one rational line running in the opposite spatial direction.
    assert_adapter(
        a_curve([1., 3., 2.]),
        b_curve(),
        [
            ([1., 0., 0.], 2.25, -16. / 11.),
            ([3., 0., 0.], 5.4, -112. / 17.),
        ],
    );
}

#[test]
fn ccx_same_positions_do_not_imply_same_native_parameters() {
    // Changing positive weights on degree-one spans changes only the
    // parameterization, not their geometric locus. Native tA changes.
    let first = assert_adapter(
        a_curve([1., 3., 2.]),
        b_curve(),
        [
            ([1., 0., 0.], 2.25, -16. / 11.),
            ([3., 0., 0.], 5.4, -112. / 17.),
        ],
    );
    let second = assert_adapter(
        a_curve([3., 1., 4.]),
        b_curve(),
        [
            ([1., 0., 0.], 2.75, -16. / 11.),
            ([3., 0., 0.], 3.8, -112. / 17.),
        ],
    );
    for (a, b) in first.into_iter().zip(second) {
        near_point(a, b, 2e-5);
    }
}
