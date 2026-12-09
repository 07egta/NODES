//! Flip Matrix node-level regression fixtures, not Rhino/GH runtime captures.
//! Public GH1 guide: https://developer.rhino3d.com/en/guides/grasshopper/gh-algorithms-and-data-structures/advanced-data-structures/
//! Section 3.5.6: rectangular transpose, null padding for unequal row lengths,
//! and rejection of mixed-depth paths.
//! David Rutten's explanation of the single varying path locus:
//! https://www.grasshopper3d.com/forum/topics/all-paths-may-only-differ-at-a-single-locus
//!
//! NODES currently supports only a varying final path index and rectangular
//! rows. Runtime Null is not available; ragged input must error, not truncate,
//! pad with zero, or masquerade as an empty successful result. Empty and sparse
//! path behavior below is a native contract, not verified GH runtime parity.
//! Existing direct data_tree tests cover the transpose algorithm; these tests
//! exercise the public node adapter and actual connected graph evaluation.

use nodes::data_tree_nodes::run_tree;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Tree, Value};

const UNSUPPORTED: &str = "同じ親パスの長方形データだけを転置できます。";

fn tree(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, row)| {
                (
                    path.to_vec(),
                    row.iter().copied().map(Value::Number).collect(),
                )
            })
            .collect(),
    }
}

fn assert_connected_case(input: Tree, expected: Result<Tree, &str>) {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    graph.bake_node(source, &input).unwrap();
    let flip = graph.add(NodeKind::FlipMatrix, [200., 0.]).unwrap();
    graph.connect(source, flip, "tree").unwrap();
    let downstream = graph.add(NodeKind::FlipMatrix, [400., 0.]).unwrap();
    graph.connect(flip, downstream, "tree").unwrap();

    let expected = expected.map_err(str::to_owned);
    assert_eq!(
        run_tree(
            graph.node(flip).unwrap(),
            std::slice::from_ref(&input),
            &|| false,
        ),
        expected
    );

    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert!(!result.cancelled);
    assert_eq!(result.outputs.get(&source), Some(&Ok(input)));
    assert_eq!(result.outputs.get(&flip), Some(&expected));
    let next = result.outputs.get(&downstream).expect("downstream visited");
    if expected.is_err() {
        // A failed Flip must propagate an upstream error, not pass an empty
        // tree to the next node and report successful computation.
        assert!(next.as_ref().unwrap_err().contains("入力元にエラー"));
    } else {
        assert!(next.is_ok());
    }
}

#[test]
fn rectangular_node_transposes_in_numeric_path_order() {
    // Input declaration order differs from numeric path order: {4;2}, {4;10}.
    assert_connected_case(
        tree(&[(&[4, 10], &[40., 50., 60.]), (&[4, 2], &[10., 20., 30.])]),
        Ok(tree(&[
            (&[4, 0], &[10., 40.]),
            (&[4, 1], &[20., 50.]),
            (&[4, 2], &[30., 60.]),
        ])),
    );
}

#[test]
fn single_row_column_and_cell_keep_every_item() {
    assert_connected_case(
        tree(&[(&[7, 9], &[10., 20., 30.])]),
        Ok(tree(&[
            (&[7, 0], &[10.]),
            (&[7, 1], &[20.]),
            (&[7, 2], &[30.]),
        ])),
    );
    assert_connected_case(
        tree(&[
            (&[7, 2], &[10.]),
            (&[7, 5], &[20.]),
            (&[7, 9], &[30.]),
        ]),
        Ok(tree(&[(&[7, 0], &[10., 20., 30.])])),
    );
    assert_connected_case(
        tree(&[(&[7, 9], &[0.])]),
        Ok(tree(&[(&[7, 0], &[0.])])),
    );
}

#[test]
fn connected_empty_tree_is_not_a_missing_connection() {
    assert_connected_case(Tree::default(), Ok(Tree::default()));
    let empty_rows = tree(&[(&[6, 3], &[]), (&[6, 7], &[])]);
    assert_connected_case(empty_rows.clone(), Ok(empty_rows));

    let mut graph = Graph::default();
    let flip = graph.add(NodeKind::FlipMatrix, [0.; 2]).unwrap();
    assert!(run_tree(graph.node(flip).unwrap(), &[], &|| false).is_err());
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert!(!result.cancelled);
    assert_eq!(
        result.outputs.get(&flip),
        Some(&Err("「ツリー」を接続してください。".into()))
    );
}

#[test]
fn unsupported_shapes_never_report_success_at_the_node_boundary() {
    let cases = [
        // GH1 pads missing cells with Null: {0}=[1,3], {1}=[2,null].
        tree(&[(&[0], &[1., 2.]), (&[1], &[3.])]),
        // The first row is empty. A zero-width shortcut must not discard 0.
        tree(&[(&[0], &[]), (&[1], &[0.])]),
        // Mixed path depth is also rejected by the documented GH1 component.
        tree(&[(&[0], &[1.]), (&[1, 0], &[2.])]),
        // One varying non-final locus: GH1 accepts this topology in principle,
        // but NODES's current sibling-only policy rejects it.
        tree(&[(&[2, 7], &[1., 2.]), (&[5, 7], &[3., 4.])]),
        // Two varying loci: no unambiguous matrix-like path axis.
        tree(&[(&[2, 7], &[1.]), (&[5, 8], &[2.])]),
    ];
    for input in cases {
        assert_connected_case(input, Err(UNSUPPORTED));
    }
}
