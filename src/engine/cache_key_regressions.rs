//! Cache-key qualification, separate from eviction and scheduling tests.
use super::*;
use std::hint::black_box;

fn bake(kind: NodeKind, tree: &Tree) -> (Graph, NodeId) {
    let mut graph = Graph::default();
    let id = graph.add(kind, [0., 0.]).unwrap();
    graph.bake_node(id, tree).unwrap();
    (graph, id)
}

fn rebake(graph: &mut Graph, id: NodeId, tree: &Tree) {
    graph.unbake_node(id).unwrap();
    graph.bake_node(id, tree).unwrap();
}

fn number_bits(tree: &Tree) -> u64 {
    match &tree.branches[&vec![0]][0] {
        Value::Number(value) => value.to_bits(),
        _ => panic!("expected a number"),
    }
}

#[test]
fn fixed_signed_zero_change_invalidates_source_and_consumer() {
    let positive = Tree::single(Value::Number(0.));
    let negative = Tree::single(Value::Number(-0.));
    let (mut graph, id) = bake(NodeKind::Number, &positive);
    let consumer = graph.add(NodeKind::Multiply, [0., 0.]).unwrap();
    graph.connect(id, consumer, "a").unwrap();
    graph
        .node_mut(consumer)
        .unwrap()
        .params
        .insert("b".into(), 1.);
    let mut engine = Evaluator::default();
    let initial = engine.evaluate(&graph, &|| false);
    assert_eq!(number_bits(initial.outputs[&id].as_ref().unwrap()), 0);
    assert_eq!(engine.evaluate(&graph, &|| false).cached, 2);

    // Replace the fixed value without an intermediate evaluation.
    rebake(&mut graph, id, &negative);
    let changed = engine.evaluate(&graph, &|| false);
    let fresh = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!((changed.computed, changed.cached), (2, 0));
    for target in [id, consumer] {
        assert_eq!(
            number_bits(changed.outputs[&target].as_ref().unwrap()),
            (-0.0_f64).to_bits()
        );
        assert_eq!(
            number_bits(changed.outputs[&target].as_ref().unwrap()),
            number_bits(fresh.outputs[&target].as_ref().unwrap())
        );
    }
    assert_eq!(engine.evaluate(&graph, &|| false).cached, 2);
}

fn assert_rebake_miss(kind: NodeKind, before: &Tree, after: &Tree) {
    let (mut graph, id) = bake(kind, before);
    let mut engine = Evaluator::default();
    let first = engine.evaluate(&graph, &|| false);
    assert_eq!(first.outputs[&id].as_ref().unwrap(), before);
    assert_eq!(engine.evaluate(&graph, &|| false).cached, 1);
    rebake(&mut graph, id, after);
    let changed = engine.evaluate(&graph, &|| false);
    assert_eq!((changed.computed, changed.cached), (1, 0));
    assert_eq!(changed.outputs[&id].as_ref().unwrap(), after);
    assert_eq!(
        changed.outputs,
        Evaluator::default().evaluate(&graph, &|| false).outputs
    );
    assert_eq!(engine.evaluate(&graph, &|| false).cached, 1);
}

#[test]
fn equal_weight_fixed_trees_are_not_equal_keys() {
    let before = Tree {
        branches: BTreeMap::from([
            (vec![1, 0], vec![Value::Number(1.), Value::Number(2.)]),
            (vec![2, 0], vec![]),
        ]),
    };
    let mut after = before.clone();
    after
        .branches
        .insert(vec![1, 0], vec![Value::Number(2.), Value::Number(1.)]);
    assert_eq!(before.weight(), after.weight());
    assert_rebake_miss(NodeKind::Number, &before, &after);

    let mut after = before.clone();
    after.branches.remove(&vec![2, 0]);
    after.branches.insert(vec![3, 0], vec![]);
    assert_eq!(before.weight(), after.weight());
    assert_rebake_miss(NodeKind::Number, &before, &after);
}

#[test]
fn equal_size_fixed_mesh_change_is_not_a_cache_hit() {
    let mesh = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        triangles: vec![[0, 1, 2]],
    };
    let mut changed = mesh.clone();
    changed.vertices[1][0] = 2.;
    let before = Tree::single(Value::Mesh(Arc::new(mesh)));
    let after = Tree::single(Value::Mesh(Arc::new(changed)));
    assert_eq!(before.weight(), after.weight());
    assert_rebake_miss(NodeKind::Box, &before, &after);
}

#[test]
fn fixed_json_numbers_and_nested_coordinates_compare_exactly() {
    use serde_json::json;
    assert!(!same_baked_json(&json!(0.0), &json!(-0.0)));
    assert!(!same_baked_json(&json!(0), &json!(0.0)));
    assert!(same_baked_json(
        &json!([1.25, -0.0]),
        &json!([1.25, -0.0])
    ));
    assert!(!same_baked_json(
        &json!({"vertices": [[1.0, 0.0, 2.0]]}),
        &json!({"vertices": [[1.0, -0.0, 2.0]]})
    ));
    assert!(!same_baked_json(&json!({"a": []}), &json!({"b": []})));
}

#[test]
fn connected_key_requires_exact_source_and_revision() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let other = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let target = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    graph.connect(source, target, "a").unwrap();
    let extra = crate::cluster::CacheExtra::Text(String::new());
    let revisions = BTreeMap::from([(source, 7), (other, 7)]);
    let key = Key::new(graph.node(target).unwrap(), &revisions, extra.clone(), None);
    assert!(key.matches(graph.node(target).unwrap(), &revisions, &extra, None));
    let edited = BTreeMap::from([(source, 8), (other, 7)]);
    assert!(!key.matches(graph.node(target).unwrap(), &edited, &extra, None));
    graph
        .node_mut(target)
        .unwrap()
        .inputs
        .insert("a".into(), other);
    assert!(!key.matches(graph.node(target).unwrap(), &revisions, &extra, None));
}

// Reproduce the pinned base's comparison order, not a synthetic hash.
// Only compare matching/mismatching cases for which both implementations agree.
fn legacy_matches(
    key: &Key,
    node: &Node,
    revisions: &BTreeMap<NodeId, u64>,
    extra: &crate::cluster::CacheExtra,
) -> bool {
    key.kind == node.kind
        && key.baked == node.baked
        && &key.extra == extra
        && key.remote == Key::remote_of(None, revisions)
        && key.params.iter().map(|(key, bits)| (key, *bits)).eq(node
            .params
            .iter()
            .map(|(key, value)| (key, value.to_bits())))
        && key
            .inputs
            .iter()
            .map(|(key, id, rev)| (key, *id, *rev))
            .eq(node
                .inputs
                .iter()
                .map(|(key, id)| (key, *id, revisions.get(id).copied().unwrap_or(0))))
}

fn timing_sample(check: impl Fn() -> bool) -> u128 {
    const ITERATIONS: u128 = 64;
    let start = Instant::now();
    for _ in 0..ITERATIONS {
        let _ = black_box(check());
    }
    start.elapsed().as_nanos() / ITERATIONS
}

fn compare(label: &str, key: &Key, node: &Node, expected: bool) {
    let revisions = BTreeMap::new();
    let extra = crate::cluster::CacheExtra::Text(String::new());
    let baseline = || legacy_matches(black_box(key), black_box(node), &revisions, &extra);
    let candidate = || black_box(key).matches(black_box(node), &revisions, &extra, None);
    assert_eq!(baseline(), expected);
    assert_eq!(candidate(), expected);
    // One warmup per implementation; alternate AB/BA to reduce ordering bias.
    timing_sample(baseline);
    timing_sample(candidate);
    let mut base = [0; 5];
    let mut head = [0; 5];
    for i in 0..base.len() {
        if i % 2 == 0 {
            base[i] = timing_sample(baseline);
            head[i] = timing_sample(candidate);
        } else {
            head[i] = timing_sample(candidate);
            base[i] = timing_sample(baseline);
        }
    }
    println!("{label}: raw baseline ns/op {base:?}, candidate ns/op {head:?}");
    base.sort_unstable();
    head.sort_unstable();
    println!(
        "{label}: median baseline={} candidate={} ns/op",
        base[2], head[2]
    );
}

#[test]
#[ignore = "informational timing; run explicitly with --nocapture"]
fn cache_key_workload_measurement() {
    let numbers = Tree {
        branches: BTreeMap::from([(
            vec![0],
            (0..12_000).map(|i| Value::Number(f64::from(i))).collect(),
        )]),
    };
    let branches = Tree {
        branches: (0..512)
            .map(|i| {
                let items = (0..16)
                    .map(|j| Value::Number(f64::from(i * 16 + j)))
                    .collect();
                (vec![i, 0], items)
            })
            .collect(),
    };
    let mesh = Tree::single(Value::Mesh(Arc::new(Mesh {
        vertices: (0..20_000)
            .map(|i| [f64::from(i), f64::from(i % 2), 0.])
            .collect(),
        triangles: vec![[0, 1, 2]],
    })));
    for (label, kind, tree) in [
        ("number_list_12000", NodeKind::Number, numbers),
        ("tree_512x16", NodeKind::Number, branches),
        ("mesh_20000_vertices", NodeKind::Box, mesh),
    ] {
        let (graph, id) = bake(kind, &tree);
        let node = graph.node(id).unwrap();
        let key = Key::new(
            node,
            &BTreeMap::new(),
            crate::cluster::CacheExtra::Text(String::new()),
            None,
        );
        let mut edited = node.clone();
        *edited.params.values_mut().next().unwrap() += 1.;
        compare(&format!("{label}/warm"), &key, node, true);
        compare(&format!("{label}/parameter_miss"), &key, &edited, false);
    }
}
