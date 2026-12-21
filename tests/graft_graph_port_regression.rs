//! Graph-level Graft contracts, distinct from the direct helper tests in #1751.
//! GH1 SDK: https://developer.rhino3d.com/api/gh1/type/grasshopper.datatree-1/
//! GH1 modes: https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.gh-graftmode/
//! Empty-path retention and depth limits below are NODES-specific policies.
use nodes::data_tree::{MAX_DEPTH, PORT_PREFIX};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};

fn numbers(branches: &[(&[u32], &[f64])]) -> Tree {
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

fn source(graph: &mut Graph, tree: &Tree) -> NodeId {
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.bake_node(id, tree).unwrap();
    id
}

fn graft_node(graph: &mut Graph, input: NodeId) -> NodeId {
    let id = graph.add(NodeKind::Graft, [0., 0.]).unwrap();
    graph.connect(input, id, "geometry").unwrap();
    id
}

fn grafted_port(graph: &mut Graph, input: NodeId) -> NodeId {
    let id = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    graph.connect(input, id, "value").unwrap();
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert(format!("{PORT_PREFIX}value"), 2.);
    id
}

#[test]
fn node_and_input_port_graft_match_literal_ragged_tree() {
    let input = numbers(&[
        (&[10, 4], &[-2., 0.]),
        (&[7, 0], &[]),
        (&[2, 4], &[9., 3., 9.]),
        (&[8, 2, 1], &[]),
        (&[7], &[5.]),
    ]);
    let expected = numbers(&[
        (&[2, 4, 0], &[9.]),
        (&[2, 4, 1], &[3.]),
        (&[2, 4, 2], &[9.]),
        (&[7, 0], &[5.]),
        (&[8, 2, 1], &[]),
        (&[10, 4, 0], &[-2.]),
        (&[10, 4, 1], &[0.]),
    ]);
    let mut graph = Graph::default();
    let src = source(&mut graph, &input);
    let node = graft_node(&mut graph, src);
    let port = grafted_port(&mut graph, src);
    let mut evaluator = Evaluator::default();

    for _ in 0..2 {
        let evaluation = evaluator.evaluate(&graph, &|| false);
        assert_eq!(evaluation.outputs[&src], Ok(input.clone()));
        assert_eq!(evaluation.outputs[&node], Ok(expected.clone()));
        assert_eq!(evaluation.outputs[&port], Ok(expected.clone()));
    }
}

#[test]
fn successive_grafts_append_an_index_at_each_stage() {
    let input = numbers(&[(&[3], &[4., 1.]), (&[8, 2], &[6.]), (&[9], &[])]);
    let first = numbers(&[
        (&[3, 0], &[4.]),
        (&[3, 1], &[1.]),
        (&[8, 2, 0], &[6.]),
        (&[9], &[]),
    ]);
    let second = numbers(&[
        (&[3, 0, 0], &[4.]),
        (&[3, 1, 0], &[1.]),
        (&[8, 2, 0, 0], &[6.]),
        (&[9], &[]),
    ]);
    let mut graph = Graph::default();
    let src = source(&mut graph, &input);
    let once = graft_node(&mut graph, src);
    let twice = graft_node(&mut graph, once);
    let port_then_node = grafted_port(&mut graph, src);
    let combined = graft_node(&mut graph, port_then_node);
    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(evaluation.outputs[&once], Ok(first.clone()));
    assert_eq!(evaluation.outputs[&port_then_node], Ok(first));
    assert_eq!(evaluation.outputs[&twice], Ok(second.clone()));
    assert_eq!(evaluation.outputs[&combined], Ok(second));
}

#[test]
fn connected_empty_tree_is_not_an_empty_branch_or_missing_wire() {
    let mut graph = Graph::default();
    let disconnected = graph.add(NodeKind::Graft, [0., 0.]).unwrap();
    let branchless = Tree::default();
    let explicit = numbers(&[(&[5, 2], &[]), (&[9], &[])]);
    let empty_src = source(&mut graph, &branchless);
    let explicit_src = source(&mut graph, &explicit);
    let empty_node = graft_node(&mut graph, empty_src);
    let empty_port = grafted_port(&mut graph, empty_src);
    let explicit_node = graft_node(&mut graph, explicit_src);
    let explicit_port = grafted_port(&mut graph, explicit_src);

    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    assert!(evaluation.outputs[&disconnected].is_err());
    assert_eq!(evaluation.outputs[&empty_node], Ok(branchless.clone()));
    assert_eq!(evaluation.outputs[&empty_port], Ok(branchless));
    assert_eq!(evaluation.outputs[&explicit_node], Ok(explicit.clone()));
    assert_eq!(evaluation.outputs[&explicit_port], Ok(explicit));
}

#[test]
fn second_graft_rejects_excess_depth_and_recovers_after_input_change() {
    let parent = vec![1; MAX_DEPTH - 1];
    let mut child = parent.clone();
    child.push(0);
    let input = numbers(&[(&parent, &[17.])]);
    let first = numbers(&[(&child, &[17.])]);
    let mut graph = Graph::default();
    let src = source(&mut graph, &input);
    let once = graft_node(&mut graph, src);
    let twice = graft_node(&mut graph, once);
    let port = grafted_port(&mut graph, once);
    let mut evaluator = Evaluator::default();

    let evaluation = evaluator.evaluate(&graph, &|| false);
    assert_eq!(evaluation.outputs[&once], Ok(first));
    assert!(evaluation.outputs[&twice].is_err());
    assert!(evaluation.outputs[&port].is_err());

    graph.unbake_node(src).unwrap();
    graph.bake_node(src, &numbers(&[(&[4], &[23.])])).unwrap();
    let recovered = evaluator.evaluate(&graph, &|| false);
    assert_eq!(recovered.outputs[&once], Ok(numbers(&[(&[4, 0], &[23.])])));
    assert_eq!(
        recovered.outputs[&twice],
        Ok(numbers(&[(&[4, 0, 0], &[23.])]))
    );
    assert_eq!(
        recovered.outputs[&port],
        Ok(numbers(&[(&[4, 0, 0], &[23.])]))
    );
}
