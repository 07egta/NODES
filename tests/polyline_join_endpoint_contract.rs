//! Independent expected-coordinate regressions for the Curve Join node.
use nodes::gh_gaps2::run_list;
use nodes::model::{Curve, NodeKind, Value};
use std::sync::Arc;

type Point = [f64; 3];
type Signature = (bool, Vec<Point>);

fn p(x: f64, y: f64) -> Point {
    [x, y, 0.]
}

fn polyline(points: &[Point], closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }))
}

fn join(inputs: &[Value], tolerance: f64) -> Vec<Value> {
    run_list(
        NodeKind::CurveJoin,
        &[inputs, &[Value::Number(tolerance)]],
        &|| false,
    )
    .unwrap()
}

fn signatures(values: &[Value]) -> Vec<Signature> {
    let mut result: Vec<_> = values
        .iter()
        .map(|value| match value {
            Value::Curve(curve) => (curve.closed, curve.points.clone()),
            other => panic!("unexpected value: {other:?}"),
        })
        .collect();
    result.sort_by(|a, b| a.partial_cmp(b).unwrap());
    result
}

fn permutations(count: usize) -> Vec<Vec<usize>> {
    fn visit(order: &mut [usize], at: usize, result: &mut Vec<Vec<usize>>) {
        if at == order.len() {
            result.push(order.to_vec());
            return;
        }
        for next in at..order.len() {
            order.swap(at, next);
            visit(order, at + 1, result);
            order.swap(at, next);
        }
    }
    let mut order: Vec<_> = (0..count).collect();
    let mut result = Vec::new();
    visit(&mut order, 0, &mut result);
    result
}

fn assert_all_orientations(edges: &[[Point; 2]], expected: &[Signature]) {
    for order in permutations(edges.len()) {
        for mask in 0..(1usize << edges.len()) {
            let inputs: Vec<_> = order
                .iter()
                .map(|&index| {
                    let mut edge = edges[index];
                    if mask & (1 << index) != 0 {
                        edge.reverse();
                    }
                    polyline(&edge, false)
                })
                .collect();
            assert_eq!(
                signatures(&join(&inputs, 0.001)),
                expected,
                "input order {order:?}, reverse mask {mask}"
            );
        }
    }
}

#[test]
fn two_disjoint_chains_are_independent_of_order_and_orientation() {
    let edges = [
        [p(0., 0.), p(1., 0.)],
        [p(1., 0.), p(2., 0.)],
        [p(10., 0.), p(11., 0.)],
        [p(11., 0.), p(11., 1.)],
    ];
    let expected = [
        (false, vec![p(0., 0.), p(1., 0.), p(2., 0.)]),
        (false, vec![p(10., 0.), p(11., 0.), p(11., 1.)]),
    ];
    assert_all_orientations(&edges, &expected);
}

#[test]
fn square_loop_has_one_canonical_seam_and_no_repeated_closing_vertex() {
    let edges = [
        [p(0., 0.), p(1., 0.)],
        [p(1., 0.), p(1., 1.)],
        [p(1., 1.), p(0., 1.)],
        [p(0., 1.), p(0., 0.)],
    ];
    assert_all_orientations(
        &edges,
        &[(true, vec![p(0., 0.), p(0., 1.), p(1., 1.), p(1., 0.)])],
    );
}

#[test]
fn t_junction_does_not_choose_an_arbitrary_continuation() {
    let inputs = [
        polyline(&[p(-2., 0.), p(-1., 0.)], false),
        polyline(&[p(-1., 0.), p(0., 0.)], false),
        polyline(&[p(0., 0.), p(1., 0.)], false),
        polyline(&[p(0., 0.), p(0., 1.)], false),
    ];
    let expected = [
        (false, vec![p(-2., 0.), p(-1., 0.), p(0., 0.)]),
        (false, vec![p(0., 0.), p(0., 1.)]),
        (false, vec![p(0., 0.), p(1., 0.)]),
    ];
    for order in permutations(inputs.len()) {
        let reordered: Vec<_> = order.iter().map(|&i| inputs[i].clone()).collect();
        assert_eq!(signatures(&join(&reordered, 0.001)), expected);
    }
}

#[test]
fn loop_with_a_tail_stops_at_the_ambiguous_junction() {
    let inputs = [
        polyline(&[p(0., 0.), p(1., 0.)], false),
        polyline(&[p(1., 0.), p(1., 1.)], false),
        polyline(&[p(1., 1.), p(0., 1.)], false),
        polyline(&[p(0., 1.), p(0., 0.)], false),
        polyline(&[p(0., 0.), p(-1., 0.)], false),
    ];
    // The open chain may have coincident ends. Closing them would silently
    // select two of the three incident endpoints at the junction.
    let expected = [
        (false, vec![p(0., 0.), p(-1., 0.)]),
        (
            false,
            vec![p(0., 0.), p(0., 1.), p(1., 1.), p(1., 0.), p(0., 0.)],
        ),
    ];
    for order in permutations(inputs.len()) {
        let reordered: Vec<_> = order.iter().map(|&i| inputs[i].clone()).collect();
        assert_eq!(signatures(&join(&reordered, 0.001)), expected);
    }
}

#[test]
fn tolerance_uses_direct_unique_matches_not_transitive_clustering() {
    let edges = [[p(0., 0.), p(1., 0.)], [p(1.0005, 0.), p(2., 0.)]];
    assert_all_orientations(
        &edges,
        &[(false, vec![p(0., 0.), p(1., 0.), p(2., 0.)])],
    );

    let disconnected = [
        polyline(&[p(0., 0.), p(1., 0.)], false),
        polyline(&[p(1.0015, 0.), p(2., 0.)], false),
    ];
    assert_eq!(join(&disconnected, 0.001), disconnected);

    // A~B and B~C, but A is not within tolerance of C. There is no
    // unambiguous pair, so all original pieces must survive.
    let ambiguous = [
        polyline(&[p(-1., 0.), p(0., 0.)], false),
        polyline(&[p(0.00075, 0.), p(0., 1.)], false),
        polyline(&[p(0.0015, 0.), p(1., 0.)], false),
    ];
    for order in permutations(ambiguous.len()) {
        let reordered: Vec<_> = order.iter().map(|&i| ambiguous[i].clone()).collect();
        assert_eq!(join(&reordered, 0.001), reordered);
    }
}

#[test]
fn untouched_curves_keep_identity_and_short_backtracks_do_not_close() {
    let closed = polyline(&[p(0., 0.), p(1., 0.), p(0., 1.)], true);
    let touching = polyline(&[p(0., 0.), p(-1., 0.)], false);
    let far = polyline(&[p(12., 0.), p(11., 0.)], false);
    let inputs = [closed, touching, far];
    let output = join(&inputs, 0.001);
    assert_eq!(output.len(), inputs.len());
    for (original, actual) in inputs.iter().zip(&output) {
        match (original, actual) {
            (Value::Curve(a), Value::Curve(b)) => assert!(Arc::ptr_eq(a, b)),
            _ => panic!("expected curves"),
        }
    }

    let backtrack = [
        polyline(&[p(0., 0.), p(1., 0.)], false),
        polyline(&[p(1., 0.), p(0., 0.)], false),
    ];
    assert_eq!(join(&backtrack, 0.001), backtrack);

    let almost_closed = polyline(
        &[p(0., 0.), p(1., 0.), p(0., 1.), p(0.0001, 0.)],
        false,
    );
    assert_eq!(
        signatures(&join(&[almost_closed], 0.001)),
        [(true, vec![p(0., 0.), p(1., 0.), p(0., 1.)])]
    );
}

#[test]
fn empty_wrong_type_and_cancelled_inputs_are_explicit() {
    assert!(join(&[], 0.001).is_empty());
    assert!(
        run_list(
            NodeKind::CurveJoin,
            &[&[Value::Number(1.)], &[Value::Number(0.001)]],
            &|| false,
        )
        .is_err()
    );
    let inputs = [polyline(&[p(0., 0.), p(1., 0.)], false)];
    assert!(
        run_list(
            NodeKind::CurveJoin,
            &[&inputs, &[Value::Number(0.001)]],
            &|| true,
        )
        .is_err()
    );
}
