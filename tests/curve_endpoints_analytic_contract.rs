//! Independent geometric oracles for the existing CurveStart and CurveEnd adapters.
//! GH End Points groups these two point outputs. Native grouped routing is owned by #1119.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::curve_nodes::{run_item, run_list};
use nodes::engine::Evaluator;
use nodes::model::{Curve, Graph, NodeKind as K, Tree, Value};
use std::{collections::BTreeMap, f64::consts::TAU, sync::Arc};

const TOL: f64 = 1e-12;

fn legacy(points: &[[f64; 3]], closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }))
}

fn exact(geometry: CurveGeometry, cache: &[[f64; 3]], closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points: cache.to_vec(),
        closed,
        geometry: Some(geometry),
    }))
}

fn endpoint(kind: K, curve: &Value) -> [f64; 3] {
    let values = run_item(kind, &[curve], &|| false).unwrap();
    match values.as_slice() {
        [Value::Point(point)] => *point,
        other => panic!("one point expected: {other:?}"),
    }
}

fn assert_near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, e) in actual.into_iter().zip(expected) {
        assert!((a - e).abs() <= TOL, "{actual:?} != {expected:?}");
    }
}

fn assert_ends(curve: &Value, start: [f64; 3], end: [f64; 3]) {
    assert_near(endpoint(K::CurveStart, curve), start);
    assert_near(endpoint(K::CurveEnd, curve), end);
}

#[test]
fn open_line_and_polyline_keep_direction_and_do_not_sort_points() {
    let a = [9., -3., 5.];
    let b = [-7., 11., -2.];
    let line = run_item(K::CurveLine, &[&Value::Point(a), &Value::Point(b)], &|| {
        false
    })
    .unwrap();
    assert_ends(&line[0], a, b);
    let reversed = run_item(K::CurveReverse, &[&line[0]], &|| false).unwrap();
    assert_ends(&reversed[0], b, a);

    let vertices = [a, [100., -40., 6.], [1., 2., 30.], b];
    let points = vertices.map(Value::Point);
    let open = [Value::Number(0.)];
    let polyline = run_list(K::CurvePolyline, &[&points, &open], &|| false).unwrap();
    assert_ends(&polyline[0], a, b);
    let fallback = legacy(&vertices, false);
    assert_ends(&fallback, a, b);
    let reverse = run_item(K::CurveReverse, &[&fallback], &|| false).unwrap();
    assert_ends(&reverse[0], b, a);
}

#[test]
fn exact_trimmed_native_domain_uses_geometry_not_display_cache() {
    // C(u) = (-4, 2, 8) + (u-10)/20 * (16, -8, -8).
    // Native interval [15, 25] gives the literal endpoints below, not the
    // untrimmed control points nor the intentionally unrelated display cache.
    let a = [-4., 2., 8.];
    let b = [12., -6., 0.];
    let basis = NurbsCurve::new(1, vec![a, b], vec![1.; 2], vec![10., 10., 30., 30.]).unwrap();
    let geometry = CurveGeometry::nurbs_on_interval(basis, [15., 25.]).unwrap();
    let cache = [[99., 98., 97.], [-99., -98., -97.]];
    let curve = exact(geometry, &cache, false);
    assert_ends(&curve, [0., 0., 6.], [8., -4., 2.]);
    let reverse = run_item(K::CurveReverse, &[&curve], &|| false).unwrap();
    assert_ends(&reverse[0], [8., -4., 2.], [0., 0., 6.]);
}

#[test]
fn rational_quarter_circle_endpoints_are_not_control_polygon_extrema() {
    let a = [3., -1., 2.];
    let b = [1., 1., 2.];
    // Radius 2, centre (1,-1,2); rational quadratic quarter arc.
    let basis = NurbsCurve::new(
        2,
        vec![a, [3., 1., 2.], b],
        vec![1., 0.5_f64.sqrt(), 1.],
        vec![7., 7., 7., 11., 11., 11.],
    )
    .unwrap();
    let curve = exact(CurveGeometry::nurbs(basis), &[a, b], false);
    assert_ends(&curve, a, b);
    let reverse = run_item(K::CurveReverse, &[&curve], &|| false).unwrap();
    assert_ends(&reverse[0], b, a);
}

#[test]
fn closed_polyline_and_circle_emit_the_same_seam_on_both_outputs() {
    let seam = [6., -2., 4.];
    let b = [9., 1., 4.];
    let c = [3., 2., 4.];
    let vertices = [seam, b, c];
    let points = vertices.map(Value::Point);
    let closed = [Value::Number(1.)];
    let polyline = run_list(K::CurvePolyline, &[&points, &closed], &|| false).unwrap();
    let circle = exact(
        CurveGeometry::arc([2., -2., 4.], [4., 0., 0.], [0., 4., 0.], 0., TAU).unwrap(),
        &[[2., 2., 4.], [-2., -2., 4.]],
        true,
    );
    for curve in [
        polyline[0].clone(),
        legacy(&vertices, true),
        legacy(&[seam, b, c, seam], true),
        circle,
    ] {
        assert_ends(&curve, seam, seam);
        let reverse = run_item(K::CurveReverse, &[&curve], &|| false).unwrap();
        assert_ends(&reverse[0], seam, seam);
    }
}

#[test]
fn near_closed_distinct_ends_are_not_snapped_or_deduplicated() {
    let a = [4., 8., 12.];
    let b = [4. + 1e-13, 8., 12.];
    let curve = legacy(&[a, [5., 8., 12.], b], false);
    let start = endpoint(K::CurveStart, &curve);
    let end = endpoint(K::CurveEnd, &curve);
    assert_ne!(start, end);
    assert!((end[0] - start[0] - (b[0] - a[0])).abs() <= 1e-15);
    assert_near(start, a);
    assert_near(end, b);
}

#[test]
fn degenerate_position_only_curve_and_invalid_inputs_have_explicit_outcomes() {
    // A finite constant locus still has two evaluable positions in NODES.
    // This is not a claim that Rhino accepts creation of a zero-length curve.
    let p = [7., -3., 2.];
    assert_ends(&legacy(&[p, p], false), p, p);
    // Missing controls, non-finite coordinates and wrong data types must fail.
    for invalid in [
        legacy(&[], false),
        legacy(&[p], false),
        legacy(&[p, [f64::NAN, 0., 0.]], false),
        legacy(&[p, [0., f64::INFINITY, 0.]], false),
        Value::Point(p),
    ] {
        for kind in [K::CurveStart, K::CurveEnd] {
            assert!(run_item(kind, &[&invalid], &|| false).is_err());
        }
    }
    let line = legacy(&[p, [1., 2., 3.]], false);
    for kind in [K::CurveStart, K::CurveEnd] {
        assert!(run_item(kind, &[], &|| false).is_err());
        assert!(run_item(kind, &[&line], &|| true).is_err());
    }
}

#[test]
fn sparse_tree_keeps_order_empty_branches_and_distinct_downstream_values() {
    let a = [9., -3., 5.];
    let b = [-7., 11., -2.];
    let c = [40., 1., 3.];
    let input = Tree {
        branches: BTreeMap::from([
            (
                vec![2, 7],
                vec![legacy(&[a, b], false), legacy(&[b, a], false)],
            ),
            (vec![9], vec![]),
            (
                vec![13, 4],
                vec![legacy(&[c, [44., 2., 3.], [42., 5., 3.]], true)],
            ),
        ]),
    };
    let start = Tree {
        branches: BTreeMap::from([
            (vec![2, 7], vec![Value::Point(a), Value::Point(b)]),
            (vec![9], vec![]),
            (vec![13, 4], vec![Value::Point(c)]),
        ]),
    };
    let end = Tree {
        branches: BTreeMap::from([
            (vec![2, 7], vec![Value::Point(b), Value::Point(a)]),
            (vec![9], vec![]),
            (vec![13, 4], vec![Value::Point(c)]),
        ]),
    };

    // Exercise the actual legacy graph/evaluator; both selectors consume one
    // source but have independent downstream routes. Grouped ports are not
    // registered on this main revision, so this is not a grouped routing test.
    let mut graph = Graph::default();
    let source = graph.add(K::CurveLine, [0.; 2]).unwrap();
    graph.bake_node(source, &input).unwrap();
    let start_node = graph.add(K::CurveStart, [0.; 2]).unwrap();
    let end_node = graph.add(K::CurveEnd, [0.; 2]).unwrap();
    let s_route = graph.add(K::Reroute, [0.; 2]).unwrap();
    let e_route = graph.add(K::Reroute, [0.; 2]).unwrap();
    graph.connect(source, start_node, "curve").unwrap();
    graph.connect(source, end_node, "curve").unwrap();
    let key = K::Reroute.spec().inputs[0].key;
    graph.connect(start_node, s_route, key).unwrap();
    graph.connect(end_node, e_route, key).unwrap();

    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(result.outputs[&start_node].as_ref().unwrap(), &start);
    assert_eq!(result.outputs[&end_node].as_ref().unwrap(), &end);
    assert_eq!(result.outputs[&s_route].as_ref().unwrap(), &start);
    assert_eq!(result.outputs[&e_route].as_ref().unwrap(), &end);
    assert_ne!(start, end);
}
