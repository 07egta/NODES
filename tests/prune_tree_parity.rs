use nodes::data_tree_nodes::run_tree;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn sample() -> Tree {
    Tree {
        branches: [
            (vec![0], vec![]),
            (vec![1, 4], vec![Value::Number(10.)]),
            (vec![2], vec![Value::Number(20.), Value::Number(21.)]),
            (
                vec![7],
                vec![Value::Number(30.), Value::Number(31.), Value::Number(32.)],
            ),
        ]
        .into(),
    }
}

fn prune(tree: Tree, min: f64, max: f64) -> Result<Tree, String> {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::PruneTree, [0., 0.])?;
    run_tree(
        graph.node(id).ok_or("missing Prune Tree")?,
        &[
            tree,
            Tree::single(Value::Number(min)),
            Tree::single(Value::Number(max)),
        ],
        &|| false,
    )
}

#[test]
fn inclusive_limits_preserve_paths_and_item_order() -> Result<(), String> {
    let result = prune(sample(), 1., 2.)?;
    let expected = Tree {
        branches: [
            (vec![1, 4], vec![Value::Number(10.)]),
            (vec![2], vec![Value::Number(20.), Value::Number(21.)]),
        ]
        .into(),
    };
    assert_eq!(result, expected);
    assert_eq!(prune(sample(), 0., 0.)?, sample());
    assert_eq!(prune(sample(), 2., 2.)?.branches.len(), 1);
    assert!(prune(sample(), 4., 0.)?.branches.is_empty());
    Ok(())
}

#[test]
fn malformed_bounds_and_cancellation_are_rejected() -> Result<(), String> {
    for invalid in [-1., 0.5, f64::NAN, f64::INFINITY] {
        assert!(prune(sample(), 0., invalid).is_err());
        assert!(prune(sample(), invalid, 0.).is_err());
    }
    assert!(prune(sample(), 3., 2.).is_err());
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::PruneTree, [0., 0.])?;
    let checks = std::cell::Cell::new(0);
    let result = run_tree(
        graph.node(id).ok_or("missing Prune Tree")?,
        &[
            sample(),
            Tree::single(Value::Number(0.)),
            Tree::single(Value::Number(0.)),
        ],
        &|| {
            checks.set(checks.get() + 1);
            checks.get() > 2
        },
    );
    assert!(result.is_err());
    Ok(())
}

#[test]
fn legacy_two_input_adapter_retains_unbounded_behavior() -> Result<(), String> {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::PruneTree, [0., 0.])?;
    let old = run_tree(
        graph.node(id).ok_or("missing Prune Tree")?,
        &[sample(), Tree::single(Value::Number(2.))],
        &|| false,
    )?;
    assert_eq!(old, prune(sample(), 2., 0.)?);
    assert_eq!(old.item_count(), 5);
    Ok(())
}

#[test]
fn legacy_project_load_and_bound_edit_invalidate_cached_output() -> Result<(), String> {
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0., 0.])?;
    let partition = graph.add(NodeKind::PartitionList, [0., 0.])?;
    let filter = graph.add(NodeKind::PruneTree, [0., 0.])?;
    let series_node = graph.node_mut(series).ok_or("missing series")?;
    series_node.params.insert("start".into(), 0.);
    series_node.params.insert("step".into(), 1.);
    series_node.params.insert("count".into(), 7.);
    graph
        .node_mut(partition)
        .ok_or("missing partition")?
        .params
        .insert("size".into(), 3.);
    let filter_node = graph.node_mut(filter).ok_or("missing filter")?;
    filter_node.params.insert("min".into(), 1.);
    filter_node.params.remove("max");
    graph.connect(series, partition, "tree")?;
    graph.connect(partition, filter, "tree")?;
    let encoded =
        serde_json::to_vec(&Project::new("legacy prune", graph)).map_err(|e| e.to_string())?;
    let mut project = decode_project(&encoded)?;
    let mut evaluator = Evaluator::default();
    let before = evaluator.evaluate(&project.graph, &|| false);
    let original = before.outputs.get(&filter).ok_or("missing result")?;
    assert_eq!(original.as_ref().map(Tree::item_count), Ok(7));
    project
        .graph
        .node_mut(filter)
        .ok_or("missing filter")?
        .params
        .insert("max".into(), 1.);
    let after = evaluator.evaluate(&project.graph, &|| false);
    let selected = after.outputs.get(&filter).ok_or("missing result")?;
    let selected = selected.as_ref().map_err(Clone::clone)?;
    assert_eq!(selected.branches.len(), 1);
    assert_eq!(selected.item_count(), 1);
    assert_eq!(
        selected.branches.values().next(),
        Some(&vec![Value::Number(6.)])
    );
    let encoded = serde_json::to_vec(&project).map_err(|e| e.to_string())?;
    let restored = decode_project(&encoded)?;
    let roundtrip = Evaluator::default().evaluate(&restored.graph, &|| false);
    assert_eq!(roundtrip.outputs.get(&filter), Some(&Ok(selected.clone())));
    Ok(())
}
