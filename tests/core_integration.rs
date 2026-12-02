//! Core integration contracts: these tests intentionally use the public model API.
use nodes::cluster::{self, ClusterDef};
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, MAX_NODES, Mesh, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn number(ev: &Evaluation, id: NodeId) -> f64 {
    ev.outputs[&id].as_ref().unwrap().branches[&vec![0]][0]
        .number()
        .unwrap()
}

#[test]
fn indexed_topology_handles_sparse_ids_repeated_parents_and_reordered_storage() {
    let mut graph = Graph::default();
    let a = add(&mut graph, NodeKind::Number);
    let removed = add(&mut graph, NodeKind::Number);
    let b = add(&mut graph, NodeKind::Add);
    let c = add(&mut graph, NodeKind::Add);
    graph.remove(removed);
    graph.connect(a, b, "a").unwrap();
    graph.connect(a, b, "b").unwrap();
    graph.connect(b, c, "a").unwrap();
    graph.connect(a, c, "b").unwrap();
    graph.nodes.reverse();

    assert_eq!(graph.topological_order().unwrap(), vec![a, b, c]);
    let mut evaluator = Evaluator::default();
    let ev = evaluator.evaluate(&graph, &|| false);
    assert_eq!(ev.computed, 3);
    assert_eq!(number(&ev, c), 3.);
    graph.nodes.reverse();
    let ev = evaluator.evaluate(&graph, &|| false);
    assert_eq!((ev.computed, ev.cached), (0, 3));
    assert_eq!(number(&ev, c), 3.);
    let before = graph.clone();
    assert!(graph.connect(c, b, "a").is_err());
    assert_eq!(graph, before);
}

fn sparse_edit_graph(count: usize) -> (Graph, NodeId, NodeId) {
    assert!(count >= 2);
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Number);
    let child = add(&mut graph, NodeKind::Add);
    graph.connect(source, child, "a").unwrap();
    for _ in 2..count {
        add(&mut graph, NodeKind::Number);
    }
    (graph, source, child)
}

#[test]
fn sparse_slider_edit_does_not_recompute_unrelated_nodes_at_supported_scales() {
    for count in [100, 1_000, MAX_NODES] {
        let (mut graph, source, child) = sparse_edit_graph(count);
        let mut evaluator = Evaluator::default();
        let cold = evaluator.evaluate(&graph, &|| false);
        assert_eq!((cold.computed, cold.cached), (count, 0));
        assert_eq!(number(&cold, child), 11.);
        assert!(cold.outputs.values().all(Result::is_ok));
        let warm = evaluator.evaluate(&graph, &|| false);
        assert_eq!((warm.computed, warm.cached), (0, count));
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 7.);
        let edited = evaluator.evaluate(&graph, &|| false);
        assert_eq!((edited.computed, edited.cached), (2, count - 2));
        assert_eq!(number(&edited, child), 17.);
    }
}

#[test]
fn graphs_above_the_resource_limit_are_rejected() {
    let mut graph = Graph::default();
    let id = add(&mut graph, NodeKind::Number);
    let prototype = graph.node(id).unwrap().clone();
    graph.nodes = (0..(MAX_NODES + 1) as u64)
        .map(|id| {
            let mut node = prototype.clone();
            node.id = id;
            node
        })
        .collect();
    graph.next_id = (MAX_NODES + 1) as u64;
    assert!(
        graph
            .topological_order()
            .unwrap_err()
            .contains(&MAX_NODES.to_string())
    );
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(ev.computed, 0);
    assert!(ev.outputs.values().all(Result::is_err));
}

fn nested_cluster(inner: Graph, output: NodeId) -> (Graph, NodeId) {
    let mut outer = Graph::default();
    outer.clusters.push(ClusterDef {
        id: 1,
        name: "Inner".into(),
        graph: inner,
        inputs: vec![],
        output,
    });

    let mut middle = Graph::default();
    let inner_instance = add(&mut middle, NodeKind::Cluster);
    middle.node_mut(inner_instance).unwrap().cluster = Some(1);
    outer.clusters.push(ClusterDef {
        id: 2,
        name: "Middle".into(),
        graph: middle,
        inputs: vec![],
        output: inner_instance,
    });

    let instance = cluster::instantiate(&mut outer, 2, [0., 0.]).unwrap();
    outer.validate().unwrap();
    (outer, instance)
}

#[test]
fn disabled_nodes_inside_nested_clusters_match_top_level_semantics() {
    let mut inner = Graph::default();
    let output = add(&mut inner, NodeKind::Number);
    inner.node_mut(output).unwrap().off = true;
    let (mut graph, instance) = nested_cluster(inner, output);
    let mut evaluator = Evaluator::default();
    let disabled = evaluator.evaluate(&graph, &|| false);
    assert_eq!(disabled.outputs[&instance], Ok(Tree::default()));

    graph.clusters[0].graph.node_mut(output).unwrap().off = false;
    let enabled = evaluator.evaluate(&graph, &|| false);
    assert_eq!((enabled.computed, enabled.cached), (1, 0));
    assert_eq!(number(&enabled, instance), 1.);
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn nested_import_recomputes_when_missing_file_appears_and_is_removed() {
    let directory =
        TempDir(std::env::temp_dir().join(format!("morphlet-core-import-{}", std::process::id())));
    fs::create_dir(&directory.0).unwrap();
    let path = directory.0.join("mesh.obj");

    let mut inner = Graph::default();
    let output = add(&mut inner, NodeKind::ImportMesh);
    inner.node_mut(output).unwrap().script = path.to_str().unwrap().into();
    let (graph, instance) = nested_cluster(inner, output);
    let mut evaluator = Evaluator::default();
    assert!(evaluator.evaluate(&graph, &|| false).outputs[&instance].is_err());
    // Failures that depend on an external file are not cached (Ω02).
    let warm = evaluator.evaluate(&graph, &|| false);
    assert_eq!((warm.computed, warm.cached), (1, 0));

    fs::write(&path, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    let loaded = evaluator.evaluate(&graph, &|| false);
    assert_eq!((loaded.computed, loaded.cached), (1, 0));
    assert!(matches!(
        loaded.outputs[&instance].as_ref().unwrap().branches[&vec![0]].first(),
        Some(Value::Mesh(_))
    ));

    fs::remove_file(&path).unwrap();
    let missing = evaluator.evaluate(&graph, &|| false);
    assert_eq!((missing.computed, missing.cached), (1, 0));
    assert!(missing.outputs[&instance].is_err());
}

#[test]
fn registered_node_contracts_have_unique_serialized_ids_and_input_keys() {
    let mut ids = BTreeSet::new();
    for kind in NodeKind::all().iter().copied().chain([NodeKind::Cluster]) {
        let id = serde_json::to_string(&kind).unwrap();
        assert!(ids.insert(id.clone()), "duplicate node id: {id}");
        assert_eq!(serde_json::from_str::<NodeKind>(&id).unwrap(), kind);
        let spec = kind.spec();
        assert!(!spec.label.is_empty(), "{id}");
        assert!(!spec.category.is_empty(), "{id}");
        assert!(!spec.description.is_empty(), "{id}");
        assert!(!spec.keywords.is_empty(), "{id}");
        let mut keys = BTreeSet::new();
        for input in spec.inputs {
            assert!(!input.key.is_empty(), "{id}");
            assert!(!input.label.is_empty(), "{id}");
            assert!(keys.insert(input.key), "{id}: {}", input.key);
            if let Some(default) = input.default {
                assert!(default.is_finite() && input.min.is_finite() && input.max.is_finite());
                assert!((input.min..=input.max).contains(&default), "{id}");
                assert!(input.step.is_finite() && input.step > 0., "{id}");
                if input.integer {
                    assert_eq!(default.fract(), 0., "{id}");
                }
            }
        }
    }
}

/// Run manually on the same machine before and after changes. Construction is excluded.
/// No hardware-dependent time threshold is used in CI.
#[test]
#[ignore = "manual release-mode performance measurement"]
fn benchmark_sparse_slider_edit() {
    println!("nodes,cold_ms,warm_ms,edit_ms,computed,cached");
    for count in [100, 1_000, MAX_NODES] {
        let (mut graph, source, _) = sparse_edit_graph(count);
        for iteration in 0..5 {
            let mut evaluator = Evaluator::default();
            let start = Instant::now();
            let cold = evaluator.evaluate(&graph, &|| false);
            let cold_ms = start.elapsed().as_secs_f64() * 1_000.;
            assert_eq!(cold.computed, count);
            drop(cold);
            let start = Instant::now();
            let warm = evaluator.evaluate(&graph, &|| false);
            let warm_ms = start.elapsed().as_secs_f64() * 1_000.;
            assert_eq!(warm.cached, count);
            drop(warm);
            graph
                .node_mut(source)
                .unwrap()
                .params
                .insert("value".into(), 2. + iteration as f64);
            let start = Instant::now();
            let edited = evaluator.evaluate(&graph, &|| false);
            let edit_ms = start.elapsed().as_secs_f64() * 1_000.;
            assert_eq!((edited.computed, edited.cached), (2, count - 2));
            println!(
                "{count},{cold_ms:.3},{warm_ms:.3},{edit_ms:.3},{},{}",
                edited.computed, edited.cached
            );
        }
    }
}

#[test]
fn shared_definition_edits_recompute_only_dependent_instances() {
    let mut inner = Graph::default();
    let output = add(&mut inner, NodeKind::Number);
    let (mut graph, instance) = nested_cluster(inner, output);
    let independent = add(&mut graph, NodeKind::Number);
    let second = cluster::instantiate(&mut graph, 2, [0., 0.]).unwrap();
    let third = cluster::instantiate(&mut graph, 1, [0., 0.]).unwrap();
    let mut evaluator = Evaluator::default();
    assert_eq!(evaluator.evaluate(&graph, &|| false).computed, 4);
    assert_eq!(evaluator.evaluate(&graph, &|| false).cached, 4);
    graph.clusters[0]
        .graph
        .node_mut(output)
        .unwrap()
        .params
        .insert("value".into(), 9.);
    let changed = evaluator.evaluate(&graph, &|| false);
    assert_eq!((changed.computed, changed.cached), (3, 1));
    for id in [instance, second, third] {
        assert_eq!(number(&changed, id), 9.);
    }
    assert_eq!(number(&changed, independent), 1.);
    // A new work may reuse every definition ID. Compare the actual content.
    let mut next = graph.clone();
    next.clusters[0]
        .graph
        .node_mut(output)
        .unwrap()
        .params
        .insert("value".into(), 3.);
    assert_eq!(number(&evaluator.evaluate(&next, &|| false), instance), 3.);
}

#[test]
fn overdeep_definition_graph_is_rejected_before_exponential_expansion() {
    let mut graph = Graph::default();
    for id in 1..=12u64 {
        let mut inner = Graph::default();
        let mut output = add(&mut inner, NodeKind::Number);
        if id < 12 {
            for _ in 0..16 {
                output = add(&mut inner, NodeKind::Cluster);
                inner.node_mut(output).unwrap().cluster = Some(id + 1);
            }
        }
        graph.clusters.push(ClusterDef {
            id,
            name: format!("definition {id}"),
            graph: inner,
            inputs: vec![],
            output,
        });
    }
    assert!(graph.validate().unwrap_err().contains("深すぎ"));
    let mut stack = Vec::new();
    assert!(cluster::def_depth(&graph.clusters, 1, &mut stack).is_err());
    assert!(
        stack.is_empty(),
        "failed depth checks must unwind their stack"
    );
}

#[test]
fn cluster_id_exhaustion_is_an_error_and_preserves_the_target() {
    let mut inner = Graph::default();
    let output = add(&mut inner, NodeKind::Number);
    let (source, _) = nested_cluster(inner.clone(), output);
    let bytes = cluster::export_part(&source, 2).unwrap();
    let mut target = Graph::default();
    target.clusters.push(ClusterDef {
        id: u64::MAX - 1,
        name: "existing".into(),
        graph: inner,
        inputs: vec![],
        output,
    });
    target.validate().unwrap();
    let before = target.clone();
    assert!(cluster::import_part(&mut target, bytes.as_bytes()).is_err());
    assert_eq!(target, before);
    target.clusters[0].id = u64::MAX;
    let standalone = add(&mut target, NodeKind::Number);
    let before = target.clone();
    assert!(cluster::group_nodes(&mut target, &[standalone], "new").is_err());
    assert_eq!(target, before);
}

#[test]
fn part_save_replaces_only_with_complete_valid_data() {
    let directory =
        TempDir(std::env::temp_dir().join(format!("morphlet-core-part-{}", std::process::id())));
    fs::create_dir(&directory.0).unwrap();
    let path = directory.0.join("part.morphpart");
    let mut inner = Graph::default();
    let output = add(&mut inner, NodeKind::Number);
    let (mut graph, _) = nested_cluster(inner, output);
    cluster::save_part(&path, &graph, 2).unwrap();
    let previous = fs::read(&path).unwrap();
    graph.clusters[0].output = 999;
    assert!(cluster::save_part(&path, &graph, 2).is_err());
    assert_eq!(fs::read(&path).unwrap(), previous);
    graph.clusters[0].output = output;
    graph.clusters[0].name = "updated".into();
    cluster::save_part(&path, &graph, 2).unwrap();
    let updated = fs::read(&path).unwrap();
    assert_ne!(updated, previous);
    assert!(cluster::parse_part(&updated).is_ok());
    assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
}

#[test]
fn unknown_project_content_is_rejected_without_rewriting_the_original() {
    use nodes::persistence::{self, Project};
    let dir =
        TempDir(std::env::temp_dir().join(format!("morphlet-core-unknown-{}", std::process::id())));
    fs::create_dir(&dir.0).unwrap();
    let path = dir.0.join("future.morph");
    let mut graph = Graph::default();
    add(&mut graph, NodeKind::Number);
    let project = Project::new("original", graph);
    let mut json = serde_json::to_value(&project).unwrap();
    json["future_metadata"] = serde_json::json!({"important": true});
    let original = serde_json::to_vec(&json).unwrap();
    fs::write(&path, &original).unwrap();
    assert!(persistence::load(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
    json["schema_version"] = 42.into();
    let future = serde_json::to_vec(&json).unwrap();
    assert!(
        persistence::decode_project(&future)
            .unwrap_err()
            .contains("v42")
    );
    let mut unknown = serde_json::to_value(&project).unwrap();
    unknown["graph"]["nodes"][0]["kind"] = "future_geometry".into();
    let unknown_bytes = serde_json::to_vec(&unknown).unwrap();
    fs::write(&path, &unknown_bytes).unwrap();
    assert!(persistence::load(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), unknown_bytes);
}

#[test]
fn oversized_streaming_save_preserves_the_previous_project_and_removes_temp() {
    use nodes::persistence::{self, Project};
    let dir = TempDir(
        std::env::temp_dir().join(format!("morphlet-core-save-limit-{}", std::process::id())),
    );
    fs::create_dir(&dir.0).unwrap();
    let path = dir.0.join("work.morph");
    let small = Project::new("small", Graph::default());
    persistence::save(&path, &small).unwrap();
    let previous = fs::read(&path).unwrap();

    let mut large = Graph::default();
    // The graph is individually valid, but its total JSON exceeds the 8 MiB file cap.
    for _ in 0..1_100 {
        let id = add(&mut large, NodeKind::Script);
        large.node_mut(id).unwrap().script = "x".repeat(nodes::script::MAX_SCRIPT_BYTES);
    }
    let oversized = Project::new("large", large);
    oversized.validate().unwrap();
    let error = persistence::save(&path, &oversized).unwrap_err();
    assert!(error.contains("8 MB"), "{error}");
    assert_eq!(fs::read(&path).unwrap(), previous);
    assert_eq!(persistence::load(&path).unwrap(), small);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn all_checked_in_project_examples_round_trip_without_schema_changes() {
    use nodes::persistence;
    let dir = TempDir(
        std::env::temp_dir().join(format!("morphlet-core-roundtrip-{}", std::process::id())),
    );
    fs::create_dir(&dir.0).unwrap();
    let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut count = 0;
    for entry in fs::read_dir(examples).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|x| x.to_str()) != Some("morph") {
            continue;
        }
        let before = fs::read(&path).unwrap();
        let project = persistence::decode_project(&before).unwrap();
        let destination = dir.0.join(path.file_name().unwrap());
        persistence::save(&destination, &project).unwrap();
        assert_eq!(persistence::load(&destination).unwrap(), project);
        assert_eq!(fs::read(&path).unwrap(), before);
        count += 1;
    }
    assert!(count >= 10);
}

#[test]
fn graph_storage_order_does_not_change_sibling_evaluation_order() {
    let mut graph = Graph::default();
    let root = add(&mut graph, NodeKind::Number);
    let children: Vec<_> = (0..12).map(|_| add(&mut graph, NodeKind::Add)).collect();
    for id in &children {
        graph.connect(root, *id, "a").unwrap();
    }
    let mut expected = vec![root];
    expected.extend(children);
    assert_eq!(graph.topological_order().unwrap(), expected);
    graph.nodes.reverse();
    assert_eq!(graph.topological_order().unwrap(), expected);
}

#[test]
fn cache_preserves_the_sign_of_zero_and_invalidates_after_node_removal() {
    let mut graph = Graph::default();
    let id = add(&mut graph, NodeKind::Number);
    let unrelated = add(&mut graph, NodeKind::Number);
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), 0.);
    let mut evaluator = Evaluator::default();
    let first = evaluator.evaluate(&graph, &|| false);
    assert_eq!(number(&first, id).to_bits(), 0f64.to_bits());
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), -0.);
    let changed = evaluator.evaluate(&graph, &|| false);
    assert_eq!((changed.computed, changed.cached), (1, 1));
    assert_eq!(number(&changed, id).to_bits(), (-0f64).to_bits());

    let old_node = graph.node(unrelated).unwrap().clone();
    graph.remove(unrelated);
    assert_eq!(evaluator.evaluate(&graph, &|| false).outputs.len(), 1);
    graph.nodes.push(old_node);
    let restored = evaluator.evaluate(&graph, &|| false);
    assert_eq!((restored.computed, restored.cached), (1, 1));
}

#[test]
fn fixed_value_round_trips_and_keeps_working_after_upstream_is_cut() {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Number);
    let sum = add(&mut graph, NodeKind::Add);
    graph.connect(source, sum, "a").unwrap();
    let mut evaluator = Evaluator::default();
    let ev = evaluator.evaluate(&graph, &|| false);
    assert_eq!(number(&ev, sum), 11.);
    let tree = ev.outputs[&sum].as_ref().unwrap().clone();
    graph.bake_node(sum, &tree).unwrap();
    assert!(graph.node(sum).unwrap().inputs.is_empty());
    // Connecting into a fixed node is refused; the graph is unchanged.
    let before = graph.clone();
    assert!(graph.connect(source, sum, "b").is_err());
    assert_eq!(graph, before);

    // Save and load through the public project format.
    let bytes = serde_json::to_vec(&Project::new("bake", graph.clone())).unwrap();
    let loaded = persistence::decode_project(&bytes).unwrap();
    assert_eq!(loaded.graph, graph);

    // Changing or removing the upstream does not change the fixed output.
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 100.);
    let ev = evaluator.evaluate(&graph, &|| false);
    assert_eq!(number(&ev, sum), 11.);
    graph.remove(source);
    let ev = evaluator.evaluate(&graph, &|| false);
    assert_eq!(number(&ev, sum), 11.);
}

#[test]
fn unfixing_restores_the_cut_wire() {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Number);
    let sum = add(&mut graph, NodeKind::Add);
    graph.connect(source, sum, "a").unwrap();
    let mut evaluator = Evaluator::default();
    let ev = evaluator.evaluate(&graph, &|| false);
    let tree = ev.outputs[&sum].as_ref().unwrap().clone();
    graph.bake_node(sum, &tree).unwrap();
    assert!(graph.bake_node(sum, &tree).is_err());
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 100.);
    let ev = evaluator.evaluate(&graph, &|| false);
    assert_eq!(number(&ev, sum), 11.);
    graph.unbake_node(sum).unwrap();
    assert!(graph.node(sum).unwrap().baked.is_none());
    let ev = evaluator.evaluate(&graph, &|| false);
    assert_eq!(number(&ev, sum), 110.);
    assert!(graph.unbake_node(sum).is_err());
}

#[test]
fn fixing_refuses_values_over_one_megabyte_and_leaves_the_graph_unchanged() {
    let mut graph = Graph::default();
    let node = add(&mut graph, NodeKind::Number);
    let vertices = (0..100_000)
        .map(|i| {
            let t = f64::from(i);
            [
                t * 0.123_456_789_123,
                t * 0.987_654_321_987,
                t * 0.555_555_555_555,
            ]
        })
        .collect();
    let tree = Tree::single(Value::Mesh(Arc::new(Mesh {
        vertices,
        triangles: Vec::new(),
    })));
    let before = graph.clone();
    let error = graph.bake_node(node, &tree).unwrap_err();
    assert!(error.contains("1 MB"));
    assert_eq!(graph, before);
}

#[test]
fn graphs_without_fixed_nodes_are_written_without_the_new_field() {
    let mut graph = Graph::default();
    add(&mut graph, NodeKind::Number);
    let json = serde_json::to_string(&graph).unwrap();
    assert!(!json.contains("baked"));
}

fn remote_pair(value: f64) -> (Graph, NodeId, NodeId, NodeId) {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Number);
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), value);
    let send = add(&mut graph, NodeKind::RemoteSend);
    graph.node_mut(send).unwrap().script = "x".into();
    graph.connect(source, send, "value").unwrap();
    let receive = add(&mut graph, NodeKind::RemoteReceive);
    graph.node_mut(receive).unwrap().script = "x".into();
    (graph, source, send, receive)
}

#[test]
fn remote_receiver_reads_its_sender_without_a_wire_and_runs_after_the_sender_input() {
    let (mut graph, source, _send, receive) = remote_pair(5.);
    graph.nodes.reverse();
    let order = graph.topological_order().unwrap();
    let at = |id| order.iter().position(|&n| n == id).unwrap();
    assert!(at(source) < at(receive));
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(number(&ev, receive), 5.);
}

#[test]
fn remote_cache_follows_the_sender_value_and_the_names() {
    let (mut graph, source, send, receive) = remote_pair(5.);
    let mut evaluator = Evaluator::default();
    assert_eq!(number(&evaluator.evaluate(&graph, &|| false), receive), 5.);
    let again = evaluator.evaluate(&graph, &|| false);
    assert_eq!((again.computed, again.cached), (0, 3));
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 9.);
    let ev = evaluator.evaluate(&graph, &|| false);
    assert_eq!(number(&ev, receive), 9.);
    graph.node_mut(send).unwrap().script = "y".into();
    let ev = evaluator.evaluate(&graph, &|| false);
    assert!(ev.outputs[&receive].is_err());
}

#[test]
fn remote_names_need_exactly_one_sender_and_cycles_are_refused() {
    let (mut graph, source, send, receive) = remote_pair(1.);
    graph.node_mut(send).unwrap().script = "other".into();
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    let err = ev.outputs[&receive].as_ref().unwrap_err();
    assert!(
        err.contains("送信名「x」の無線送信ノードがありません"),
        "{err}"
    );

    graph.node_mut(send).unwrap().script = "x".into();
    let dup = add(&mut graph, NodeKind::RemoteSend);
    graph.node_mut(dup).unwrap().script = "x".into();
    graph.connect(source, dup, "value").unwrap();
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    assert!(
        ev.outputs[&receive]
            .as_ref()
            .unwrap_err()
            .contains("2個あります")
    );
    assert!(
        ev.outputs[&send]
            .as_ref()
            .unwrap_err()
            .contains("2個あります")
    );
    graph.remove(dup);

    // Receiver -> Add -> sender input: the hidden edge closes a loop.
    let add_node = add(&mut graph, NodeKind::Add);
    graph.connect(receive, add_node, "a").unwrap();
    graph
        .node_mut(send)
        .unwrap()
        .inputs
        .insert("value".into(), add_node);
    assert!(graph.topological_order().is_err());
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    assert!(ev.outputs.values().all(Result::is_err));
}

#[test]
fn a_disabled_sender_gives_its_receivers_an_empty_value() {
    let (mut graph, _source, send, receive) = remote_pair(3.);
    graph.node_mut(send).unwrap().off = true;
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    assert!(ev.outputs[&receive].as_ref().unwrap().branches.is_empty());
}

fn remote_bake_pair() -> (Graph, NodeId, NodeId, NodeId) {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    graph
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), 5.);
    let send = graph.add(NodeKind::RemoteSend, [0.; 2]).unwrap();
    let recv = graph.add(NodeKind::RemoteReceive, [0.; 2]).unwrap();
    for node in [send, recv] {
        graph.node_mut(node).unwrap().script = "slot-a".into();
    }
    graph.connect(number, send, "value").unwrap();
    let baseline = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(baseline.outputs[&recv], Ok(remote_scalar(5.)));
    (graph, number, send, recv)
}

fn remote_scalar(n: f64) -> Tree {
    Tree::single(Value::Number(n))
}

fn remote_reload(graph: Graph) -> Graph {
    let bytes = serde_json::to_vec(&Project::new("Remote Bake repro", graph)).unwrap();
    persistence::decode_project(&bytes).unwrap().graph
}

#[test]
fn baked_receive_uses_frozen_value_after_save_reload_and_then_resumes() {
    let (mut graph, source, _send, recv) = remote_bake_pair();
    let mut evaluator = Evaluator::default();
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(remote_scalar(5.))
    );

    graph.bake_node(recv, &remote_scalar(41.)).unwrap();
    let mut graph = remote_reload(graph);
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 7.);
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(remote_scalar(41.))
    );

    graph.unbake_node(recv).unwrap();
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(remote_scalar(7.))
    );
}

#[test]
fn baked_send_publishes_stored_tree_until_unfixed_with_no_stale_cache() {
    let (mut graph, source, send, recv) = remote_bake_pair();
    let mut evaluator = Evaluator::default();
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(remote_scalar(5.))
    );
    let frozen = Tree {
        branches: [
            (vec![2, 4], vec![Value::Number(19.), Value::Number(-0.)]),
            (vec![8], vec![]),
        ]
        .into(),
    };
    graph.bake_node(send, &frozen).unwrap();
    graph = remote_reload(graph);
    assert!(!graph.node(send).unwrap().inputs.contains_key("value"));

    let fixed = evaluator.evaluate(&graph, &|| false);
    for id in [send, recv] {
        assert_eq!(fixed.outputs[&id], Ok(frozen.clone()));
        let values = &fixed.outputs[&id].as_ref().unwrap().branches[&vec![2, 4]];
        assert!(values[1].number().unwrap().is_sign_negative());
    }
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 9.);
    let edited = evaluator.evaluate(&graph, &|| false);
    assert!(edited.node_timings[&recv].cached);
    assert_eq!(edited.outputs[&recv], Ok(frozen));

    graph.unbake_node(send).unwrap();
    let live = evaluator.evaluate(&graph, &|| false);
    for id in [send, recv] {
        assert_eq!(live.outputs[&id], Ok(remote_scalar(9.)));
    }
    assert!(!live.node_timings[&recv].cached);
}

#[test]
fn fixed_receiver_breaks_hidden_cycle_but_unbake_rolls_back_real_cycle() {
    let (mut graph, _source, send, recv) = remote_bake_pair();
    assert!(graph.connect(recv, send, "value").is_err());

    graph.bake_node(recv, &remote_scalar(41.)).unwrap();
    graph.connect(recv, send, "value").unwrap();
    let mut graph = remote_reload(graph);
    assert_eq!(
        Evaluator::default().evaluate(&graph, &|| false).outputs[&send],
        Ok(remote_scalar(41.))
    );

    let snapshot = graph.clone();
    assert!(graph.unbake_node(recv).is_err());
    assert_eq!(graph, snapshot);
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for id in [send, recv] {
        assert_eq!(result.outputs[&id], Ok(remote_scalar(41.)));
    }
}

#[test]
fn disabling_and_reenabling_a_fixed_sender_invalidates_receiver_cache() {
    let (mut graph, _source, send, recv) = remote_bake_pair();
    graph.bake_node(send, &remote_scalar(19.)).unwrap();
    let mut evaluator = Evaluator::default();
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(remote_scalar(19.))
    );

    graph.node_mut(send).unwrap().off = true;
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(Tree::default())
    );
    graph.node_mut(send).unwrap().off = false;
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&recv],
        Ok(remote_scalar(19.))
    );
}

// 「値として固定」の厳密形状（#403）。固定 → 保存 → 読み込み後も形状が一致することを確かめる。

fn evaluated_tree(graph: &Graph, id: NodeId) -> Tree {
    let mut evaluator = Evaluator::default();
    evaluator.evaluate(graph, &|| false).outputs[&id]
        .as_ref()
        .unwrap()
        .clone()
}

fn reloaded_graph(graph: &Graph) -> Graph {
    let bytes = serde_json::to_vec(&Project::new("bake", graph.clone())).unwrap();
    persistence::decode_project(&bytes).unwrap().graph
}

fn fixed_output(graph: &Graph, id: NodeId) -> Value {
    evaluated_tree(graph, id).branches[&vec![0]][0].clone()
}

#[test]
fn fixed_brep_round_trips_with_the_same_closed_shell_and_volume() {
    let mut graph = Graph::default();
    let b = add(&mut graph, NodeKind::ExactBox);
    for (key, value) in [("width", 20.), ("depth", 10.), ("height", 5.)] {
        graph.node_mut(b).unwrap().params.insert(key.into(), value);
    }
    let before = match fixed_output(&graph, b) {
        Value::Brep(v) => v,
        other => panic!("expected B-rep, got {other:?}"),
    };
    // Analytic volume of a 20 x 10 x 5 box.
    assert!((before.volume().unwrap() - 1000.).abs() < 1e-6);

    let tree = evaluated_tree(&graph, b);
    graph.bake_node(b, &tree).unwrap();
    let loaded = reloaded_graph(&graph);
    let after = match fixed_output(&loaded, b) {
        Value::Brep(v) => v,
        other => panic!("expected B-rep, got {other:?}"),
    };
    // A box has F = 6 and E = 12 (with V = 8, V - E + F = 2); the restored shell must match.
    assert!(after.is_closed() && after.mesh_is_watertight());
    assert_eq!(after.face_count(), 6);
    assert_eq!(after.edge_count(), 12);
    assert!((after.volume().unwrap() - 1000.).abs() < 1e-6);
}

#[test]
fn fixed_nurbs_curve_keeps_its_control_net_weights_knots_and_interval() {
    let mut graph = Graph::default();
    let c = add(&mut graph, NodeKind::Circle);
    let before = match fixed_output(&graph, c) {
        Value::Curve(v) => v,
        other => panic!("expected curve, got {other:?}"),
    };
    let tree = evaluated_tree(&graph, c);
    graph.bake_node(c, &tree).unwrap();
    let loaded = reloaded_graph(&graph);
    let after = match fixed_output(&loaded, c) {
        Value::Curve(v) => v,
        other => panic!("expected curve, got {other:?}"),
    };
    assert_eq!(after.closed, before.closed);
    assert_eq!(after.points, before.points);
    let (g0, g1) = (
        before.geometry.as_ref().unwrap(),
        after.geometry.as_ref().unwrap(),
    );
    assert_eq!(g0.domain(), g1.domain());
    let (n0, n1) = (g0.as_nurbs().unwrap(), g1.as_nurbs().unwrap());
    assert_eq!(n0.control_points(), n1.control_points());
    assert_eq!(n0.weights(), n1.weights());
    assert_eq!(n0.knots(), n1.knots());
    assert_eq!(n0.degree(), n1.degree());
}

#[test]
fn fixed_analytic_surface_keeps_its_exact_parameters() {
    let mut graph = Graph::default();
    let s = add(&mut graph, NodeKind::SphereSurface);
    let before = match fixed_output(&graph, s) {
        Value::Surface(v) => v,
        other => panic!("expected surface, got {other:?}"),
    };
    let tree = evaluated_tree(&graph, s);
    graph.bake_node(s, &tree).unwrap();
    let loaded = reloaded_graph(&graph);
    let after = match fixed_output(&loaded, s) {
        Value::Surface(v) => v,
        other => panic!("expected surface, got {other:?}"),
    };
    assert_eq!(
        after.geometry().exact_form().unwrap(),
        before.geometry().exact_form().unwrap()
    );
}

#[test]
fn fixed_subd_box_cage_keeps_points_faces_and_creases() {
    let mut graph = Graph::default();
    let c = add(&mut graph, NodeKind::SubdBoxCage);
    let before = match fixed_output(&graph, c) {
        Value::Cage(v) => v,
        other => panic!("expected cage, got {other:?}"),
    };
    let tree = evaluated_tree(&graph, c);
    graph.bake_node(c, &tree).unwrap();
    let loaded = reloaded_graph(&graph);
    let after = match fixed_output(&loaded, c) {
        Value::Cage(v) => v,
        other => panic!("expected cage, got {other:?}"),
    };
    assert_eq!(after.vertices(), before.vertices());
    assert_eq!(after.faces(), before.faces());
    assert_eq!(after.creases(), before.creases());
    assert_eq!(after.semi_sharp_edges(), before.semi_sharp_edges());
}

#[test]
fn helix_and_grid_cages_are_refused_in_japanese_and_leave_the_graph_unchanged() {
    let mut graph = Graph::default();
    let helix = add(&mut graph, NodeKind::Helix);
    let tree = evaluated_tree(&graph, helix);
    let before = graph.clone();
    let error = graph.bake_node(helix, &tree).unwrap_err();
    assert!(error.contains("らせん"));
    assert_eq!(graph, before);

    let cage = add(&mut graph, NodeKind::SubdCylinderCage);
    let tree = evaluated_tree(&graph, cage);
    let before = graph.clone();
    let error = graph.bake_node(cage, &tree).unwrap_err();
    assert!(error.contains("格子"));
    assert_eq!(graph, before);
}
