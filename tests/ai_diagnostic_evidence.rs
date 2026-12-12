//! Independent end-to-end fixtures using the native evaluator, not a model mock.
use nodes::data_tree::PORT_PREFIX;
use nodes::model::{Graph, NodeId, NodeKind};
use nodes::persistence::Project;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new(graph: Graph) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "nodes-ai-diagnostic-evidence-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("fixture.morph");
        // Serialize without the save validation so invalid-cycle fixtures can
        // exercise the CLI rejection path; no invalid graph is evaluated.
        fs::write(
            &path,
            serde_json::to_vec(&Project::new("AI evidence fixture", graph)).unwrap(),
        )
        .unwrap();
        Self(path)
    }

    fn run(&self, proposal: Option<&Value>) -> (Output, Value) {
        let before = fs::read(&self.0).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_nodes-ai-diagnose"));
        command.arg(&self.0);
        if let Some(proposal) = proposal {
            command.arg("--check-proposal").arg(proposal.to_string());
        }
        let output = command.output().unwrap();
        assert_eq!(
            fs::read(&self.0).unwrap(),
            before,
            "adapter wrote the project"
        );
        let report = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("invalid report: {error}; stderr={:?}", output.stderr));
        (output, report)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(parent) = self.0.parent() {
            let _ = fs::remove_dir_all(parent);
        }
    }
}

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

fn root(report: &Value, id: NodeId) -> &Value {
    let id_text = id.to_string();
    report["roots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_id"] == id_text)
        .unwrap()
}

fn observation<'a>(root: &'a Value, kind: &str) -> &'a Value {
    root["observations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|evidence| evidence["kind"] == kind)
        .unwrap()
}

#[test]
fn actual_failures_show_node_port_source_and_operation_evidence() {
    let mut graph = Graph::default();
    let number = add(&mut graph, NodeKind::Number);
    let relay = add(&mut graph, NodeKind::Reroute);
    let mismatch = add(&mut graph, NodeKind::Extrude);
    graph.connect(number, relay, "value").unwrap();
    graph.connect(relay, mismatch, "curve").unwrap();
    let missing = add(&mut graph, NodeKind::Extrude);
    let point = add(&mut graph, NodeKind::Point);
    let degenerate = add(&mut graph, NodeKind::CurveCircleThree);
    for port in ["a", "b", "c"] {
        graph.connect(point, degenerate, port).unwrap();
    }
    let divide = add(&mut graph, NodeKind::Divide);
    graph
        .node_mut(divide)
        .unwrap()
        .params
        .insert("b".into(), 0.);
    let blocked = add(&mut graph, NodeKind::Add);
    graph.connect(divide, blocked, "a").unwrap();

    let fixture = Fixture::new(graph);
    let (output, report) = fixture.run(None);
    assert!(output.status.success(), "{report}");
    assert_eq!(report["status"], "evaluation_failed");
    assert_eq!(report["complete"], true);
    assert_eq!(report["root_count"], 4);
    let evidence = observation(root(&report, mismatch), "type_mismatch");
    assert_eq!(evidence["port"], "curve");
    assert_eq!(evidence["source_node_id"], relay.to_string());
    assert_eq!(evidence["expected"], "Curve");
    assert_eq!(evidence["detail"]["actual"], "Number");
    assert_eq!(evidence["detail"]["path"], json!([0]));
    assert_eq!(evidence["detail"]["index"], 0);
    let evidence = observation(root(&report, missing), "missing_required_input");
    assert_eq!(evidence["port"], "curve");
    assert!(evidence["source_node_id"].is_null());
    let evidence = observation(root(&report, degenerate), "reported_degenerate_geometry");
    assert!(evidence["message"].as_str().unwrap().contains("一直線"));
    let evidence = observation(root(&report, divide), "operation_failure_unclassified");
    assert!(evidence["message"].as_str().unwrap().contains("ゼロ"));
    assert_eq!(report["blocked_count"], 1);
    assert_eq!(report["blocked"][0]["node_id"], blocked.to_string());
    assert_eq!(
        report["blocked"][0]["upstream_root_ids"],
        json!([divide.to_string()])
    );

    let proposals = report["proposals"].as_array().unwrap();
    let good = proposals
        .iter()
        .find(|proposal| proposal["action"] == "review_connection_type")
        .unwrap();
    let (output, checked) = fixture.run(Some(good));
    assert!(output.status.success());
    assert_eq!(
        checked["proposal_check"],
        json!({"accepted": true, "applied": false})
    );

    // Negative controls: correct-looking action, wrong node/port/actual type,
    // arbitrary replacement, or an unauthorized operation.
    let mut wrong_node = good.clone();
    wrong_node["evidence"]["node_id"] = json!(blocked.to_string());
    let mut wrong_port = good.clone();
    wrong_port["evidence"]["port"] = json!("height");
    let mut wrong_type = good.clone();
    wrong_type["evidence"]["detail"]["actual"] = json!("Point");
    let mut invented_value = good.clone();
    invented_value["replacement"] = json!(42);
    let mut unauthorized = good.clone();
    unauthorized["action"] = json!("delete_node");
    for bad in [
        wrong_node,
        wrong_port,
        wrong_type,
        invented_value,
        unauthorized,
    ] {
        let (output, checked) = fixture.run(Some(&bad));
        assert!(!output.status.success());
        assert_eq!(
            checked["proposal_check"],
            json!({"accepted": false, "applied": false})
        );
    }
    let blocked_text = blocked.to_string();
    assert!(
        !proposals
            .iter()
            .any(|p| p["evidence"]["node_id"] == blocked_text)
    );
}

#[test]
fn cycle_witness_excludes_downstream_and_rejects_invented_edges() {
    let mut graph = Graph::default();
    let a = add(&mut graph, NodeKind::Add);
    let b = add(&mut graph, NodeKind::Add);
    let downstream = add(&mut graph, NodeKind::Add);
    graph.connect(a, downstream, "a").unwrap();
    graph.node_mut(a).unwrap().inputs.insert("a".into(), b);
    graph.node_mut(b).unwrap().inputs.insert("b".into(), a);
    let fixture = Fixture::new(graph);
    let (output, report) = fixture.run(None);
    assert!(!output.status.success());
    assert_eq!(report["status"], "project_rejected");
    assert_eq!(report["graph_evidence"]["kind"], "cycle_reported");
    assert_eq!(report["graph_evidence"]["cycle_edge_count"], 2);
    assert_eq!(report["roots"], json!([]));
    let edges = report["graph_evidence"]["cycle_edges"].as_array().unwrap();
    assert!(edges.contains(&json!({
        "source_node_id": b.to_string(), "target_node_id": a.to_string(),
        "port": "a", "kind": "wire"
    })));
    assert!(edges.contains(&json!({
        "source_node_id": a.to_string(), "target_node_id": b.to_string(),
        "port": "b", "kind": "wire"
    })));
    let (_, checked) = fixture.run(Some(&report["proposals"][0]));
    assert_eq!(checked["proposal_check"]["accepted"], true);
    let mut invented = report["proposals"][0].clone();
    invented["evidence"]["cycle_edges"][0]["source_node_id"] = json!(downstream.to_string());
    let (_, checked) = fixture.run(Some(&invented));
    assert_eq!(checked["proposal_check"]["accepted"], false);
}

#[test]
fn valid_graph_and_unrelated_structural_rejection_have_no_repair_candidates() {
    let mut graph = Graph::default();
    let a = add(&mut graph, NodeKind::Number);
    let b = add(&mut graph, NodeKind::Number);
    let fixture = Fixture::new(graph.clone());
    let (output, report) = fixture.run(None);
    assert!(output.status.success());
    assert_eq!(report["status"], "ok");
    assert_eq!(report["proposals"], json!([]));

    graph.node_mut(b).unwrap().id = a;
    let fixture = Fixture::new(graph);
    let (output, report) = fixture.run(None);
    assert!(!output.status.success());
    assert_eq!(report["graph_evidence"]["kind"], "project_rejected");
    assert_eq!(report["graph_evidence"]["cycle_edges"], json!([]));
    assert_eq!(report["proposals"], json!([]));
}

#[test]
fn transformed_input_cannot_reuse_an_old_type_mismatch_proposal() {
    let mut graph = Graph::default();
    let number = add(&mut graph, NodeKind::Number);
    let relay = add(&mut graph, NodeKind::Reroute);
    let extrude = add(&mut graph, NodeKind::Extrude);
    graph.connect(number, relay, "value").unwrap();
    graph.connect(relay, extrude, "curve").unwrap();

    let fixture = Fixture::new(graph.clone());
    let (_, original) = fixture.run(None);
    let proposal = original["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["action"] == "review_connection_type")
        .unwrap();

    // The native diagnostic input API intentionally does not infer types
    // from a pre-transform snapshot. A stale observation must not pass.
    graph
        .node_mut(extrude)
        .unwrap()
        .params
        .insert(format!("{PORT_PREFIX}curve"), 2.);
    let fixture = Fixture::new(graph);
    let (output, checked) = fixture.run(Some(proposal));
    assert!(!output.status.success());
    assert_eq!(checked["status"], "evaluation_failed");
    assert_eq!(checked["proposal_check"]["accepted"], false);
    let evidence = observation(root(&checked, extrude), "not_checked");
    assert_eq!(evidence["port"], "curve");
    assert!(
        checked["proposals"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["action"] != "review_connection_type")
    );
}
