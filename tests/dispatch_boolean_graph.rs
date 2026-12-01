use nodes::{
    engine::Evaluator,
    gh_sets::run_list,
    model::{Graph, NodeKind, Tree, Value},
    persistence::{Project, decode_project},
};

fn vals(numbers: &[f64]) -> Vec<Value> {
    numbers.iter().copied().map(Value::Number).collect()
}

#[test]
fn saved_dispatch_assigns_every_finite_nonzero_to_a() {
    let mut graph = Graph::default();
    let points = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let a = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
    let b = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
    let items = [1., 2., 3., 4., 5.].map(|p| Value::Point([p, 4., 2.]));
    graph
        .bake_node(
            points,
            &Tree {
                branches: [
                    (vec![2, 3], items.to_vec()),
                    (vec![4], items[..2].to_vec()),
                    (vec![6, 0], vec![]),
                ]
                .into(),
            },
        )
        .unwrap();
    graph
        .bake_node(
            pattern,
            &Tree {
                branches: [
                    (vec![2, 3], vals(&[0.25, -0.25, -0.])),
                    (vec![4], vals(&[0., 2.])),
                    (vec![6, 0], vec![]),
                ]
                .into(),
            },
        )
        .unwrap();
    graph.node_mut(b).unwrap().params.insert("side".into(), 1.);
    for output in [a, b] {
        graph.connect(points, output, "list").unwrap();
        graph.connect(pattern, output, "pattern").unwrap();
    }
    let bytes = serde_json::to_vec(&Project::new("dispatch finite booleans", graph)).unwrap();
    let graph = decode_project(&bytes).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        result.outputs[&a],
        Ok(Tree {
            branches: [
                (vec![2, 3], [0, 1, 3, 4].map(|i| items[i].clone()).to_vec()),
                (vec![4], vec![items[1].clone()]),
                (vec![6, 0], vec![]),
            ]
            .into(),
        })
    );
    assert_eq!(
        result.outputs[&b],
        Ok(Tree {
            branches: [
                (vec![2, 3], vec![items[2].clone()]),
                (vec![4], vec![items[0].clone()]),
                (vec![6, 0], vec![]),
            ]
            .into(),
        })
    );
}

#[test]
fn dispatch_boolean_accepts_min_max_finite_magnitudes_but_not_nan() {
    let items = vals(&[11., 22., 33., 44., 55.]);
    let side_a = vals(&[0.]);
    let side_b = vals(&[1.]);
    let tiny = f64::from_bits(1);
    let mask = vals(&[f64::MAX, -f64::MAX, -tiny, -0., 0.]);
    let run = |list: &[Value], mask: &[Value], side: &[Value]| {
        run_list(NodeKind::SetDispatch, &[list, mask, side], &|| false)
    };
    assert_eq!(run(&items, &mask, &side_a), Ok(vals(&[11., 22., 33.])));
    assert_eq!(run(&items, &mask, &side_b), Ok(vals(&[44., 55.])));
    for invalid in [vec![], vals(&[0., f64::INFINITY]), vals(&[0., f64::NAN])] {
        assert!(run(&items, &invalid, &side_a).is_err());
    }
    assert_eq!(run(&[], &[], &side_a), Ok(vec![]));
}
