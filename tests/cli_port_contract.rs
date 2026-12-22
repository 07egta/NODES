//! Real subprocess contract for the tagged multi-output CLI.
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{PortProject, PortRef};
use nodes::persistence::{self, Project};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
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
        let path =
            std::env::temp_dir().join(format!("nodes-cli-ports-{}-{stamp}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(command: &str, paths: &[&Path], extra: &[&str], code: i32) -> Json {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .args(paths)
        .args(extra)
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(code), "{command}: {report}");
    assert_eq!(report["ok"], code == 0);
    assert_eq!(report["cli_version"], 1);
    assert_eq!(report["api_version"], 1);
    report
}

fn output(report: &Json, node: u64, port: u32) -> &Json {
    let id = json!({"node": node.to_string(), "port": port});
    report["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["endpoint"] == id)
        .unwrap()
}

fn write_json(path: &Path, value: &Json) {
    fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
}

#[test]
fn migrate_inspect_edit_and_evaluate_xyz_preserves_legacy_cli_and_ids() {
    let temp = Scratch::new();
    let legacy = temp.path("legacy.morph");
    let tagged = temp.path("tagged.morph");
    let changed = temp.path("changed.morph");
    let edits = temp.path("edits.json");
    let mut graph = Graph {
        next_id: 9_007_199_254_740_993,
        ..Graph::default()
    };
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let x_sink = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let y_sink = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    for (key, value) in [("x", 3.), ("y", 7.), ("z", 11.)] {
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    for sink in [x_sink, y_sink] {
        graph
            .node_mut(sink)
            .unwrap()
            .params
            .insert("b".into(), 100.);
    }
    persistence::save(&legacy, &Project::new("XYZ", graph)).unwrap();
    let before = fs::read(&legacy).unwrap();
    let old = cli("evaluate", &[&legacy], &[], 0);
    assert_eq!(
        old["result"]["evaluation"]["nodes"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        cli("port-inspect", &[&legacy], &[], 1)["error"]["code"],
        "invalid_project"
    );
    cli("port-migrate", &[&legacy, &legacy], &[], 1);
    cli("port-migrate", &[&legacy, &tagged], &[], 0);
    let original = fs::read(&tagged).unwrap();
    write_json(
        &edits,
        &json!({"capability_version": 2, "edits": [
            {"to": x_sink.to_string(), "input": "a", "expected": null,
             "next": {"node": point.to_string(), "port": 1}},
            {"to": y_sink.to_string(), "input": "a", "expected": null,
             "next": {"node": point.to_string(), "port": 2}}
        ]}),
    );
    cli("port-edit", &[&tagged, &edits, &changed], &[], 0);
    let changed_bytes = fs::read(&changed).unwrap();
    let inspection = cli("port-inspect", &[&changed], &[], 0);
    let nodes = inspection["result"]["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 3);
    assert_eq!(nodes[0]["node_id"], point.to_string());
    let ports = nodes[0]["outputs"].as_array().unwrap();
    let ids: Vec<_> = ports.iter().map(|p| p["id"].as_u64().unwrap()).collect();
    assert_eq!(ids, [0, 1, 2, 3]);
    assert_eq!(ports[1]["label"], "X");
    assert_eq!(ports[1]["type"], "Number");
    assert_eq!(ports[3]["connection_count"], 0);
    assert_eq!(nodes[1]["inputs"][0]["source"]["node"], point.to_string());
    assert_eq!(nodes[1]["inputs"][0]["source"]["port"], 1);
    assert_eq!(nodes[2]["inputs"][0]["source"]["port"], 2);
    let evaluation = cli("port-evaluate", &[&changed], &[], 0);
    let result = &evaluation["result"];
    assert_eq!(result["requested_outputs"], 6);
    for (node, port, expected) in [
        (point, 1, 3.),
        (point, 2, 7.),
        (point, 3, 11.),
        (x_sink, 0, 103.),
        (y_sink, 0, 107.),
    ] {
        assert_eq!(output(result, node, port)["status"], "ok");
        assert_eq!(
            output(result, node, port)["data"]["preview"][0]["value"],
            expected
        );
    }
    assert_eq!(
        output(result, point, 0)["data"]["preview"][0]["kind"],
        "point"
    );
    assert_eq!(fs::read(&legacy).unwrap(), before);
    assert_eq!(fs::read(&tagged).unwrap(), original);
    assert_eq!(fs::read(&changed).unwrap(), changed_bytes);
    let rejected = temp.path("rejected.morph");
    let mut request: Json = serde_json::from_slice(&fs::read(&edits).unwrap()).unwrap();
    request["edits"][0]["next"]["port"] = json!(999);
    write_json(&edits, &request);
    cli("port-edit", &[&tagged, &edits, &rejected], &[], 1);
    assert!(!rejected.exists());
    assert_eq!(fs::read(&tagged).unwrap(), original);
    let timeout = cli("port-evaluate", &[&changed], &["--timeout-ms", "0"], 1);
    assert_eq!(timeout["error"]["code"], "evaluation_timeout");
    assert_eq!(timeout["error"]["port_evaluation"]["timed_out"], true);
    assert_eq!(
        output(&timeout["error"]["port_evaluation"], point, 3)["status"],
        "not_evaluated"
    );
    cli("port-evaluate", &[&changed], &["--timeout-ms", "-1"], 2);
}

#[test]
fn dispatch_reports_sparse_branches_and_independent_errors_without_mutating_source() {
    let temp = Scratch::new();
    let tagged = temp.path("dispatch.morph");
    let mut graph = Graph::default();
    let list = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
    let divide = graph.add(NodeKind::Divide, [0., 0.]).unwrap();
    graph
        .bake_node(
            list,
            &Tree {
                branches: BTreeMap::from([
                    (
                        vec![2, 3],
                        vec![Value::Number(10.), Value::Number(20.), Value::Number(30.)],
                    ),
                    (vec![5], vec![]),
                    (vec![9], vec![Value::Number(40.), Value::Number(50.)]),
                ]),
            },
        )
        .unwrap();
    graph
        .bake_node(
            pattern,
            &Tree {
                branches: BTreeMap::from([(vec![0], vec![Value::Number(1.), Value::Number(0.)])]),
            },
        )
        .unwrap();
    graph
        .node_mut(divide)
        .unwrap()
        .params
        .insert("b".into(), 0.);
    let mut doc = PortProject::from_legacy(Project::new("Dispatch", graph)).unwrap();
    doc.connect(PortRef::primary(list), dispatch, "list")
        .unwrap();
    doc.connect(PortRef::primary(pattern), dispatch, "pattern")
        .unwrap();
    let bytes = doc.encode().unwrap();
    fs::write(&tagged, &bytes).unwrap();
    let report = cli("port-evaluate", &[&tagged], &[], 1);
    assert_eq!(report["error"]["code"], "evaluation_failed");
    let result = &report["error"]["port_evaluation"];
    let a = &output(result, dispatch, 1)["data"];
    let b = &output(result, dispatch, 2)["data"];
    assert_eq!(a["item_count"], 3);
    assert_eq!(b["item_count"], 2);
    assert_eq!(a["empty_branches"], 1);
    assert_eq!(b["empty_branches"], 1);
    assert_eq!(
        a["branch_preview"],
        json!([
            {"path":[2,3],"item_count":2}, {"path":[5],"item_count":0}, {"path":[9],"item_count":1}
        ])
    );
    assert_eq!(
        b["branch_preview"],
        json!([
            {"path":[2,3],"item_count":1}, {"path":[5],"item_count":0}, {"path":[9],"item_count":1}
        ])
    );
    assert_eq!(a["preview"][0]["value"], 10.);
    assert_eq!(a["preview"][1]["value"], 30.);
    assert_eq!(a["preview"][2]["value"], 40.);
    assert_eq!(b["preview"][0]["value"], 20.);
    assert_eq!(b["preview"][1]["value"], 50.);
    assert_eq!(output(result, divide, 0)["status"], "error");
    assert!(
        report["error"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| {
                entry["node_id"].as_str() == Some(&*divide.to_string()) && entry["port_id"] == 0
            })
    );
    let dispatch_id = dispatch.to_string();
    let selected = cli("port-evaluate-one", &[&tagged], &[&dispatch_id, "2"], 0);
    let data = &selected["result"];
    assert_eq!(data["requested_outputs"], 1);
    assert_eq!(data["outputs"].as_array().unwrap().len(), 1);
    assert_eq!(output(data, dispatch, 2)["data"], *b);
    let timed_out = cli(
        "port-evaluate-one",
        &[&tagged],
        &[&dispatch_id, "2", "--timeout-ms", "0"],
        1,
    );
    assert_eq!(timed_out["error"]["code"], "evaluation_timeout");
    assert_eq!(
        output(&timed_out["error"]["port_evaluation"], dispatch, 2)["status"],
        "not_evaluated"
    );
    assert_eq!(
        cli("port-evaluate-one", &[&tagged], &[&dispatch_id, "99"], 1)["error"]["code"],
        "invalid_graph"
    );
    for (node, port) in [(&*dispatch_id, "99"), ("18446744073709551615", "2")] {
        let invalid = cli(
            "port-evaluate-one",
            &[&tagged],
            &[node, port, "--timeout-ms", "0"],
            1,
        );
        assert_eq!(invalid["error"]["code"], "invalid_graph");
        assert!(invalid["error"].get("port_evaluation").is_none());
    }
    for malformed in [["01", "2"], ["-1", "2"], ["1", "02"], ["1", "4294967296"]] {
        cli("port-evaluate-one", &[&tagged], &malformed, 2);
    }
    assert_eq!(fs::read(&tagged).unwrap(), bytes);
}

#[test]
fn selected_output_still_refuses_a_disconnected_nonpermitted_node() {
    let temp = Scratch::new();
    let tagged = temp.path("select-policy.morph");
    let mut graph = Graph::default();
    let selected = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.add(NodeKind::Expression, [200., 0.]).unwrap();
    let project = PortProject::from_legacy(Project::new("Selection policy", graph)).unwrap();
    let bytes = project.encode().unwrap();
    fs::write(&tagged, &bytes).unwrap();
    cli("port-inspect", &[&tagged], &[], 0);
    let result = cli(
        "port-evaluate-one",
        &[&tagged],
        &[&selected.to_string(), "0"],
        1,
    );
    assert_eq!(result["error"]["code"], "invalid_graph");
    assert!(result["error"].get("port_evaluation").is_none());
    assert_eq!(fs::read(&tagged).unwrap(), bytes);
}

#[test]
fn selected_high_id_sink_evaluates_only_its_wired_projection_in_a_large_sparse_graph() {
    let temp = Scratch::new();
    let tagged = temp.path("selected-large-sparse.morph");
    // Forces the transient sequential adapter namespace, and cannot be
    // losslessly round-tripped through a JavaScript JSON number.
    let mut graph = Graph {
        next_id: (1_u64 << 63) + 1,
        ..Graph::default()
    };
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let selected = graph.add(NodeKind::Add, [150., 0.]).unwrap();
    let sibling = graph.add(NodeKind::Add, [150., 100.]).unwrap();
    let failure = graph.add(NodeKind::Divide, [0., 200.]).unwrap();
    for (axis, value) in [("x", 2.), ("y", 7.), ("z", 19.)] {
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert(axis.into(), value);
    }
    graph
        .node_mut(selected)
        .unwrap()
        .params
        .insert("b".into(), 100.);
    graph
        .node_mut(failure)
        .unwrap()
        .params
        .insert("b".into(), 0.);
    let template = graph.node(failure).unwrap().clone();
    let start = graph.next_id;
    let end = start + 2048;
    graph.nodes.extend((start..end).map(|id| {
        let mut clone = template.clone();
        clone.id = id;
        clone
    }));
    graph.next_id = end;
    let mut project =
        PortProject::from_legacy(Project::new("Sparse selected output", graph)).unwrap();
    project
        .connect(
            PortRef {
                node: point,
                port: 3,
            },
            selected,
            "a",
        )
        .unwrap();
    project
        .connect(
            PortRef {
                node: point,
                port: 1,
            },
            sibling,
            "a",
        )
        .unwrap();
    let bytes = project.encode().unwrap();
    fs::write(&tagged, &bytes).unwrap();

    let selected_id = selected.to_string();
    let report = cli("port-evaluate-one", &[&tagged], &[&selected_id, "0"], 0);
    let report = &report["result"];
    assert_eq!(report["requested_outputs"], 1);
    assert_eq!(
        report["computed"], 3,
        "point, Z adapter, and selected Add only"
    );
    assert_eq!(report["cached"], 0);
    assert_eq!(report["outputs"].as_array().unwrap().len(), 1);
    let output = output(report, selected, 0);
    assert_eq!(output["endpoint"]["node"], selected_id);
    assert_eq!(
        output["data"]["preview"],
        json!([{"kind":"number","value":119.}])
    );
    assert_eq!(fs::read(&tagged).unwrap(), bytes);
}
