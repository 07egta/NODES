//! Native graph boundary fixtures, independent of the staged Path/Null API.
//!
//! GH1 SDK distinguishes no branches, empty branches, null items and invalid goo:
//! https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.gh-structure-1/
//! https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.types.igh-goo/
//! The Clean Tree component's two switches are documented at:
//! https://grasshopperdocs.com/components/grasshoppersets/cleanTree.html
//! These are public-contract-derived expectations, not captured GH runtime output.
//! Do not use zero, NaN, an empty branch, or an error as a native Null stand-in.

use nodes::engine::Evaluator;
use nodes::gh_sets::run_tree;
use nodes::model::{Graph, NodeId, NodeKind as K, Tree, Value};

fn add(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn root_empty() -> Tree {
    Tree {
        branches: [(vec![0], vec![])].into(),
    }
}

#[test]
fn connected_empty_tree_and_empty_branch_survive_relay_and_clean_empty_off() {
    let mixed = Tree {
        branches: [
            (vec![2], vec![]),
            (vec![5, 1], vec![Value::Number(0.), Value::Point([0.; 3])]),
            (vec![9], vec![]),
        ]
        .into(),
    };
    let mixed_cleaned = Tree {
        branches: [(vec![5, 1], vec![Value::Number(0.), Value::Point([0.; 3])])].into(),
    };
    for (input, cleaned) in [
        (Tree::default(), Tree::default()),
        (root_empty(), Tree::default()),
        (mixed, mixed_cleaned),
    ] {
        let mut graph = Graph::default();
        let source = add(&mut graph, K::Reroute);
        graph.bake_node(source, &input).unwrap();
        let relay = add(&mut graph, K::Reroute);
        let keep = add(&mut graph, K::TreeClean);
        let remove = add(&mut graph, K::TreeClean);
        graph.connect(source, relay, "value").unwrap();
        graph.connect(relay, keep, "tree").unwrap();
        graph.connect(relay, remove, "tree").unwrap();
        graph
            .node_mut(keep)
            .unwrap()
            .params
            .insert("empty".into(), 0.);
        graph
            .node_mut(remove)
            .unwrap()
            .params
            .insert("empty".into(), 1.);
        graph.validate().unwrap();

        let evaluated = Evaluator::default().evaluate(&graph, &|| false);
        assert!(!evaluated.cancelled);
        assert_eq!(evaluated.outputs[&source].as_ref().unwrap(), &input);
        assert_eq!(evaluated.outputs[&relay].as_ref().unwrap(), &input);
        assert_eq!(evaluated.outputs[&keep].as_ref().unwrap(), &input);
        assert_eq!(evaluated.outputs[&remove].as_ref().unwrap(), &cleaned);
    }
}

#[test]
fn missing_wire_and_upstream_failure_are_not_successful_empty_outputs() {
    let mut graph = Graph::default();
    let missing = add(&mut graph, K::Reroute);
    let divide = add(&mut graph, K::Divide);
    graph
        .node_mut(divide)
        .unwrap()
        .params
        .insert("b".into(), 0.);
    let failed = add(&mut graph, K::Reroute);
    graph.connect(divide, failed, "value").unwrap();
    let downstream = add(&mut graph, K::TreeClean);
    graph.connect(failed, downstream, "tree").unwrap();
    let source = add(&mut graph, K::Reroute);
    let empty = root_empty();
    graph.bake_node(source, &empty).unwrap();
    let independent = add(&mut graph, K::Reroute);
    graph.connect(source, independent, "value").unwrap();
    graph.validate().unwrap();

    let evaluated = Evaluator::default().evaluate(&graph, &|| false);
    assert!(!evaluated.cancelled);
    assert!(
        evaluated.outputs[&missing]
            .as_ref()
            .unwrap_err()
            .contains("接続してください")
    );
    assert!(evaluated.outputs[&divide].is_err());
    for id in [failed, downstream] {
        assert!(
            evaluated.outputs[&id]
                .as_ref()
                .unwrap_err()
                .contains("入力元にエラー")
        );
    }
    assert_eq!(evaluated.outputs[&independent].as_ref().unwrap(), &empty);
}

#[test]
fn invalid_snapshot_is_rejected_without_replacing_live_zero_with_absence() {
    let mut graph = Graph::default();
    let source = add(&mut graph, K::Number);
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 0.);
    let relay = add(&mut graph, K::Reroute);
    graph.connect(source, relay, "value").unwrap();
    let before = graph.clone();

    for invalid in [
        Value::Number(f64::NAN),
        Value::Number(f64::INFINITY),
        Value::Point([0., f64::NEG_INFINITY, 0.]),
    ] {
        let input = Tree {
            branches: [
                (vec![2], vec![Value::Number(0.), invalid]),
                (vec![8], vec![]),
            ]
            .into(),
        };
        assert!(graph.bake_node(relay, &input).is_err());
        assert_eq!(graph, before, "invalid value must not cut the input wire");
    }

    let evaluated = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        evaluated.outputs[&relay],
        Ok(Tree::single(Value::Number(0.)))
    );
}

/// Reproduction of the native component gap, not a passing compatibility test.
/// Current TreeClean only has tree/empty ports and rejects this three-input call.
/// When native invalid cleaning lands, adapt this call to the actual public port
/// mapping; both Boolean settings are true here, so their relative order is immaterial.
/// The non-finite number is a NODES-side invalid payload, not a simulated GH Null.
#[test]
#[ignore = "native Clean Tree invalid-item switch is not implemented on audited main"]
fn native_clean_tree_should_remove_invalid_items_and_empty_branches_independently() {
    let mut graph = Graph::default();
    let clean = add(&mut graph, K::TreeClean);
    let input = Tree {
        branches: [
            (vec![1], vec![Value::Number(f64::INFINITY)]),
            (vec![2], vec![]),
            (
                vec![5, 1],
                vec![Value::Number(0.), Value::Number(f64::INFINITY)],
            ),
        ]
        .into(),
    };
    let expected = Tree {
        branches: [(vec![5, 1], vec![Value::Number(0.)])].into(),
    };
    let both_on = Tree::single(Value::Number(1.));
    let actual = run_tree(
        graph.node(clean).unwrap(),
        &[input, both_on.clone(), both_on],
        &|| false,
    );
    assert_eq!(actual, Ok(expected));
}

/// Reuse the same evaluator through connection changes; a cached error or empty
/// result must never become the value of a later, different input state.
#[test]
fn rewiring_absence_and_invalid_inputs_recovers_without_stale_values() {
    let mut graph = Graph::default();
    let zero = add(&mut graph, K::Number);
    graph
        .node_mut(zero)
        .unwrap()
        .params
        .insert("value".into(), 0.);
    let empty = add(&mut graph, K::Reroute);
    graph.bake_node(empty, &root_empty()).unwrap();
    let branchless = add(&mut graph, K::Reroute);
    graph.bake_node(branchless, &Tree::default()).unwrap();
    let invalid = add(&mut graph, K::Divide);
    graph
        .node_mut(invalid)
        .unwrap()
        .params
        .insert("b".into(), 0.);
    let relay = add(&mut graph, K::Reroute);
    let clean = add(&mut graph, K::TreeClean);
    graph.connect(relay, clean, "tree").unwrap();
    graph
        .node_mut(clean)
        .unwrap()
        .params
        .insert("empty".into(), 0.);

    let zero_tree = Tree::single(Value::Number(0.));
    let cases = [
        (None, Err("接続してください")),
        (Some(zero), Ok(zero_tree.clone())),
        (Some(empty), Ok(root_empty())),
        (Some(branchless), Ok(Tree::default())),
        (Some(invalid), Err("入力元にエラー")),
        (None, Err("接続してください")),
        (Some(zero), Ok(zero_tree)),
        (Some(empty), Ok(root_empty())),
    ];
    let mut warm = Evaluator::default();
    for (source, expected) in cases {
        graph.disconnect(relay, "value");
        if let Some(source) = source {
            graph.connect(source, relay, "value").unwrap();
        }
        graph.validate().unwrap();
        let actual = warm.evaluate(&graph, &|| false);
        let cold = Evaluator::default().evaluate(&graph, &|| false);
        assert!(!actual.cancelled && !cold.cancelled);
        assert_eq!(actual.outputs, cold.outputs, "source: {source:?}");
        match expected {
            Ok(tree) => {
                assert_eq!(actual.outputs[&relay].as_ref().unwrap(), &tree);
                assert_eq!(actual.outputs[&clean].as_ref().unwrap(), &tree);
            }
            Err(message) => {
                assert!(
                    actual.outputs[&relay]
                        .as_ref()
                        .unwrap_err()
                        .contains(message)
                );
                assert!(
                    actual.outputs[&clean]
                        .as_ref()
                        .unwrap_err()
                        .contains("入力元にエラー")
                );
            }
        }
    }
}
