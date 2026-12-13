//! Graph-level Shift Paths contracts. Expected trees are literal, not computed
//! by the shared data_tree::shift_paths implementation.
use nodes::engine::Evaluator;
use nodes::gh_sets::run_tree;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::node_access::{self, InputAccess};
use nodes::persistence::{Project, decode_project};

fn tree(entries: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: entries
            .iter()
            .map(|(path, values)| {
                (
                    path.to_vec(),
                    values.iter().copied().map(Value::Number).collect(),
                )
            })
            .collect(),
    }
}

fn input() -> Tree {
    tree(&[
        (&[1, 4], &[10.]),
        (&[1, 5], &[12., 13.]),
        (&[1, 7, 4], &[11.]),
        (&[2, 4], &[20.]),
        (&[3, 7, 4], &[30.]),
        (&[8, 9], &[]),
        (&[9, 4], &[]),
        (&[10, 12, 13, 14], &[40.]),
    ])
}

fn leading() -> Tree {
    tree(&[
        (&[4], &[10., 20.]),
        (&[5], &[12., 13.]),
        (&[7, 4], &[11., 30.]),
        (&[9], &[]),
        (&[12, 13, 14], &[40.]),
    ])
}

fn trailing() -> Tree {
    tree(&[
        (&[1], &[10., 12., 13.]),
        (&[1, 7], &[11.]),
        (&[2], &[20.]),
        (&[3, 7], &[30.]),
        (&[8], &[]),
        (&[9], &[]),
        (&[10, 12, 13], &[40.]),
    ])
}

#[test]
fn shift_paths_graph_registration_persistence_errors_and_recovery() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let original = input();
    graph.bake_node(source, &original).unwrap();
    let shift = graph.add(NodeKind::ShiftPaths, [20., 0.]).unwrap();
    graph.connect(source, shift, "tree").unwrap();

    assert!(NodeKind::all().contains(&NodeKind::ShiftPaths));
    assert!(nodes::graph_api::permitted(NodeKind::ShiftPaths));
    assert_eq!(
        node_access::for_input(NodeKind::ShiftPaths, 0),
        Some(InputAccess::Tree)
    );
    assert_eq!(
        node_access::for_input(NodeKind::ShiftPaths, 1),
        Some(InputAccess::FirstItem)
    );
    assert_eq!(graph.node(shift).unwrap().params["offset"], -1.);
    let mut evaluator = Evaluator::default();
    let first = evaluator.evaluate(&graph, &|| false);
    assert_eq!(first.outputs[&shift], Ok(trailing()));

    graph
        .node_mut(shift)
        .unwrap()
        .params
        .insert("offset".into(), 1.);
    let bytes = serde_json::to_vec(&Project::new("Shift Paths", graph)).unwrap();
    let mut graph = decode_project(&bytes).unwrap().graph;
    assert_eq!(graph.node(shift).unwrap().kind, NodeKind::ShiftPaths);
    assert_eq!(graph.node(shift).unwrap().inputs["tree"], source);
    assert_eq!(graph.node(shift).unwrap().params["offset"], 1.);
    let mut evaluator = Evaluator::default();
    let result = evaluator.evaluate(&graph, &|| false);
    assert_eq!(result.outputs[&shift], Ok(leading()));

    for offset in [2., -2., 0.5, f64::from(i32::MIN), f64::from(i32::MAX)] {
        graph
            .node_mut(shift)
            .unwrap()
            .params
            .insert("offset".into(), offset);
        let result = evaluator.evaluate(&graph, &|| false);
        assert!(result.outputs[&shift].is_err(), "offset={offset}");
        assert_eq!(result.outputs[&source], Ok(original.clone()));
    }

    for (offset, expected) in [(0., original), (-1., trailing()), (1., leading())] {
        graph
            .node_mut(shift)
            .unwrap()
            .params
            .insert("offset".into(), offset);
        let result = evaluator.evaluate(&graph, &|| false);
        assert_eq!(result.outputs[&shift], Ok(expected), "offset={offset}");
    }
}

#[test]
fn shift_paths_adapter_checks_scalar_input_and_depth_boundaries() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::ShiftPaths, [0.; 2]).unwrap();
    let node = graph.node(id).unwrap();
    let shift = |source: &Tree, offset: f64| {
        run_tree(
            node,
            &[source.clone(), Tree::single(Value::Number(offset))],
            &|| false,
        )
    };
    let full_path: Vec<u32> = (0..32).collect();
    let full = tree(&[(&full_path, &[7.])]);
    assert_eq!(shift(&full, 31.).unwrap(), tree(&[(&[31], &[7.])]));
    assert_eq!(shift(&full, -31.).unwrap(), tree(&[(&[0], &[7.])]));
    for offset in [32., -32., f64::from(i32::MIN), f64::from(i32::MAX)] {
        assert!(shift(&full, offset).is_err(), "offset={offset}");
    }

    let shallow_empty = tree(&[(&[0], &[]), (&[2, 3], &[1.])]);
    assert_eq!(shift(&shallow_empty, 0.).unwrap(), shallow_empty);
    assert!(shift(&shallow_empty, 1.).is_err());
    assert!(shift(&shallow_empty, -1.).is_err());
    for offset in [-1., 0., 1.] {
        assert_eq!(shift(&Tree::default(), offset).unwrap(), Tree::default());
    }
    for offset in [
        0.5,
        -0.5,
        f64::from(i32::MAX) + 1.,
        f64::from(i32::MIN) - 1.,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert!(shift(&full, offset).is_err(), "offset={offset}");
    }
    assert!(run_tree(node, &[full, Tree::default()], &|| false).is_err());
    let offsets = tree(&[(&[2], &[-1., 1.]), (&[3], &[0.])]);
    assert_eq!(
        run_tree(node, &[input(), offsets], &|| false).unwrap(),
        trailing()
    );
}

#[test]
fn shift_paths_connected_offset_changes_without_editing_the_source() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let offset = graph.add(NodeKind::Number, [0., 20.]).unwrap();
    let shift = graph.add(NodeKind::ShiftPaths, [20., 0.]).unwrap();
    graph.bake_node(source, &input()).unwrap();
    graph.connect(source, shift, "tree").unwrap();
    graph.connect(offset, shift, "offset").unwrap();
    let mut evaluator = Evaluator::default();
    for (value, expected) in [(1., leading()), (-1., trailing()), (0., input())] {
        graph
            .node_mut(offset)
            .unwrap()
            .params
            .insert("value".into(), value);
        let result = evaluator.evaluate(&graph, &|| false);
        assert_eq!(result.outputs[&shift], Ok(expected));
        assert_eq!(result.outputs[&source], Ok(input()));
    }
    graph
        .node_mut(offset)
        .unwrap()
        .params
        .insert("value".into(), 0.5);
    assert!(evaluator.evaluate(&graph, &|| false).outputs[&shift].is_err());
}
