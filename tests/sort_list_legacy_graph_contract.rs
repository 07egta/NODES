//! Independent legacy graph acceptance fixture, not a grouped-port implementation.
//!
//! GH's public Sort List contract is numeric ascending K and synchronous A:
//! https://grasshopperdocs.com/components/grasshoppersets/sortList.html
//! https://www.grasshopper3d.com/forum/topics/sorting-using-keys-values-aka-synchronous-sorting
//! Unequal lengths are reported as errors:
//! https://discourse.mcneel.com/t/sort-list-error-cant-be-fixed/106644
//! GH does not publicly guarantee stable ties; stable ties are a NODES policy:
//! https://discourse.mcneel.com/t/sort-list-bug/205168
//! #1119/#1236 own grouped output integration; #1003 owns sort kernel changes.
//! Exercise only main's existing single-output nodes, not their proposed APIs.

use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};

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

fn bake(graph: &mut Graph, data: &Tree) -> NodeId {
    let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    graph.bake_node(id, data).unwrap();
    id
}

fn keyed(graph: &mut Graph, keys: NodeId, values: NodeId) -> NodeId {
    let id = graph.add(NodeKind::SetSortByKeys, [0.; 2]).unwrap();
    graph.connect(values, id, "values").unwrap();
    graph.connect(keys, id, "keys").unwrap();
    id
}

#[test]
fn independent_legacy_lanes_preserve_correspondence_across_long_ties_and_branches() {
    let p = &[2, 3];
    let empty = &[5];
    let q = &[9];
    let keys = tree(&[
        (
            p,
            &[
                2., 1., 2., 0., 1., 2., 0., 1., 2., 0., 1., 2., 0., 1., 2., 0., 1., 2.,
            ],
        ),
        (empty, &[]),
        (q, &[2., -1., 2.]),
    ]);
    let a = tree(&[
        (
            p,
            &[
                0., 1., 2., 3., 4., 5., 6., 7., 8., 9., 10., 11., 12., 13., 14., 15., 16.,
                17.,
            ],
        ),
        (empty, &[]),
        (q, &[40., 41., 42.]),
    ]);
    let b = tree(&[
        (
            p,
            &[
                90., 89., 88., 87., 86., 85., 84., 83., 82., 81., 80., 79., 78., 77., 76.,
                75., 74., 73.,
            ],
        ),
        (empty, &[]),
        (q, &[70., 80., 60.]),
    ]);

    let mut graph = Graph::default();
    let key_id = bake(&mut graph, &keys);
    let a_id = bake(&mut graph, &a);
    let b_id = bake(&mut graph, &b);
    let k_out = graph.add(NodeKind::SortList, [0.; 2]).unwrap();
    graph.connect(key_id, k_out, "values").unwrap();
    let a_out = keyed(&mut graph, key_id, a_id);
    let b_out = keyed(&mut graph, key_id, b_id);
    let result = Evaluator::default().evaluate(&graph, &|| false);

    // Fixed independently calculated expectations: no production sort as oracle.
    // The 18-item branch exercises repeated ties beyond the small-list case.
    let expected_keys = tree(&[
        (
            p,
            &[
                0., 0., 0., 0., 0., 1., 1., 1., 1., 1., 1., 2., 2., 2., 2., 2., 2., 2.,
            ],
        ),
        (empty, &[]),
        (q, &[-1., 2., 2.]),
    ]);
    let expected_a = tree(&[
        (
            p,
            &[
                3., 6., 9., 12., 15., 1., 4., 7., 10., 13., 16., 0., 2., 5., 8., 11., 14.,
                17.,
            ],
        ),
        (empty, &[]),
        (q, &[41., 40., 42.]),
    ]);
    let expected_b = tree(&[
        (
            p,
            &[
                87., 84., 81., 78., 75., 89., 86., 83., 80., 77., 74., 90., 88., 85., 82.,
                79., 76., 73.,
            ],
        ),
        (empty, &[]),
        (q, &[80., 70., 60.]),
    ]);
    for (id, expected) in [
        (key_id, &keys),
        (a_id, &a),
        (b_id, &b),
        (k_out, &expected_keys),
        (a_out, &expected_a),
        (b_out, &expected_b),
    ] {
        assert_eq!(result.outputs[&id].as_ref().unwrap(), expected);
    }
}

#[test]
fn late_branch_length_mismatch_is_an_error_not_partial_output() {
    let keys = tree(&[(&[2], &[3., 1.]), (&[9], &[2., 1.])]);
    let mut graph = Graph::default();
    let key_id = bake(&mut graph, &keys);
    let k_out = graph.add(NodeKind::SortList, [0.; 2]).unwrap();
    graph.connect(key_id, k_out, "values").unwrap();

    let mut invalid_nodes = Vec::new();
    for bad in [&[8.][..], &[8., 9., 10.], &[]] {
        let data = tree(&[(&[2], &[40., 50.]), (&[9], bad)]);
        let values = bake(&mut graph, &data);
        invalid_nodes.push(keyed(&mut graph, key_id, values));
    }
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for node in invalid_nodes {
        let error = result.outputs[&node].as_ref().unwrap_err();
        assert!(error.contains("キーの数と値の数"), "{error}");
    }
    assert_eq!(
        result.outputs[&k_out].as_ref().unwrap(),
        &tree(&[(&[2], &[1., 3.]), (&[9], &[1., 2.])])
    );
}
