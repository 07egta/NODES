use nodes::data_tree::BranchMatch;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use nodes::multi_port::{PortRef, graph::PortGraph, list_item as local};
use std::{cell::Cell, collections::BTreeSet};

fn fixture() -> (PortGraph, NodeId) {
    let mut graph = Graph::default();
    let node = graph.add(NodeKind::ListItem, [0., 0.]).unwrap();
    let mut graph = graph.into_port_graph().unwrap();
    local::resize(&mut graph, node, (0, 0), (1, 1)).unwrap();
    (graph, node)
}

#[test]
fn matches_only_selected_lanes_and_same_signed_value_with_sparse_paths() {
    let (graph, node) = fixture();
    let list = [Value::Number(-0.0), Value::Number(7.)];
    let indices = [Value::Number(0.)];
    let wraps = [Value::Number(0.)];
    let input = || {
        [[4].as_slice(), [7, 3].as_slice()]
            .into_iter()
            .map(|p| BranchMatch {
                path: p.to_vec(),
                lists: vec![&list, &indices, &wraps],
            })
    };
    let before = graph.clone();
    let all_work = Cell::new(0);
    let all = local::solve_matched(&graph, node, input(), &|| {
        all_work.set(all_work.get() + 1);
        false
    })
    .unwrap();
    let needed_work = Cell::new(0);
    let demanded =
        local::solve_requested_matched(&graph, node, &BTreeSet::from([0]), input(), &|| {
            needed_work.set(needed_work.get() + 1);
            false
        })
        .unwrap();
    assert_eq!(demanded.len(), 1);
    assert!(all[&PortRef { node, port: 2 }].is_err());
    let actual = &demanded[&PortRef { node, port: 0 }];
    assert_eq!(actual, &all[&PortRef { node, port: 0 }]);
    let output = actual.as_ref().unwrap();
    assert_eq!(
        output.branches.keys().cloned().collect::<Vec<_>>(),
        [vec![4], vec![7, 3]]
    );
    assert!(output.branches.values().all(
        |values| matches!(&values[..],[Value::Number(v)] if v.to_bits()==(-0.0_f64).to_bits())
    ));
    assert!(needed_work.get() < all_work.get());
    assert_eq!(graph, before);
}

#[test]
fn malformed_requests_are_rejected_before_consuming_input() {
    let (graph, node) = fixture();
    let calls = Cell::new(0);
    for requested in [BTreeSet::new(), BTreeSet::from([0, 64])] {
        let input = std::iter::once_with(|| {
            calls.set(calls.get() + 1);
            BranchMatch {
                path: vec![0],
                lists: vec![],
            }
        });
        assert!(
            local::solve_requested_matched(&graph, node, &requested, input, &|| false)
                .unwrap_err()
                .contains("要求出力")
        );
    }
    assert_eq!(calls.get(), 0);
}

#[test]
fn selected_solver_still_refuses_duplicate_path_and_cancellation() {
    let (graph, node) = fixture();
    let list = [Value::Number(1.)];
    let indices = [Value::Number(0.)];
    let wrap = [Value::Number(0.)];
    let input = || {
        (0..2).map(|_| BranchMatch {
            path: vec![7, 3],
            lists: vec![&list, &indices, &wrap],
        })
    };
    assert!(
        local::solve_requested_matched(&graph, node, &BTreeSet::from([0]), input(), &|| false)
            .unwrap_err()
            .contains("重複")
    );
    let checked = Cell::new(0);
    let result =
        local::solve_requested_matched(&graph, node, &BTreeSet::from([0]), input(), &|| {
            checked.set(checked.get() + 1);
            checked.get() == 3
        });
    assert!(result.unwrap_err().contains("停止"));
}

#[test]
fn selected_lanes_are_not_charged_for_unrequested_large_trees() {
    let (mut graph, node) = fixture();
    local::resize(&mut graph, node, (1, 1), (1, 2)).unwrap();
    let list = ['a', 'b', 'c', 'd'].map(|ch| Value::Text(ch.to_string().repeat(1_000).into()));
    let indices = vec![Value::Number(0.); 900];
    let wraps = [Value::Number(1.)];
    let input = || {
        std::iter::once(BranchMatch {
            path: vec![2, 7],
            lists: vec![&list, &indices, &wraps],
        })
    };
    // Each lane is independently under the 1.5M per-lane limit, but all four
    // are 3.6M together, above the 3M aggregate limit.
    assert!(
        local::solve_matched(&graph, node, input(), &|| false)
            .unwrap_err()
            .contains("出力容量")
    );
    let neg = local::port_id(-1).unwrap();
    let pos = local::port_id(2).unwrap();
    let requested = BTreeSet::from([neg, pos]);
    let results =
        local::solve_requested_matched(&graph, node, &requested, input(), &|| false).unwrap();
    assert_eq!(results.len(), 2);
    for (port, expected) in [(neg, &list[3]), (pos, &list[2])] {
        let output = results[&PortRef { node, port }].as_ref().unwrap();
        let values = &output.branches[&vec![2, 7]];
        assert_eq!(values.len(), indices.len());
        assert!(values.iter().all(|value| value == expected));
    }
}
