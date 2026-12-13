use nodes::model::{DataType, Graph, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, PortProject, PortRef, declared_outputs,
};
use nodes::persistence::Project;

fn numbers(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, items)| {
                (
                    path.to_vec(),
                    items.iter().copied().map(Value::Number).collect(),
                )
            })
            .collect(),
    }
}

fn paired(list: &Tree, pattern: &Tree) -> [Result<Tree, String>; 2] {
    let mut graph = Graph::default();
    let data = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let mask = graph.add(NodeKind::Reroute, [0., 180.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [280., 0.]).unwrap();
    let a_sink = graph.add(NodeKind::Reroute, [560., 0.]).unwrap();
    let b_sink = graph.add(NodeKind::Reroute, [560., 180.]).unwrap();
    graph.bake_node(data, list).unwrap();
    graph.bake_node(mask, pattern).unwrap();
    let mut project =
        PortProject::from_legacy(Project::new("Dispatch paired contract", graph)).unwrap();
    project
        .connect(PortRef::primary(data), dispatch, "list")
        .unwrap();
    project
        .connect(PortRef::primary(mask), dispatch, "pattern")
        .unwrap();
    let ports = [DISPATCH_A_PORT, DISPATCH_B_PORT].map(|port| PortRef {
        node: dispatch,
        port,
    });
    let sinks = [a_sink, b_sink].map(PortRef::primary);
    for (port, sink) in ports.into_iter().zip(sinks) {
        project.connect(port, sink.node, "value").unwrap();
    }

    let result = PortEvaluator::default()
        .evaluate(&project, &ports, &|| false)
        .unwrap();
    assert!(!result.cancelled);
    for (port, sink) in ports.into_iter().zip(sinks) {
        match &result.outputs[&port] {
            Ok(expected) => assert_eq!(result.outputs[&sink].as_ref(), Ok(expected)),
            Err(_) => assert!(result.outputs[&sink].is_err()),
        }
    }
    ports.map(|port| result.outputs[&port].clone())
}

#[test]
fn dispatch_declares_distinct_generic_ports_in_a_b_order() {
    let ports = declared_outputs(NodeKind::SetDispatch);
    let named: Vec<_> = ports
        .iter()
        .filter(|port| port.id != 0)
        .map(|port| (port.id, port.label, port.kind))
        .collect();
    assert_eq!(
        named,
        vec![(1, "A", DataType::Any), (2, "B", DataType::Any)]
    );
}

#[test]
fn dispatch_repeats_pattern_per_branch_and_preserves_order() {
    let list = numbers(&[
        (&[2, 7], &[9., 2., 9., 4., 1., 6., 3.]),
        (&[5], &[]),
        (&[8, 1], &[70., 60., 50., 40.]),
    ]);
    let mask = numbers(&[(&[0], &[0., 1., 1.])]);
    assert_eq!(
        paired(&list, &mask),
        [
            Ok(numbers(&[
                (&[2, 7], &[2., 9., 1., 6.]),
                (&[5], &[]),
                (&[8, 1], &[60., 50.]),
            ])),
            Ok(numbers(&[
                (&[2, 7], &[9., 4., 3.]),
                (&[5], &[]),
                (&[8, 1], &[70., 40.]),
            ])),
        ]
    );
}

#[test]
fn dispatch_pairs_pattern_branches_and_reuses_final_branch() {
    let list = numbers(&[
        (&[2, 7], &[10., 11., 12.]),
        (&[5], &[20., 21., 22.]),
        (&[8, 1], &[30., 31.]),
    ]);
    let mask = numbers(&[(&[2, 7], &[1., 0.]), (&[5], &[0., 1.])]);
    assert_eq!(
        paired(&list, &mask),
        [
            Ok(numbers(&[
                (&[2, 7], &[10., 12.]),
                (&[5], &[21.]),
                (&[8, 1], &[31.]),
            ])),
            Ok(numbers(&[
                (&[2, 7], &[11.]),
                (&[5], &[20., 22.]),
                (&[8, 1], &[30.]),
            ])),
        ]
    );
}

#[test]
fn dispatch_all_true_all_false_and_long_pattern_keep_generic_values() {
    let p = Value::Point([4., -2., 8.]);
    let q = Value::Point([1., 5., 3.]);
    let list = Tree {
        branches: [(vec![4, 2], vec![p.clone(), q.clone(), p.clone()])].into(),
    };
    let empty = numbers(&[(&[4, 2], &[])]);
    assert_eq!(
        paired(&list, &Tree::single(Value::Number(-0.25))),
        [Ok(list.clone()), Ok(empty.clone())]
    );
    assert_eq!(
        paired(&list, &Tree::single(Value::Number(-0.))),
        [Ok(empty), Ok(list.clone())]
    );
    assert_eq!(
        paired(&list, &numbers(&[(&[0], &[1., 0., 1., 0., 0.])])),
        [
            Ok(Tree {
                branches: [(vec![4, 2], vec![p.clone(), p])].into(),
            }),
            Ok(Tree {
                branches: [(vec![4, 2], vec![q])].into(),
            }),
        ]
    );
}

#[test]
fn dispatch_distinguishes_empty_tree_empty_branch_and_empty_pattern() {
    let absent = Tree::default();
    let empty = numbers(&[(&[7, 3], &[])]);
    let values = numbers(&[(&[7, 3], &[1., 2.])]);
    let true_mask = Tree::single(Value::Number(1.));
    assert_eq!(
        paired(&absent, &absent),
        [Ok(absent.clone()), Ok(absent.clone())]
    );
    assert_eq!(
        paired(&empty, &true_mask),
        [Ok(empty.clone()), Ok(empty.clone())]
    );
    assert_eq!(
        paired(&empty, &empty),
        [Ok(empty.clone()), Ok(empty.clone())]
    );
    for mask in [&absent, &empty] {
        for result in paired(&values, mask) {
            assert!(result.unwrap_err().contains("パターンが空"));
        }
    }
    let invalid = Tree::single(Value::Point([1., 2., 3.]));
    for result in paired(&values, &invalid) {
        assert!(result.is_err());
    }
}
