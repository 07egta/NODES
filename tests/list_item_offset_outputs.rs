use nodes::data_tree::{BranchMatch, match_branches};
use nodes::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::PortRef;
use nodes::multi_port::graph::PortGraph;
use nodes::multi_port::list_item::{layout, port_id, resize, solve_matched};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Fixture {
    name: String,
    list: Vec<f64>,
    indices: Vec<f64>,
    wrap: bool,
    expected: BTreeMap<i32, Option<Vec<f64>>>,
}

fn number_tree(values: &[f64]) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], values.iter().copied().map(Value::Number).collect())]),
    }
}

fn native() -> (PortGraph, NodeId, NodeId) {
    let mut graph = Graph::default();
    let item = graph.add(NodeKind::ListItem, [0., 0.]).unwrap();
    let consumer = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    (graph.into_port_graph().unwrap(), item, consumer)
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

#[test]
fn independent_offset_fixtures() {
    let fixtures: Vec<Fixture> =
        serde_json::from_str(include_str!("fixtures/list_item_offset_cases.json")).unwrap();
    let (mut graph, item, _) = native();
    resize(&mut graph, item, (0, 0), (2, 2)).unwrap();
    for fixture in fixtures {
        let inputs = [
            number_tree(&fixture.list),
            number_tree(&fixture.indices),
            number_tree(&[if fixture.wrap { 1. } else { 0. }]),
        ];
        let results =
            solve_matched(&graph, item, match_branches(&inputs).unwrap(), &|| false).unwrap();
        assert_eq!(results.len(), 5);
        for (offset, expected) in fixture.expected {
            // Literal port IDs, independent of the implementation's encoding.
            let id = match offset {
                -2 => 4,
                -1 => 2,
                0 => 0,
                1 => 1,
                2 => 3,
                _ => panic!("unexpected fixture offset"),
            };
            let result = &results[&endpoint(item, id)];
            match expected {
                Some(values) => assert_eq!(
                    result.as_ref().unwrap(),
                    &number_tree(&values),
                    "{} offset {offset}",
                    fixture.name
                ),
                None => assert!(result.is_err(), "{} offset {offset}", fixture.name),
            }
        }
    }
}

#[test]
fn stable_ids_and_wires_survive_growth_and_refused_removal() {
    let (mut graph, item, consumer) = native();
    assert_eq!(port_id(0), Some(0));
    assert_eq!(port_id(-1), Some(2));
    assert_eq!(port_id(1), Some(1));
    assert_eq!(port_id(i32::MIN), None);
    assert!(resize(&mut graph, item, (0, 0), (1, 1)).unwrap());
    graph.connect(endpoint(item, 1), consumer, "a").unwrap();
    graph.connect(endpoint(item, 0), consumer, "a").unwrap();
    graph.connect(endpoint(item, 2), consumer, "b").unwrap();
    let wires = graph.wires().to_vec();
    assert!(resize(&mut graph, item, (1, 1), (2, 2)).unwrap());
    let ports = layout(&graph, item).unwrap();
    assert_eq!(
        ports.iter().map(|port| port.id).collect::<Vec<_>>(),
        [4, 2, 0, 1, 3]
    );
    assert_eq!(
        ports.iter().map(|port| port.label).collect::<Vec<_>>(),
        ["-2", "-1", "i", "+1", "+2"]
    );
    assert!(ports.iter().all(|port| port.kind == DataType::Any));
    assert_eq!(graph.wires(), wires.as_slice());
    assert_eq!(
        graph.incoming(consumer, "a").unwrap(),
        [endpoint(item, 1), endpoint(item, 0)]
    );
    let before = graph.clone();
    // Existing graph API deliberately refuses even unwired removal. Do not
    // silently disconnect, reorder, or reuse IDs.
    assert!(resize(&mut graph, item, (2, 2), (1, 1)).is_err());
    assert!(resize(&mut graph, item, (1, 1), (3, 3)).is_err());
    assert!(resize(&mut graph, item, (2, 2), (33, 2)).is_err());
    assert_eq!(graph, before);
    assert!(!resize(&mut graph, item, (2, 2), (2, 2)).unwrap());
}

#[test]
fn published_partition_example_numeric_analogue_and_sparse_paths() {
    let (mut graph, item, _) = native();
    resize(&mut graph, item, (1, 2), (1, 2)).unwrap_err();
    resize(&mut graph, item, (0, 0), (1, 2)).unwrap();
    let input = Tree {
        branches: BTreeMap::from([
            (vec![2], vec![Value::Number(1.), Value::Number(2.)]),
            (
                vec![7, 3],
                (3..=7).map(|n| Value::Number(f64::from(n))).collect(),
            ),
            (
                vec![9],
                (8..=10).map(|n| Value::Number(f64::from(n))).collect(),
            ),
        ]),
    };
    let inputs = [input, number_tree(&[0.]), number_tree(&[0.])];
    let results = solve_matched(&graph, item, match_branches(&inputs).unwrap(), &|| false).unwrap();
    let expected = |values: [f64; 3]| Tree {
        branches: BTreeMap::from([
            (vec![2], vec![Value::Number(values[0])]),
            (vec![7, 3], vec![Value::Number(values[1])]),
            (vec![9], vec![Value::Number(values[2])]),
        ]),
    };
    assert_eq!(results[&endpoint(item, 0)], Ok(expected([1., 3., 8.])));
    assert_eq!(results[&endpoint(item, 1)], Ok(expected([2., 4., 9.])));
    assert!(results[&endpoint(item, 3)].is_err());
    assert!(results[&endpoint(item, 2)].is_err());
    let mut wrapped = inputs;
    wrapped[2] = number_tree(&[1.]);
    let results =
        solve_matched(&graph, item, match_branches(&wrapped).unwrap(), &|| false).unwrap();
    assert_eq!(results[&endpoint(item, 2)], Ok(expected([2., 7., 10.])));
    assert_eq!(results[&endpoint(item, 3)], Ok(expected([1., 5., 10.])));
}

#[test]
fn generic_items_empty_branches_and_malformed_input() {
    let (mut graph, item, _) = native();
    resize(&mut graph, item, (0, 0), (0, 1)).unwrap();
    let values = [Value::Point([1., 2., 3.]), Value::Number(7.)];
    let index = [Value::Number(0.)];
    let wrap = [Value::Number(1.)];
    let branches = [
        BranchMatch {
            path: vec![4, 2],
            lists: vec![&values, &index, &wrap],
        },
        BranchMatch {
            path: vec![8],
            lists: vec![&[], &index, &wrap],
        },
    ];
    let results = solve_matched(&graph, item, branches, &|| false).unwrap();
    assert_eq!(
        results[&endpoint(item, 0)],
        Ok(Tree {
            branches: BTreeMap::from([
                (vec![4, 2], vec![Value::Point([1., 2., 3.])]),
                (vec![8], vec![]),
            ]),
        })
    );
    assert_eq!(
        results[&endpoint(item, 1)],
        Ok(Tree {
            branches: BTreeMap::from([(vec![4, 2], vec![Value::Number(7.)]), (vec![8], vec![]),]),
        })
    );
    let bad_index = [Value::Number(f64::INFINITY)];
    let invalid = BranchMatch {
        path: vec![0],
        lists: vec![&values, &bad_index, &wrap],
    };
    assert!(solve_matched(&graph, item, [invalid], &|| false).is_err());
    assert!(solve_matched(&graph, item, [], &|| true).is_err());
}

#[test]
fn combined_output_budget_is_checked_before_publication() {
    let (mut graph, item, _) = native();
    resize(&mut graph, item, (0, 0), (32, 32)).unwrap();
    // Each value is cheap to share but expensive by logical geometry weight.
    let curve = std::sync::Arc::new(nodes::model::Curve {
        points: vec![[0., 0., 0.]; 50_000],
        closed: false,
        geometry: None,
    });
    let values = [Value::Curve(curve)];
    let index = [Value::Number(0.)];
    let wrap = [Value::Number(1.)];
    let branch = BranchMatch {
        path: vec![0],
        lists: vec![&values, &index, &wrap],
    };
    assert!(solve_matched(&graph, item, [branch], &|| false).is_err());
}
