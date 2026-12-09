//! Graph-level GH1 list-matching fixtures, independent of the direct matcher tests.
//! Public rule: https://developer.rhino3d.com/en/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/
//! GH1 Short List trim-end, Long List repeat-last and Holistic Cross are the
//! comparison modes. Native GH empty-input and tree-path behavior is unverified.
use nodes::data_tree::MATCH_PARAM;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn list(items: &[f64]) -> Tree {
    Tree {
        branches: [(
            vec![0],
            items.iter().copied().map(Value::Number).collect(),
        )]
        .into(),
    }
}

fn source(graph: &mut Graph, items: &[f64]) -> NodeId {
    let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    graph.bake_node(id, &list(items)).unwrap();
    id
}

fn set_mode(graph: &mut Graph, node: NodeId, mode: f64) {
    graph
        .node_mut(node)
        .unwrap()
        .params
        .insert(MATCH_PARAM.into(), mode);
}

#[test]
fn item_matching_switches_on_warm_graph_and_survives_roundtrip() {
    let mut graph = Graph::default();
    let a = source(&mut graph, &[2., 1., 2.]);
    let b = source(&mut graph, &[90., 10.]);
    let add = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    graph.connect(a, add, "a").unwrap();
    graph.connect(b, add, "b").unwrap();

    // NODES mode encoding is not the ordinal of GH_DataComparison.
    // The duplicate in A must not be deduplicated, nor may outputs be sorted.
    let cases: [(f64, &[f64]); 4] = [
        (1., &[92., 11.]),
        (0., &[92., 11., 12.]),
        (2., &[92., 12., 91., 11., 92., 12.]),
        (1., &[92., 11.]),
    ];
    let mut warm = Evaluator::default();
    for (mode, expected) in cases {
        set_mode(&mut graph, add, mode);
        let result = warm.evaluate(&graph, &|| false);
        assert_eq!(result.outputs[&add].as_ref().unwrap(), &list(expected));
        assert_eq!(result.outputs[&a].as_ref().unwrap(), &list(&[2., 1., 2.]));
        assert_eq!(result.outputs[&b].as_ref().unwrap(), &list(&[90., 10.]));

        let encoded = serde_json::to_vec(&Project::new("list matching", graph.clone())).unwrap();
        let loaded = decode_project(&encoded).unwrap().graph;
        assert_eq!(loaded.node(add).unwrap().params[MATCH_PARAM], mode);
        let cold = Evaluator::default().evaluate(&loaded, &|| false);
        assert_eq!(cold.outputs[&add].as_ref().unwrap(), &list(expected));
    }

    // Add is commutative, but the sequence of Cross tuples is not.
    set_mode(&mut graph, add, 2.);
    graph.connect(b, add, "a").unwrap();
    graph.connect(a, add, "b").unwrap();
    let result = warm.evaluate(&graph, &|| false);
    assert_eq!(
        result.outputs[&add].as_ref().unwrap(),
        &list(&[92., 91., 92., 12., 11., 12.])
    );
}

#[test]
fn connected_empty_list_on_either_port_clears_item_output_and_recovers() {
    let mut graph = Graph::default();
    let a = source(&mut graph, &[2., 1., 2.]);
    let b = source(&mut graph, &[90., 10.]);
    let empty = source(&mut graph, &[]);
    let add = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let mut warm = Evaluator::default();
    let cases: [(f64, &[f64]); 3] = [
        (1., &[92., 11.]),
        (0., &[92., 11., 12.]),
        (2., &[92., 12., 91., 11., 92., 12.]),
    ];
    for (mode, expected) in cases {
        set_mode(&mut graph, add, mode);
        for (left, right, wanted) in [
            (a, b, expected),
            (empty, b, &[][..]),
            (a, empty, &[][..]),
            (empty, empty, &[][..]),
            (a, b, expected),
        ] {
            graph.connect(left, add, "a").unwrap();
            graph.connect(right, add, "b").unwrap();
            let result = warm.evaluate(&graph, &|| false);
            assert_eq!(result.outputs[&add].as_ref().unwrap(), &list(wanted));
        }
    }
}

#[test]
fn split_cross_nodes_emit_aligned_streams_in_port_order() {
    let mut graph = Graph::default();
    let a = source(&mut graph, &[2., 1., 2.]);
    let b = source(&mut graph, &[90., 10.]);
    let empty = source(&mut graph, &[]);
    let cross_a = graph.add(NodeKind::SetCrossA, [0.; 2]).unwrap();
    let cross_b = graph.add(NodeKind::SetCrossB, [0.; 2]).unwrap();
    let mut warm = Evaluator::default();

    let cases: [(NodeId, NodeId, &[f64], &[f64]); 5] = [
        (
            a,
            b,
            &[2., 2., 1., 1., 2., 2.],
            &[90., 10., 90., 10., 90., 10.],
        ),
        (
            b,
            a,
            &[90., 90., 90., 10., 10., 10.],
            &[2., 1., 2., 2., 1., 2.],
        ),
        (a, empty, &[], &[]),
        (empty, b, &[], &[]),
        (empty, empty, &[], &[]),
    ];
    for (left, right, want_a, want_b) in cases {
        for node in [cross_a, cross_b] {
            graph.connect(left, node, "a").unwrap();
            graph.connect(right, node, "b").unwrap();
        }
        let result = warm.evaluate(&graph, &|| false);
        assert_eq!(result.outputs[&cross_a].as_ref().unwrap(), &list(want_a));
        assert_eq!(result.outputs[&cross_b].as_ref().unwrap(), &list(want_b));
    }
}
