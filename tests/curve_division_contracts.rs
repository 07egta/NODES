//! Independent coordinate oracles for the existing single-output division adapters.
//! No calls to length_table/parameter are used to derive expected coordinates.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::curve_nodes;
use nodes::kernel_bridge;
use nodes::model::{NodeKind as K, Value};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

fn geometry_value(g: CurveGeometry) -> Value {
    Value::Curve(Arc::new(kernel_bridge::curve_value(g, &|| false).unwrap()))
}

fn line(length: f64) -> Value {
    curve_nodes::run_item(
        K::CurveLine,
        &[&Value::Point([0.; 3]), &Value::Point([length, 0., 0.])],
        &|| false,
    )
    .unwrap()
    .remove(0)
}

fn marks(k: K, c: &Value, input: f64) -> Vec<[f64; 3]> {
    curve_nodes::run_item(k, &[c, &Value::Number(input)], &|| false)
        .unwrap()
        .into_iter()
        .map(|v| match v {
            Value::Point(p) => p,
            other => panic!("expected point, got {other:?}"),
        })
        .collect()
}

fn expect(actual: &[[f64; 3]], expected: &[[f64; 3]]) {
    assert_eq!(actual.len(), expected.len(), "{actual:?}");
    for (a, b) in actual.iter().zip(expected) {
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() <= 1e-9, "{a:?} != {b:?}");
        }
    }
}

#[test]
fn open_line_endpoints_remainder_and_direction() {
    let c = line(10.);
    expect(
        &marks(K::CurveDivide, &c, 4.),
        &[
            [0., 0., 0.],
            [2.5, 0., 0.],
            [5., 0., 0.],
            [7.5, 0., 0.],
            [10., 0., 0.],
        ],
    );
    expect(
        &marks(K::CurveDivideLength, &c, 3.),
        &[
            [0., 0., 0.],
            [3., 0., 0.],
            [6., 0., 0.],
            [9., 0., 0.],
            [10., 0., 0.],
        ],
    );
    let reverse = curve_nodes::run_item(K::CurveReverse, &[&c], &|| false)
        .unwrap()
        .remove(0);
    expect(
        &marks(K::CurveDivideLength, &reverse, 3.),
        &[
            [10., 0., 0.],
            [7., 0., 0.],
            [4., 0., 0.],
            [1., 0., 0.],
            [0., 0., 0.],
        ],
    );
    expect(
        &marks(K::CurveDivide, &reverse, 1.),
        &[[10., 0., 0.], [0., 0., 0.]],
    );
}

#[test]
fn nonuniform_rational_polyline_divides_by_length_not_parameter() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [3., 0., 0.], [3., 4., 0.]],
            vec![1., 2., 4.],
            vec![2., 2., 2.125, 3., 3.],
        )
        .unwrap(),
    );
    let c = geometry_value(g.clone());
    let reversed = geometry_value(g.reversed());
    let expected = [[0., 0., 0.], [3., 0.5, 0.], [3., 4., 0.]];
    expect(&marks(K::CurveDivide, &c, 2.), &expected);
    expect(
        &marks(K::CurveDivide, &reversed, 2.),
        &[expected[2], expected[1], expected[0]],
    );
    expect(
        &marks(K::CurveDivideLength, &c, 2.),
        &[
            [0., 0., 0.],
            [2., 0., 0.],
            [3., 1., 0.],
            [3., 3., 0.],
            [3., 4., 0.],
        ],
    );
}

#[test]
fn circular_arc_and_closed_circle_follow_analytic_angles() {
    let at = |theta: f64| [2. * theta.cos(), 2. * theta.sin(), 0.];
    let arc = CurveGeometry::arc([0.; 3], [2., 0., 0.], [0., 2., 0.], 0., PI).unwrap();
    let c = geometry_value(arc.clone());
    let expected = [at(0.), at(PI / 4.), at(FRAC_PI_2), at(3. * PI / 4.), at(PI)];
    expect(&marks(K::CurveDivide, &c, 4.), &expected);
    expect(
        &marks(K::CurveDivideLength, &geometry_value(arc.reversed()), 2.),
        &[at(PI), at(PI - 1.), at(PI - 2.), at(PI - 3.), at(0.)],
    );
    let circle = CurveGeometry::arc([0.; 3], [2., 0., 0.], [0., 2., 0.], 0., TAU).unwrap();
    let expected = [at(0.), at(FRAC_PI_2), at(PI), at(3. * FRAC_PI_2)];
    expect(
        &marks(K::CurveDivide, &geometry_value(circle.clone()), 4.),
        &expected,
    );
    expect(
        &marks(K::CurveDivide, &geometry_value(circle.reversed()), 4.),
        &[expected[0], expected[3], expected[2], expected[1]],
    );
}

#[test]
fn closed_square_fixed_length_omits_only_terminal_seam() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::polyline(
            vec![[0.; 3], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
            true,
        )
        .unwrap(),
    );
    let c = geometry_value(g.clone());
    expect(
        &marks(K::CurveDivideLength, &c, 2.),
        &[[0.; 3], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
    );
    expect(
        &marks(K::CurveDivideLength, &c, 3.),
        &[[0.; 3], [2., 1., 0.], [0., 2., 0.]],
    );
    expect(
        &marks(K::CurveDivideLength, &geometry_value(g.reversed()), 3.),
        &[[0.; 3], [1., 2., 0.], [2., 0., 0.]],
    );
    assert_eq!(marks(K::CurveDivide, &c, 1.), vec![[0.; 3]]);
    assert_eq!(marks(K::CurveDivideLength, &c, 10.), vec![[0.; 3]]);
}

#[test]
fn positive_short_curve_keeps_both_endpoints_even_when_ratio_underflows() {
    let length = 1e-320;
    let step = 1e9;
    assert_eq!(length / step, 0.);
    let c = line(length);
    assert_eq!(
        marks(K::CurveDivideLength, &c, step),
        vec![[0.; 3], [length, 0., 0.]]
    );
    let reverse = curve_nodes::run_item(K::CurveReverse, &[&c], &|| false)
        .unwrap()
        .remove(0);
    assert_eq!(
        marks(K::CurveDivideLength, &reverse, step),
        vec![[length, 0., 0.], [0.; 3]]
    );
}

#[test]
fn native_division_budget_invalid_inputs_and_cancellation() {
    let c = line(512.);
    for k in [K::CurveDivide, K::CurveDivideLength] {
        for input in [0., -1., f64::NAN, f64::INFINITY] {
            assert!(curve_nodes::run_item(k, &[&c, &Value::Number(input)], &|| false).is_err());
        }
        assert!(curve_nodes::run_item(k, &[&c, &Value::Number(2.)], &|| true).is_err());
    }
    // Curve Divide count is an integer setting. It must not truncate 2.5 to 2.
    assert!(curve_nodes::run_item(K::CurveDivide, &[&c, &Value::Number(2.5)], &|| false).is_err());
    assert_eq!(marks(K::CurveDivide, &c, 512.).len(), 513);
    assert_eq!(marks(K::CurveDivideLength, &c, 1.).len(), 513);
    assert!(curve_nodes::run_item(K::CurveDivide, &[&c, &Value::Number(513.)], &|| false).is_err());
    assert!(
        curve_nodes::run_item(K::CurveDivideLength, &[&c, &Value::Number(0.5)], &|| false).is_err()
    );
}

// Regression: a maximal divide count must fail the generation budget instead of
// overflowing `count + 1` while the budget is estimated.
mod huge_divide_count_budget {
    use nodes::engine::Evaluator;
    use nodes::model::{Curve, Graph, NodeKind as K, Tree, Value};
    use std::{collections::BTreeMap, sync::Arc};

    #[test]
    fn maximal_divide_count_is_rejected_before_evaluation() {
        let curve = Value::Curve(Arc::new(Curve {
            points: vec![[0.; 3], [10., 0., 0.]],
            closed: false,
            geometry: None,
        }));
        let mut graph = Graph::default();
        let source = graph.add(K::CurveLine, [0.; 2]).unwrap();
        graph
            .bake_node(
                source,
                &Tree {
                    branches: BTreeMap::from([(vec![0], vec![curve])]),
                },
            )
            .unwrap();
        let divide = graph.add(K::CurveDivide, [0.; 2]).unwrap();
        graph.connect(source, divide, "curve").unwrap();
        graph
            .node_mut(divide)
            .unwrap()
            .params
            .insert("count".into(), 1e30);
        let result = Evaluator::default().evaluate(&graph, &|| false);
        let error = result.outputs[&divide].as_ref().unwrap_err();
        // The input range (1..=512) rejects it first; the saturating budget is the backstop.
        assert!(error.contains("1 〜 512"), "{error}");
    }
}
