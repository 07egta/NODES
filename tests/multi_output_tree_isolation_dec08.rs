//! Independent exact-port Data Tree topology regression for experimental multi-output graphs.
//! No changes to Tree, the legacy evaluator or its matching/flattening policies.
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef,
};
use nodes::persistence::Project;

fn tree(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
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

fn port(node: u64, output: u32) -> PortRef {
    PortRef { node, port: output }
}

fn assert_exact(result: &PortEvaluation, endpoint: PortRef, expected: &Tree) {
    let actual = result
        .outputs
        .get(&endpoint)
        .expect("output endpoint must exist");
    let actual = actual.as_ref().expect("output must be successful");
    assert_eq!(
        &actual.branches, &expected.branches,
        "path/item mismatch at {endpoint:?}"
    );
    assert_eq!(
        actual.branches.len(),
        expected.branches.len(),
        "branch count at {endpoint:?}"
    );
    assert_eq!(
        actual.item_count(),
        expected.item_count(),
        "item count at {endpoint:?}"
    );
    let counts: Vec<_> = actual
        .branches
        .iter()
        .map(|(path, items)| (path.clone(), items.len()))
        .collect();
    let expected_counts: Vec<_> = expected
        .branches
        .iter()
        .map(|(path, items)| (path.clone(), items.len()))
        .collect();
    assert_eq!(
        counts, expected_counts,
        "empty branches / branch lengths at {endpoint:?}"
    );
}

struct Fixture {
    doc: PortProject,
    dispatch: u64,
    a: PortRef,
    b: PortRef,
    a_sink: PortRef,
    b_sink: PortRef,
    list: u64,
    pattern: u64,
}

fn fixture(list_tree: &Tree, mask_tree: &Tree) -> Fixture {
    let mut graph = Graph::default();
    let list = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
    let a_sink = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let b_sink = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    graph.bake_node(list, list_tree).unwrap();
    graph.bake_node(pattern, mask_tree).unwrap();
    let mut doc =
        PortProject::from_legacy(Project::new("Independent output tree topology", graph)).unwrap();
    doc.connect(PortRef::primary(list), dispatch, "list")
        .unwrap();
    doc.connect(PortRef::primary(pattern), dispatch, "pattern")
        .unwrap();
    let a = port(dispatch, DISPATCH_A_PORT);
    let b = port(dispatch, DISPATCH_B_PORT);
    doc.connect(a, a_sink, "value").unwrap();
    doc.connect(b, b_sink, "value").unwrap();
    Fixture {
        doc,
        dispatch,
        a,
        b,
        a_sink: PortRef::primary(a_sink),
        b_sink: PortRef::primary(b_sink),
        list,
        pattern,
    }
}

#[test]
fn asymmetrical_named_outputs_keep_full_paths_empty_branches_and_per_port_counts() {
    // Equal total item count would hide accidental output swaps; use unequal
    // counts, unequal branch lengths, sparse/deep paths and explicit empty branches.
    let list = tree(&[
        (&[2, 7], &[10., 20., 30., 40., 50.]),
        (&[5], &[]),
        (&[9, 1, 4], &[60., 70., 80.]),
        (&[11, 0], &[90.]),
    ]);
    let mask = tree(&[(&[0], &[1., 0., 1.])]);
    let f = fixture(&list, &mask);
    let expected_a = tree(&[
        (&[2, 7], &[10., 30., 40.]),
        (&[5], &[]),
        (&[9, 1, 4], &[60., 80.]),
        (&[11, 0], &[90.]),
    ]);
    let expected_b = tree(&[
        (&[2, 7], &[20., 50.]),
        (&[5], &[]),
        (&[9, 1, 4], &[70.]),
        (&[11, 0], &[]),
    ]);
    assert_eq!((expected_a.branches.len(), expected_a.item_count()), (4, 6));
    assert_eq!((expected_b.branches.len(), expected_b.item_count()), (4, 3));
    let bytes = f.doc.encode().unwrap();
    let restored = PortProject::decode(&bytes).unwrap();
    assert_eq!(restored.encode().unwrap(), bytes);

    let mut evaluator = PortEvaluator::default();
    for doc in [&f.doc, &restored] {
        for request in [[f.b, f.a], [f.a, f.a]] {
            let out = evaluator.evaluate_safe(doc, &request, &|| false).unwrap();
            assert!(!out.cancelled);
            for (endpoint, expected) in [
                (f.a, &expected_a),
                (f.b, &expected_b),
                (f.a_sink, &expected_a),
                (f.b_sink, &expected_b),
            ] {
                assert_exact(&out, endpoint, expected);
            }
        }
    }
    assert_eq!(restored.wires, f.doc.wires);
}

#[test]
fn one_lane_without_items_does_not_flatten_or_erase_other_lane() {
    let list = tree(&[(&[3, 2], &[1., 2.]), (&[7], &[]), (&[8, 4, 1], &[3.])]);
    let mask = tree(&[(&[0], &[1.])]);
    let f = fixture(&list, &mask);
    let expected_a = list.clone();
    let expected_b = tree(&[(&[3, 2], &[]), (&[7], &[]), (&[8, 4, 1], &[])]);
    let mut evaluator = PortEvaluator::default();
    let first = evaluator.evaluate_safe(&f.doc, &[], &|| false).unwrap();
    for (endpoint, expected) in [
        (f.a, &expected_a),
        (f.b, &expected_b),
        (f.a_sink, &expected_a),
        (f.b_sink, &expected_b),
    ] {
        assert_exact(&first, endpoint, expected);
    }
    assert_eq!(expected_b.branches.len(), 3);
    assert_eq!(expected_b.item_count(), 0);
    assert_ne!(
        expected_b,
        Tree::default(),
        "explicit empty branches are not absent"
    );

    // Change only the mask and demand the same endpoints through reused cache.
    // B now gets all items while A retains the same paths, all explicitly empty.
    let mut modified = f.doc.clone();
    // A fixed node must be released before it can be fixed to a new value.
    modified.project.graph.unbake_node(f.pattern).unwrap();
    modified
        .project
        .graph
        .bake_node(f.pattern, &tree(&[(&[0], &[0.])]))
        .unwrap();
    let second = evaluator
        .evaluate_safe(&modified, &[f.b, f.a], &|| false)
        .unwrap();
    for (endpoint, expected) in [
        (f.a, &expected_b),
        (f.b, &expected_a),
        (f.a_sink, &expected_b),
        (f.b_sink, &expected_a),
    ] {
        assert_exact(&second, endpoint, expected);
    }
    // No source mutation, and fresh evaluator agrees with cached evaluator.
    assert_eq!(
        f.doc.project.graph.node(f.list).unwrap().baked,
        modified.project.graph.node(f.list).unwrap().baked
    );
    let fresh = PortEvaluator::default()
        .evaluate_safe(&modified, &[f.a, f.b], &|| false)
        .unwrap();
    assert_exact(&fresh, f.a, &expected_b);
    assert_exact(&fresh, f.b, &expected_a);
}

#[test]
fn requested_named_lane_and_downstream_tree_are_not_implicitly_flattened() {
    let list = tree(&[
        (&[1, 2], &[12., 13., 14.]),
        (&[4, 0, 6], &[]),
        (&[8], &[20., 21.]),
    ]);
    let f = fixture(&list, &tree(&[(&[0], &[1., 0.])]));
    let a = tree(&[(&[1, 2], &[12., 14.]), (&[4, 0, 6], &[]), (&[8], &[20.])]);
    let b = tree(&[(&[1, 2], &[13.]), (&[4, 0, 6], &[]), (&[8], &[21.])]);
    let mut doc = f.doc.clone();
    // The legacy primary is a third observation, not the named-output
    // topology authority. Changing side must not alter A, B or their sinks.
    for side in [1., 0.] {
        doc.project
            .graph
            .node_mut(f.dispatch)
            .unwrap()
            .params
            .insert("side".into(), side);
        let out = PortEvaluator::default()
            .evaluate_safe(&doc, &[f.b, f.a], &|| false)
            .unwrap();
        assert_exact(&out, f.a, &a);
        assert_exact(&out, f.b, &b);
        assert_exact(&out, f.a_sink, &a);
        assert_exact(&out, f.b_sink, &b);
        let primary = if side == 0. { &a } else { &b };
        assert_exact(&out, PortRef::primary(f.dispatch), primary);
    }
}
