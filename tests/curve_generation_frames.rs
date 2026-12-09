//! Independent geometric expectations, not a Rhino/GH executable oracle.
use nodes::curve_geometry::{self as cg, CurveGeometry};
use nodes::curve_nodes::{run_item, run_list};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind as K, Tree, Value};
use nodes::persistence::{Project, decode_project};
use std::f64::consts::{PI, TAU};

fn point(p: [f64; 3]) -> Value {
    Value::Point(p)
}

fn args(values: &[Value]) -> Vec<&Value> {
    values.iter().collect()
}

fn frame() -> Vec<Value> {
    vec![
        point([10., 20., 30.]),
        point([0., 2., 0.]),
        point([0., 1., 3.]),
    ]
}

fn generate(kind: K, frame: &[Value], values: &[f64]) -> Result<CurveGeometry, String> {
    let mut inputs = frame.to_vec();
    inputs.extend(values.iter().copied().map(Value::Number));
    let result = run_item(kind, &args(&inputs), &|| false)?;
    let Value::Curve(c) = &result[0] else {
        panic!("curve expected")
    };
    Ok(c.geometry.clone().expect("native exact geometry"))
}

fn near(actual: [f64; 3], expected: [f64; 3]) {
    assert!(
        cg::norm(cg::sub(actual, expected)) < 1e-8,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn conics_follow_the_frame_and_do_not_depend_on_preview_resolution() {
    let frame = frame();
    let circle = generate(K::CurveCircleInFrame, &frame, &[5., 4.]).unwrap();
    let dense = generate(K::CurveCircleInFrame, &frame, &[5., 1024.]).unwrap();
    near(circle.point(0.).unwrap(), [10., 25., 30.]);
    near(circle.point(0.25).unwrap(), [10., 20., 35.]);
    assert_eq!(circle, dense);
    assert!(circle.closed().unwrap());
    assert_eq!(circle.as_nurbs().unwrap().degree(), 2);
    assert!((circle.length_value(&|| false).unwrap() - 5. * TAU).abs() < 1e-7);

    let arc = generate(K::CurveArcInFrame, &frame, &[5., PI / 2., 0., 16.]).unwrap();
    near(arc.point(0.).unwrap(), [10., 20., 35.]);
    near(arc.point(1.).unwrap(), [10., 25., 30.]);
    assert!(!arc.closed().unwrap());

    let ellipse = generate(K::CurveEllipseInFrame, &frame, &[8., 3., 16.]).unwrap();
    near(ellipse.point(0.).unwrap(), [10., 28., 30.]);
    near(ellipse.point(0.25).unwrap(), [10., 20., 33.]);
    for j in 0..=40 {
        let p = ellipse.point(j as f64 / 40.).unwrap();
        assert!((p[0] - 10.).abs() < 1e-10);
        let q = ((p[1] - 20.) / 8.).powi(2) + ((p[2] - 30.) / 3.).powi(2);
        assert!((q - 1.).abs() < 1e-10);
    }
}

#[test]
fn rectangle_and_polygon_have_exact_sharp_or_rounded_profiles() {
    let f = frame();
    let rect = generate(K::CurveRectangleInFrame, &f, &[-2., 8., 1., 7., 0., 4.]).unwrap();
    near(rect.point(0.).unwrap(), [10., 18., 31.]);
    assert!(rect.closed().unwrap());
    assert_eq!(rect.as_nurbs().unwrap().degree(), 1);
    assert!((rect.length_value(&|| false).unwrap() - 32.).abs() < 1e-8);

    let rounded = generate(K::CurveRectangleInFrame, &f, &[-2., 8., 1., 7., 1., 8.]).unwrap();
    assert!(rounded.closed().unwrap());
    assert_eq!(rounded.as_nurbs().unwrap().degree(), 2);
    near(rounded.point(0.).unwrap(), [10., 18., 32.]);
    near(rounded.point(1. / 8.).unwrap(), [10., 19., 31.]);
    let want = 32. - 8. + TAU;
    assert!((rounded.length_value(&|| false).unwrap() - want).abs() < 1e-7);

    let hex = generate(K::CurvePolygonInFrame, &f, &[10., 6., 0., 16.]).unwrap();
    assert_eq!(hex.as_nurbs().unwrap().degree(), 1);
    assert!((hex.length_value(&|| false).unwrap() - 60.).abs() < 1e-7);
    let rounded_hex = generate(K::CurvePolygonInFrame, &f, &[10., 6., 1., 32.]).unwrap();
    let want = 60. - 12. * (PI / 6.).tan() + TAU;
    assert!(rounded_hex.closed().unwrap());
    assert!((rounded_hex.length_value(&|| false).unwrap() - want).abs() < 1e-7);
}

#[test]
fn rejects_degenerate_frames_dimensions_and_rounding() {
    let mut invalid = frame();
    invalid[2] = point([0., -3., 0.]);
    assert!(generate(K::CurveCircleInFrame, &invalid, &[5., 8.]).is_err());
    invalid[2] = point([f64::NAN, 1., 0.]);
    assert!(generate(K::CurveCircleInFrame, &invalid, &[5., 8.]).is_err());
    let f = frame();
    assert!(generate(K::CurveCircleInFrame, &f, &[0., 8.]).is_err());
    assert!(generate(K::CurveEllipseInFrame, &f, &[5., -1., 8.]).is_err());
    assert!(generate(K::CurveArcInFrame, &f, &[5., 0., 0., 8.]).is_err());
    assert!(generate(K::CurveArcInFrame, &f, &[5., 0., 7., 8.]).is_err());
    assert!(generate(K::CurvePolygonInFrame, &f, &[10., 3.5, 0., 8.]).is_err());
    assert!(generate(K::CurvePolygonInFrame, &f, &[10., 257., 0., 8.]).is_err());
    assert!(generate(K::CurvePolygonInFrame, &f, &[10., 4., 9., 8.]).is_err());
    assert!(generate(K::CurveRectangleInFrame, &f, &[0., 10., 0., 4., 2., 8.]).is_err());
    assert!(generate(K::CurveRectangleInFrame, &f, &[0., 0., 0., 4., 0., 8.]).is_err());
    invalid = f;
    invalid[0] = point([1e20; 3]);
    assert!(generate(K::CurveCircleInFrame, &invalid, &[1., 8.]).is_err());
}

#[test]
fn empty_spline_branches_are_empty_instead_of_errors() {
    let empty = [];
    let degree = [Value::Number(2.)];
    let segments = [Value::Number(16.)];
    let periodic = [Value::Number(0.)];
    for (kind, lists) in [
        (K::CurveBezier, vec![&empty[..], &segments[..]]),
        (
            K::CurveInterpolate,
            vec![&empty[..], &degree[..], &segments[..]],
        ),
        (
            K::CurveNurbs,
            vec![&empty[..], &degree[..], &periodic[..], &segments[..]],
        ),
        (
            K::CurveWeightedNurbs,
            vec![
                &empty[..],
                &empty[..],
                &empty[..],
                &degree[..],
                &segments[..],
            ],
        ),
    ] {
        assert!(run_list(kind, &lists, &|| false).unwrap().is_empty());
    }
    let pts = [
        point([0., 0., 0.]),
        point([1., 0., 0.]),
        point([2., 1., 0.]),
    ];
    assert!(run_list(K::CurveWeightedNurbs, &[&pts], &|| false).is_err());
}

#[test]
fn saved_graph_matches_radius_items_and_preserves_empty_branches() {
    let mut graph = Graph::default();
    let circle = graph.add(K::CurveCircleInFrame, [0.; 2]).unwrap();
    let frame = frame();
    for (key, value) in ["origin", "x_axis", "y_axis"].into_iter().zip(frame) {
        let node = graph.add(K::Point, [0.; 2]).unwrap();
        graph.bake_node(node, &Tree::single(value)).unwrap();
        graph.connect(node, circle, key).unwrap();
    }
    let radius = graph.add(K::Number, [0.; 2]).unwrap();
    graph
        .bake_node(
            radius,
            &Tree {
                branches: [
                    (vec![2, 3], vec![Value::Number(3.), Value::Number(5.)]),
                    (vec![8], vec![]),
                ]
                .into(),
            },
        )
        .unwrap();
    graph.connect(radius, circle, "radius").unwrap();
    let length = graph.add(K::CurveLength, [0.; 2]).unwrap();
    graph.connect(circle, length, "curve").unwrap();
    let bytes = serde_json::to_vec(&Project::new("frame circles", graph)).unwrap();
    let loaded = decode_project(&bytes).unwrap();
    let eval = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let curves = eval.outputs[&circle].as_ref().unwrap();
    assert!(curves.branches[&vec![8]].is_empty());
    assert_eq!(curves.branches[&vec![2, 3]].len(), 2);
    let lengths = eval.outputs[&length].as_ref().unwrap();
    for (value, radius) in lengths.branches[&vec![2, 3]].iter().zip([3., 5.]) {
        assert!((value.number().unwrap() - radius * TAU).abs() < 1e-7);
    }
}
