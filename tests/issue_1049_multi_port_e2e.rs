//! Issue #1049: cross-boundary checks using the current tagged adapter and real CLI.
//! Do not count these as native canvas, native fan-in or MCP coverage.
use nodes::cluster;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef, Wire,
    X_PORT, Y_PORT, Z_PORT,
};
use nodes::persistence::{self, Project};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Deserialize)]
struct Oracle {
    points: Vec<[f64; 3]>,
    pattern: Vec<f64>,
    expected: Expected,
}

#[derive(Deserialize)]
struct Expected {
    x: Vec<f64>,
    y: Vec<f64>,
    z: Vec<f64>,
    a: Vec<f64>,
    b: Vec<f64>,
    b_divided: Vec<f64>,
}

fn oracle() -> Oracle {
    serde_json::from_str(include_str!("fixtures/multi-port-e2e/oracle.json")).unwrap()
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn tree(values: impl IntoIterator<Item = Value>) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![0], values.into_iter().collect())]),
    }
}

fn assert_numbers(result: &PortEvaluation, port: PortRef, expected: &[f64]) {
    let actual = result.outputs[&port].as_ref().unwrap();
    assert_eq!(
        actual.branches,
        tree(expected.iter().copied().map(Value::Number)).branches,
        "{port:?}"
    );
}

#[test]
fn xyz_to_dispatch_error_repair_and_snapshot_replay() {
    let fixture = oracle();
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0., 100.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [200., 0.]).unwrap();
    let a_sink = graph.add(NodeKind::Reroute, [400., 0.]).unwrap();
    let b_sink = graph.add(NodeKind::Divide, [400., 100.]).unwrap();
    let y_sink = graph.add(NodeKind::Reroute, [400., 200.]).unwrap();
    let z_sink = graph.add(NodeKind::Reroute, [400., 300.]).unwrap();
    graph
        .bake_node(point, &tree(fixture.points.into_iter().map(Value::Point)))
        .unwrap();
    graph
        .bake_node(
            pattern,
            &tree(fixture.pattern.into_iter().map(Value::Number)),
        )
        .unwrap();
    graph
        .node_mut(b_sink)
        .unwrap()
        .params
        .insert("b".into(), 2.);

    let [x, y, z] = [X_PORT, Y_PORT, Z_PORT].map(|p| endpoint(point, p));
    let [a, b] = [DISPATCH_A_PORT, DISPATCH_B_PORT].map(|p| endpoint(dispatch, p));
    let mut doc = PortProject::from_legacy(Project::new("XYZ Dispatch E2E", graph)).unwrap();
    for (source, target, input) in [
        (x, dispatch, "list"),
        (PortRef::primary(pattern), dispatch, "pattern"),
        (a, a_sink, "value"),
        (b, b_sink, "a"),
        (y, y_sink, "value"),
        (z, z_sink, "value"),
    ] {
        doc.connect(source, target, input).unwrap();
    }
    let healthy = doc.encode().unwrap();
    let mut evaluator = PortEvaluator::default();
    let expected = fixture.expected;
    let verify = |result: &PortEvaluation, broken: bool| {
        assert!(!result.cancelled);
        for (port, values) in [
            (x, &expected.x),
            (y, &expected.y),
            (z, &expected.z),
            (a, &expected.a),
            (b, &expected.b),
            (PortRef::primary(a_sink), &expected.a),
            (PortRef::primary(y_sink), &expected.y),
            (PortRef::primary(z_sink), &expected.z),
        ] {
            assert_numbers(result, port, values);
        }
        if broken {
            assert!(result.outputs[&PortRef::primary(b_sink)].is_err());
        } else {
            assert_numbers(result, PortRef::primary(b_sink), &expected.b_divided);
        }
    };

    verify(
        &evaluator.evaluate_safe(&doc, &[], &|| false).unwrap(),
        false,
    );
    // Invalid/stale compare-and-replace must be atomic.
    assert!(
        doc.replace_input_wire(Some(b), Some(x), a_sink, "value")
            .is_err()
    );
    assert!(
        doc.replace_input_wire(Some(a), Some(endpoint(point, u32::MAX)), a_sink, "value")
            .is_err()
    );
    assert_eq!(doc.encode().unwrap(), healthy);
    doc.project
        .graph
        .node_mut(b_sink)
        .unwrap()
        .params
        .insert("b".into(), 0.);
    let broken = doc.encode().unwrap();
    assert_ne!(broken, healthy);
    verify(
        &evaluator.evaluate_safe(&doc, &[], &|| false).unwrap(),
        true,
    );

    // Replaying snapshots exercises saved endpoint identity and cache recovery,
    // NOT the real GUI Undo/Redo command stack (tracked separately).
    for (bytes, is_broken) in [(&healthy, false), (&broken, true), (&healthy, false)] {
        let restored = PortProject::decode(bytes).unwrap();
        assert_eq!(restored.wires, doc.wires);
        assert_eq!(restored.encode().unwrap().as_slice(), bytes.as_slice());
        verify(
            &evaluator
                .evaluate_safe(&restored, &[b, x, a, z, y], &|| false)
                .unwrap(),
            is_broken,
        );
        let mut fresh = PortEvaluator::default();
        verify(
            &fresh.evaluate_safe(&restored, &[], &|| false).unwrap(),
            is_broken,
        );
    }
    let cancelled = evaluator.evaluate_safe(&doc, &[], &|| true).unwrap();
    assert!(cancelled.cancelled);
    assert!(cancelled.outputs.is_empty());
    assert!(doc.to_legacy().is_err());
    assert!(doc.materialize_point_ports_for_legacy_copy().is_err());
}

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!("nodes-1049-{}-{stamp}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(command: &str, args: &[&Path], success: bool) -> Json {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .args(args)
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        output.status.success(),
        success,
        "{command}: {report}; {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(report["ok"], success);
    report
}

fn cli_number(report: &Json, id: NodeId) -> f64 {
    report["result"]["evaluation"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_id"] == id)
        .unwrap()["data"]["preview"][0]["value"]
        .as_f64()
        .unwrap()
}

#[test]
fn ghx_to_xyz_to_ordinary_cli_edit_and_legacy_cluster() {
    let dir = Temp::new();
    let ghx = dir.file("入力.ghx");
    let original = dir.file("元.morph");
    let tagged = dir.file("試験版.morph");
    let ordinary = dir.file("通常コピー.morph");
    let request = dir.file("edit.json");
    let edited = dir.file("編集済み.morph");
    let grouped = dir.file("cluster.morph");
    let source = include_bytes!("../examples/interop/scalar-point.ghx");
    fs::write(&ghx, source).unwrap();
    cli("convert-ghx", &[&ghx, &original], true);
    let original_bytes = fs::read(&original).unwrap();
    let mut project = persistence::load(&original).unwrap();
    let slider = project.graph.nodes[0].id;
    let point = project.graph.nodes[1].id;
    let sinks = [0., 100., 200.].map(|y| {
        let id = project.graph.add(NodeKind::Add, [600., y]).unwrap();
        project
            .graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("b".into(), 100.);
        id
    });
    let mut doc = PortProject::from_legacy(project).unwrap();
    for (port, sink) in [X_PORT, Y_PORT, Z_PORT].into_iter().zip(sinks) {
        doc.connect(endpoint(point, port), sink, "a").unwrap();
    }
    let bytes = doc.encode().unwrap();
    fs::write(&tagged, &bytes).unwrap();
    let loaded = PortProject::load_tagged(&tagged).unwrap();
    let tagged_result = PortEvaluator::default()
        .evaluate_safe(&loaded, &[], &|| false)
        .unwrap();
    for (id, value) in sinks.into_iter().zip([107., 102., 103.]) {
        assert_numbers(&tagged_result, PortRef::primary(id), &[value]);
    }
    // Current v1 CLI must not silently reinterpret tagged secondary wires.
    let rejected = cli("evaluate", &[&tagged], false);
    assert_eq!(rejected["error"]["code"], "invalid_project");
    let copy = loaded.materialize_point_ports_for_legacy_copy().unwrap();
    fs::write(&ordinary, persistence::encode_normal_copy(&copy).unwrap()).unwrap();
    let before_edit = fs::read(&ordinary).unwrap();
    let result = cli("evaluate", &[&ordinary], true);
    assert_eq!(sinks.map(|id| cli_number(&result, id)), [107., 102., 103.]);

    fs::write(
        &request,
        serde_json::to_vec(&json!({
            "api_version": 1,
            "edits": [{"op":"set","node":slider.to_string(),"input":"value","value":9}]
        }))
        .unwrap(),
    )
    .unwrap();
    let result = cli("apply", &[&ordinary, &request, &edited], true);
    assert_eq!(sinks.map(|id| cli_number(&result, id)), [109., 102., 103.]);
    let result = cli("evaluate", &[&edited], true);
    assert_eq!(sinks.map(|id| cli_number(&result, id)), [109., 102., 103.]);

    // Only an ordinary one-output cluster is supported by this baseline.
    let mut project = persistence::load(&edited).unwrap();
    let cluster_id = cluster::group_nodes(&mut project.graph, &[sinks[0]], "X consumer").unwrap();
    persistence::save(&grouped, &project).unwrap();
    let reopened = persistence::load(&grouped).unwrap();
    let result = Evaluator::default().evaluate(&reopened.graph, &|| false);
    for (id, value) in [cluster_id, sinks[1], sinks[2]]
        .into_iter()
        .zip([109., 102., 103.])
    {
        assert_eq!(
            result.outputs[&id].as_ref().unwrap().branches,
            tree([Value::Number(value)]).branches
        );
    }
    assert_eq!(fs::read(&ordinary).unwrap(), before_edit);
    assert_eq!(fs::read(&tagged).unwrap(), bytes);
    assert_eq!(fs::read(&original).unwrap(), original_bytes);
    assert_eq!(fs::read(&ghx).unwrap(), source);
}

#[test]
fn ghx_inspection_preserves_multiple_output_identity_and_order_without_execution() {
    let dir = Temp::new();
    let input = dir.file("multi.ghx");
    let report = dir.file("report.json");
    let output = dir.file("keep.morph");
    let bytes = include_bytes!("fixtures/multi-port-e2e/ordered-xyz.ghx");
    fs::write(&input, bytes).unwrap();
    fs::write(&output, b"keep").unwrap();
    cli("inspect-ghx", &[&input, &report], true);
    let data: Json = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
    assert_eq!(data["summary"]["objects"], 3);
    assert_eq!(data["summary"]["resolved_connections"], 4);
    assert_eq!(data["summary"]["unresolved_connections"], 0);
    assert_eq!(data["source_xml"], std::str::from_utf8(bytes).unwrap());
    let wires = data["connections"].as_array().unwrap();
    assert_eq!(wires.len(), 4);
    for (wire, (target, source_port, order)) in
        wires
            .iter()
            .zip([(1, 2, 0), (1, 0, 1), (1, 1, 2), (2, 1, 0)])
    {
        assert_eq!(wire["source_object"], 0);
        assert_eq!(wire["source_port"], source_port);
        assert_eq!(wire["target_object"], target);
        assert_eq!(wire["target_port"], 0);
        assert_eq!(wire["source_order"], order);
    }
    let refused = cli("convert-ghx", &[&input, &output], false);
    assert_eq!(refused["error"]["code"], "ghx_conversion_failed");
    assert_eq!(fs::read(&input).unwrap(), bytes);
    assert_eq!(fs::read(&output).unwrap(), b"keep");
}

fn fanout(count: usize) {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    graph.node_mut(point).unwrap().params.extend([
        ("x".into(), 2.),
        ("y".into(), 13.),
        ("z".into(), 101.),
    ]);
    graph.add(NodeKind::Reroute, [200., 0.]).unwrap();
    let template = graph.nodes[1].clone();
    for id in 2..count {
        let mut node = template.clone();
        node.id = id as NodeId;
        graph.nodes.push(node);
    }
    graph.next_id = count as NodeId;
    let mut doc = PortProject::from_legacy(Project::new("fanout", graph)).unwrap();
    let axes = [X_PORT, Y_PORT, Z_PORT];
    doc.wires = (1..count)
        .map(|id| Wire {
            from: endpoint(point, axes[(id - 1) % 3]),
            to: id as NodeId,
            input: "value".into(),
        })
        .collect();
    let start = Instant::now();
    let bytes = doc.encode().unwrap();
    let reopened = PortProject::decode(&bytes).unwrap();
    let codec_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!(reopened.wires, doc.wires);
    let mut evaluator = PortEvaluator::default();
    for phase in ["cold", "warm"] {
        let start = Instant::now();
        let result = evaluator.evaluate_safe(&reopened, &[], &|| false).unwrap();
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        assert!(!result.cancelled);
        for id in 1..count {
            let value = [2., 13., 101.][(id - 1) % 3];
            assert_numbers(&result, PortRef::primary(id as NodeId), &[value]);
        }
        println!(
            "authored_nodes={count} phase={phase} eval_ms={elapsed:.3} codec_ms={codec_ms:.3} bytes={} computed={} cached={}",
            bytes.len(),
            result.computed,
            result.cached
        );
    }
}

#[test]
fn hundred_node_named_fanout() {
    fanout(100);
}

#[test]
#[ignore = "opt-in large tagged-adapter benchmark; run single-threaded with nocapture"]
fn large_named_fanout() {
    for count in [100, 1000, 10_000] {
        fanout(count);
    }
}
