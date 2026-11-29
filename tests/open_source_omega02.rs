//! Semantic cluster cache contracts and repeatable scaling measurements.
use nodes::cluster::ClusterDef;
use nodes::engine::{Evaluation, Evaluator};
use nodes::model::{Graph, NodeId, NodeKind, Value};
use std::fs::{self, File, FileTimes};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

fn wrap(graph: Graph, output: NodeId, id: u64) -> ClusterDef {
    ClusterDef {
        id,
        name: format!("part {id}"),
        graph,
        inputs: vec![],
        output,
    }
}

fn instance(graph: &mut Graph, definition: u64) -> NodeId {
    let id = graph.add(NodeKind::Cluster, [0., 0.]).unwrap();
    graph.node_mut(id).unwrap().cluster = Some(definition);
    id
}

fn numeric_cluster() -> (Graph, NodeId) {
    let mut inner = Graph::default();
    let output = inner.add(NodeKind::Number, [0., 0.]).unwrap();
    inner.nodes[0].params.insert("value".into(), 2.);
    let mut graph = Graph::default();
    graph.clusters.push(wrap(inner, output, 1));
    let id = instance(&mut graph, 1);
    graph.validate().unwrap();
    (graph, id)
}

#[test]
fn inner_presentation_edits_preserve_geometry_identity() {
    let mut inner = Graph::default();
    let output = inner.add(NodeKind::Sphere, [0., 0.]).unwrap();
    let mut graph = Graph::default();
    graph.clusters.push(wrap(inner, output, 1));
    let id = instance(&mut graph, 1);
    graph.validate().unwrap();

    let mut evaluator = Evaluator::default();
    let first = evaluator.evaluate(&graph, &|| false);
    let node = &mut graph.clusters[0].graph.nodes[0];
    node.position = [200., 100.];
    node.preview = !node.preview;
    let next = evaluator.evaluate(&graph, &|| false);
    assert_eq!((next.computed, next.cached), (0, 1));
    let Value::Mesh(first) = &first.outputs[&id].as_ref().unwrap().branches[&vec![0]][0] else {
        panic!("expected mesh");
    };
    let Value::Mesh(next) = &next.outputs[&id].as_ref().unwrap().branches[&vec![0]][0] else {
        panic!("expected mesh");
    };
    assert!(Arc::ptr_eq(first, next));
}

#[test]
fn invalid_inner_positions_and_diagnostic_names_are_not_hidden_by_cache() {
    let (mut graph, id) = numeric_cluster();
    let mut evaluator = Evaluator::default();
    assert!(evaluator.evaluate(&graph, &|| false).outputs[&id].is_ok());
    graph.clusters[0].graph.nodes[0].position = [f32::NAN, 0.];
    let bad = evaluator.evaluate(&graph, &|| false);
    assert!(bad.outputs[&id].is_err());
    assert_eq!(bad.computed, 1);
    graph.clusters[0].graph.nodes[0].position = [0., 0.];
    let fixed = evaluator.evaluate(&graph, &|| false);
    assert!(fixed.outputs[&id].is_ok());

    let node = &mut graph.clusters[0].graph.nodes[0];
    node.params.insert("value".into(), f64::NAN);
    node.name = "old diagnostic".into();
    let old = evaluator.evaluate(&graph, &|| false);
    assert!(old.outputs[&id].is_err());
    graph.clusters[0].graph.nodes[0].name = "new diagnostic".into();
    let new = evaluator.evaluate(&graph, &|| false);
    assert_ne!(new.outputs[&id], old.outputs[&id]);
    assert_eq!(
        new.outputs,
        Evaluator::default().evaluate(&graph, &|| false).outputs
    );
}

#[test]
fn signed_zero_cluster_parameters_are_exact() {
    let (mut graph, id) = numeric_cluster();
    let mut evaluator = Evaluator::default();
    for value in [0.0_f64, -0.0] {
        graph.clusters[0].graph.nodes[0]
            .params
            .insert("value".into(), value);
        let result = evaluator.evaluate(&graph, &|| false);
        assert_eq!(result.computed, 1);
        let number = result.outputs[&id].as_ref().unwrap().branches[&vec![0]][0]
            .number()
            .unwrap();
        assert_eq!(number.to_bits(), value.to_bits());
    }
}

struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let count = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nodes-omega02-{}-{count}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("temporary directory: {error}"),
            }
        }
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn same_size_and_timestamp_file_replacement_refreshes_direct_and_nested_imports() {
    let dir = TestDir::new();
    let path = dir.0.join("sample.obj");
    let before = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let after = "v 0 0 0\nv 2 0 0\nv 0 1 0\nf 1 2 3\n";
    assert_eq!(before.len(), after.len());
    fs::write(&path, before).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();

    let mut graph = Graph::default();
    let direct = graph.add(NodeKind::ImportMesh, [0., 0.]).unwrap();
    graph.node_mut(direct).unwrap().script = path.to_str().unwrap().into();
    let mut inner = Graph::default();
    let import = inner.add(NodeKind::ImportMesh, [0., 0.]).unwrap();
    inner.node_mut(import).unwrap().script = path.to_str().unwrap().into();
    graph.clusters.push(wrap(inner, import, 1));
    let mut outer = Graph::default();
    let nested = instance(&mut outer, 1);
    graph.clusters.push(wrap(outer, nested, 2));
    let cluster = instance(&mut graph, 2);
    graph.validate().unwrap();

    let mut evaluator = Evaluator::default();
    let first = evaluator.evaluate(&graph, &|| false);
    assert!(first.outputs.values().all(Result::is_ok));
    fs::write(&path, after).unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    let next = evaluator.evaluate(&graph, &|| false);
    assert_eq!((next.computed, next.cached), (2, 0));
    assert!(next.outputs.values().all(Result::is_ok));
    assert_ne!(first.outputs[&direct], next.outputs[&direct]);
    assert_ne!(first.outputs[&cluster], next.outputs[&cluster]);
    assert_eq!(
        next.outputs,
        Evaluator::default().evaluate(&graph, &|| false).outputs
    );

    fs::remove_file(&path).unwrap();
    let missing = evaluator.evaluate(&graph, &|| false);
    assert!(missing.outputs.values().all(Result::is_err));
    fs::write(&path, before).unwrap();
    let recovered = evaluator.evaluate(&graph, &|| false);
    assert_eq!(recovered.outputs, first.outputs);
}

fn logical_weight(result: &Evaluation) -> usize {
    result
        .outputs
        .values()
        .filter_map(|result| result.as_ref().ok())
        .map(|tree| tree.weight())
        .sum()
}

// Linux RSS is a process-level observation, not an allocator measurement.
// Other platforms still report the portable logical output weight.
fn rss_kib() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find(|line| line.starts_with("VmRSS:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

#[test]
#[ignore = "manual release benchmark; reports timings, not hardware-independent thresholds"]
fn cluster_fanout_scaling() {
    for count in [100_usize, 1_000, 10_000] {
        let (mut graph, _) = numeric_cluster();
        let template = graph.nodes[0].clone();
        graph.nodes = (0..count)
            .map(|index| {
                let mut node = template.clone();
                node.id = index as NodeId;
                node
            })
            .collect();
        graph.next_id = count as NodeId;
        graph.validate().unwrap();

        let rss_before = rss_kib();
        let mut evaluator = Evaluator::default();
        evaluator.set_max_threads(1);
        let start = Instant::now();
        let cold = evaluator.evaluate(&graph, &|| false);
        let cold_ms = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!((cold.computed, cold.cached), (count, 0));
        assert!(cold.outputs.values().all(Result::is_ok));
        let weight = logical_weight(&cold);
        drop(cold);

        let mut warm = Vec::new();
        let mut edit = Vec::new();
        let mut semantic = Vec::new();
        for sample in 0..11 {
            let start = Instant::now();
            let result = evaluator.evaluate(&graph, &|| false);
            warm.push(start.elapsed().as_secs_f64() * 1000.);
            assert_eq!((result.computed, result.cached), (0, count));
            drop(result);

            let start = Instant::now();
            graph.clusters[0].graph.nodes[0].position = [sample as f32, 1.];
            let result = evaluator.evaluate(&graph, &|| false);
            edit.push(start.elapsed().as_secs_f64() * 1000.);
            assert_eq!((result.computed, result.cached), (0, count));
            drop(result);

            graph.clusters[0].graph.nodes[0]
                .params
                .insert("value".into(), 100. + sample as f64);
            let start = Instant::now();
            let result = evaluator.evaluate(&graph, &|| false);
            semantic.push(start.elapsed().as_secs_f64() * 1000.);
            assert_eq!((result.computed, result.cached), (count, 0));
            assert!(result.outputs.values().all(Result::is_ok));
        }
        for samples in [&mut warm, &mut edit, &mut semantic] {
            samples.sort_by(f64::total_cmp);
        }
        println!(
            "cluster_fanout nodes={count} cold_ms={cold_ms:.3} warm_p50_ms={:.3} warm_p95_ms={:.3} edit_p50_ms={:.3} edit_p95_ms={:.3} semantic_p50_ms={:.3} semantic_p95_ms={:.3} logical_weight={weight} rss_before_kib={rss_before:?} rss_after_kib={:?}",
            warm[5],
            warm[10],
            edit[5],
            edit[10],
            semantic[5],
            semantic[10],
            rss_kib()
        );
    }
}
