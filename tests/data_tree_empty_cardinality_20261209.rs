//! Zero-cardinality Data Tree contracts; no evaluator or storage changes.
//!
//! GH1 SDK distinguishes existing paths from items, and a structure with no
//! paths from one with empty branches:
//! https://developer.rhino3d.com/api/gh1/type/grasshopper.datatree-1/
//! https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.gh-structure-1/
//! Exact zero-cardinality transform results below are NODES policies, not
//! captured GH1/GH2 runtime output. Mixed nonempty/empty transform properties,
//! branch selection, prune-node controls and multi-output are covered elsewhere.

use nodes::data_tree::{self as dt, PortTransform};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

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

fn empty_rows() -> Tree {
    tree(&[(&[4, 2], &[]), (&[4, 8], &[])])
}

#[test]
fn zero_item_count_does_not_imply_absent_paths() {
    let absent = Tree::default();
    let rows = empty_rows();
    let numeric_zero = tree(&[(&[4, 2], &[0.]), (&[4, 8], &[])]);
    assert_eq!(absent.item_count(), 0);
    assert_eq!(rows.item_count(), 0);
    assert_ne!(absent, rows);
    assert!(dt::statistics(&absent).is_empty());
    assert_eq!(
        dt::statistics(&rows),
        vec![(vec![4, 2], 0), (vec![4, 8], 0)]
    );
    assert_eq!(
        dt::statistics(&numeric_zero),
        vec![(vec![4, 2], 1), (vec![4, 8], 0)]
    );
    assert_eq!(dt::branch(&absent, &[4, 2]), None);
    assert_eq!(dt::branch(&rows, &[4, 2]), Some(&[][..]));
    assert_eq!(dt::branch(&rows, &[4, 3]), None);
    assert_eq!(dt::item(&rows, &[4, 2], 0), None);
    assert_eq!(
        dt::item(&numeric_zero, &[4, 2], 0),
        Some(&Value::Number(0.))
    );
    assert!(dt::validate_topology(&absent).is_ok());
    assert!(dt::validate_topology(&rows).is_ok());
}

#[test]
fn zero_cardinality_port_transforms_use_explicit_topology_policies() {
    let absent = Tree::default();
    let rows = empty_rows();
    let flat = tree(&[(&[0], &[])]);
    let simple = tree(&[(&[2], &[]), (&[8], &[])]);
    for mode in [
        PortTransform::None,
        PortTransform::Graft,
        PortTransform::Reverse,
        PortTransform::Reparameterize,
    ] {
        assert_eq!(dt::apply_transform(&absent, mode), Ok(Tree::default()));
        assert_eq!(dt::apply_transform(&rows, mode), Ok(empty_rows()));
    }
    assert_eq!(
        dt::apply_transform(&absent, PortTransform::Flatten),
        Ok(flat.clone())
    );
    assert_eq!(dt::apply_transform(&rows, PortTransform::Flatten), Ok(flat));
    assert_eq!(
        dt::apply_transform(&absent, PortTransform::Simplify),
        Ok(Tree::default())
    );
    assert_eq!(
        dt::apply_transform(&rows, PortTransform::Simplify),
        Ok(simple)
    );
    // Zero-width rectangular sibling rows are kept; no rows stay absent.
    assert_eq!(dt::flip_matrix(&absent), Ok(Tree::default()));
    assert_eq!(dt::flip_matrix(&rows), Ok(empty_rows()));
    assert_eq!(rows, empty_rows());
}

#[test]
fn zero_cardinality_combinators_use_paths_not_only_item_count() {
    let absent = Tree::default();
    let rows = empty_rows();
    let other = tree(&[(&[4, 8], &[]), (&[9], &[])]);
    assert_eq!(
        dt::merge(&[absent.clone(), rows.clone(), other.clone()]),
        Ok(tree(&[(&[4, 2], &[]), (&[4, 8], &[]), (&[9], &[])]))
    );
    assert_eq!(
        dt::entwine(&[absent.clone(), rows.clone(), other]),
        Ok(tree(&[
            (&[1, 4, 2], &[]),
            (&[1, 4, 8], &[]),
            (&[2, 4, 8], &[]),
            (&[2, 9], &[]),
        ]))
    );
    // Both guides have zero items, but guide topology determines the result.
    let flat = tree(&[(&[0], &[])]);
    assert_eq!(dt::unflatten(&flat, &absent), Ok(Tree::default()));
    assert_eq!(dt::unflatten(&flat, &rows), Ok(empty_rows()));
    assert_eq!(dt::unflatten(&absent, &rows), Ok(empty_rows()));
    assert_eq!(dt::prune_empty(&rows), Ok(Tree::default()));
    assert_eq!(rows, empty_rows());
}

#[test]
fn native_saved_graph_observes_zero_counts_after_flatten_graft_and_unflatten() {
    // Exercise the normal single-output evaluator and real project loader,
    // not a mock matching engine or synthetic serialization schema.
    for (source_tree, expected_counts) in [
        (Tree::default(), Tree::default()),
        (empty_rows(), tree(&[(&[4, 2], &[0.]), (&[4, 8], &[0.])])),
    ] {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        graph.bake_node(source, &source_tree).unwrap();
        let graft = graph.add(NodeKind::Graft, [0., 0.]).unwrap();
        let flat = graph.add(NodeKind::Flatten, [0., 0.]).unwrap();
        let restore = graph.add(NodeKind::UnflattenTree, [0., 0.]).unwrap();
        let stats = graph.add(NodeKind::TreeStatistics, [0., 0.]).unwrap();
        let flat_stats = graph.add(NodeKind::TreeStatistics, [0., 0.]).unwrap();
        let port_stats = graph.add(NodeKind::TreeStatistics, [0., 0.]).unwrap();
        graph.connect(source, graft, "geometry").unwrap();
        graph.connect(graft, flat, "geometry").unwrap();
        graph.connect(flat, restore, "a").unwrap();
        graph.connect(source, restore, "guide").unwrap();
        graph.connect(restore, stats, "tree").unwrap();
        graph.connect(flat, flat_stats, "tree").unwrap();
        graph.connect(source, port_stats, "tree").unwrap();
        graph
            .node_mut(port_stats)
            .unwrap()
            .params
            .insert(format!("{}tree", dt::PORT_PREFIX), 1.);

        let bytes = serde_json::to_vec(&Project::new("zero cardinality", graph)).unwrap();
        let loaded = decode_project(&bytes).unwrap();
        let result = Evaluator::default().evaluate(&loaded.graph, &|| false);
        let flat_tree = tree(&[(&[0], &[])]);
        let flat_counts = tree(&[(&[0], &[0.])]);
        for (id, expected) in [
            (source, source_tree.clone()),
            (graft, source_tree.clone()),
            (flat, flat_tree),
            (restore, source_tree),
            (stats, expected_counts),
            (flat_stats, flat_counts.clone()),
            (port_stats, flat_counts),
        ] {
            assert_eq!(result.outputs[&id], Ok(expected), "node {id}");
        }
    }
}
