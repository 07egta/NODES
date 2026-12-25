//! Integration tests execute the real console binary, including on Windows.
use nodes::graph_api;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use serde_json::{Value as Json, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct TemporaryDirectory(PathBuf);

impl TemporaryDirectory {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-cli-test-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn invoke(command: &str, paths: &[&Path]) -> (Output, Json) {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    let json = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{command} did not return JSON: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output, json)
}

fn successful(command: &str, paths: &[&Path]) -> Json {
    let (output, report) = invoke(command, paths);
    assert!(
        output.status.success(),
        "{command}: {report}; stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(report["ok"], true);
    assert_eq!(report["cli_version"], 1);
    assert_eq!(report["api_version"], graph_api::API_VERSION);
    report["result"].clone()
}

fn failed(command: &str, paths: &[&Path]) -> Json {
    let (output, report) = invoke(command, paths);
    assert_eq!(output.status.code(), Some(1), "{command}: {report}");
    assert_eq!(report["ok"], false);
    assert!(report["error"]["code"].is_string());
    report["error"].clone()
}

fn node(report: &Json, id: u64) -> &Json {
    report["evaluation"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_id"] == id)
        .unwrap()
}

fn save_graph(path: &Path, graph: Graph) {
    persistence::save(path, &Project::new("CLI fixture", graph)).unwrap();
}

fn mesh_graph(with_output: bool) -> Graph {
    let mut graph = Graph::default();
    let shape = graph.add(NodeKind::Box, [0.0, 0.0]).unwrap();
    for (key, value) in [("width", 20.0), ("depth", 10.0), ("height", 12.0)] {
        graph
            .node_mut(shape)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    if with_output {
        let output = graph.add(NodeKind::Output, [240.0, 0.0]).unwrap();
        graph.connect(shape, output, "geometry").unwrap();
    }
    graph
}

#[test]
fn console_help_catalog_and_usage_have_real_stdout_and_exit_codes() {
    let help = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let help_text = String::from_utf8(help.stdout).unwrap();
    for command in [
        "catalog",
        "validate",
        "evaluate",
        "diagnose",
        "build",
        "apply",
        "export-stl",
        "inspect-ghx",
        "convert-ghx",
    ] {
        assert!(help_text.contains(command));
    }
    let catalog = successful("catalog", &[]);
    let kinds: Vec<_> = catalog["catalog"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"box"));
    assert!(kinds.contains(&"add"));
    for blocked in [
        "script",
        "expression",
        "import_mesh",
        "cluster",
        "path_mapper",
    ] {
        assert!(
            !kinds.contains(&blocked),
            "{blocked} must not be exposed by the safe CLI"
        );
    }
    for (command, paths) in [
        ("not-a-command", Vec::<&Path>::new()),
        ("evaluate", Vec::new()),
        ("diagnose", Vec::new()),
        ("catalog", vec![Path::new("unexpected")]),
    ] {
        let (output, response) = invoke(command, &paths);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(response["error"]["code"], "usage");
    }
}

#[test]
fn build_edit_save_reload_and_evaluate_preserve_project_metadata() {
    let temporary = TemporaryDirectory::new();
    let request = temporary.path("build.json");
    let source = temporary.path("original.morph");
    let edited = temporary.path("日本語の編集.morph");
    fs::write(&request, include_bytes!("../examples/interop/ai-add.json")).unwrap();
    let built = successful("build", &[&request, &source]);
    assert_eq!(node(&built, 2)["data"]["preview"][0]["value"], 12.0);

    let mut project = persistence::load(&source).unwrap();
    project.name = "引き継ぐ作品名".into();
    project.pan = [88.0, -9.0];
    project.zoom = 1.75;
    project.graph.node_mut(0).unwrap().name = "既存の入力".into();
    project.graph.node_mut(0).unwrap().position = [123.0, 456.0];
    project.graph.node_mut(0).unwrap().preview = false;
    persistence::save(&source, &project).unwrap();
    let source_bytes = fs::read(&source).unwrap();
    let edit = temporary.path("edit.json");
    fs::write(
        &edit,
        serde_json::to_vec(&json!({
            "api_version": 1,
            "edits": [{"op":"set", "node":"0", "input":"value", "value":11}]
        }))
        .unwrap(),
    )
    .unwrap();
    let applied = successful("apply", &[&source, &edit, &edited]);
    assert_eq!(node(&applied, 2)["data"]["preview"][0]["value"], 16.0);
    project
        .graph
        .node_mut(0)
        .unwrap()
        .params
        .insert("value".into(), 11.0);
    assert_eq!(persistence::load(&edited).unwrap(), project);
    assert_eq!(fs::read(&source).unwrap(), source_bytes);

    let validation = successful("validate", &[&edited]);
    assert_eq!(validation["evaluation_performed"], false);
    assert_eq!(validation["project"]["name"], "引き継ぐ作品名");
    let reloaded = successful("evaluate", &[&edited]);
    assert_eq!(node(&reloaded, 2)["data"]["preview"][0]["value"], 16.0);
    assert_eq!(reloaded["evaluation"]["cached"], 0);
}

#[test]
fn console_apply_supports_transactional_structural_edits() {
    let temporary = TemporaryDirectory::new();
    let source = temporary.path("original.morph");
    let edited = temporary.path("edited.morph");
    let request = temporary.path("edit.json");
    let mut project = graph_api::build(
        &graph_api::parse_request(include_bytes!("../examples/interop/ai-add.json")).unwrap(),
    )
    .unwrap();
    project.name = "構造編集".into();
    nodes::annotations::add_group(&mut project.graph, &[0, 1], "inputs").unwrap();
    persistence::save(&source, &project).unwrap();
    let source_bytes = fs::read(&source).unwrap();

    fs::write(
        &request,
        serde_json::to_vec(&json!({
            "api_version": 1,
            "edits": [
                {"op":"disconnect","to":"2","input":"a"},
                {"op":"remove","node":"1"},
                {"op":"set","node":"2","input":"b","value":17},
                {"op":"reset","node":"2","input":"b"},
                {"op":"move","node":"0","position":[123,-50]}
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let result = successful("apply", &[&source, &request, &edited]);
    assert_eq!(node(&result, 2)["data"]["preview"][0]["value"], 10.0);
    assert_eq!(result["node_ids"], json!({"0":0,"2":2}));
    let reloaded = persistence::load(&edited).unwrap();
    assert_eq!(reloaded.name, project.name);
    assert_eq!(reloaded.graph.nodes.len(), 2);
    assert_eq!(reloaded.graph.next_id, project.graph.next_id);
    assert_eq!(reloaded.graph.groups[0].nodes, vec![0]);
    assert_eq!(reloaded.graph.node(0).unwrap().position, [123., -50.]);
    assert!(reloaded.graph.node(2).unwrap().inputs.is_empty());
    assert_eq!(fs::read(&source).unwrap(), source_bytes);

    let edited_bytes = fs::read(&edited).unwrap();
    fs::write(
        &request,
        br#"{"api_version":1,"edits":[
            {"op":"remove","node":"0"},
            {"op":"move","node":"0","position":[0,0]}
        ]}"#,
    )
    .unwrap();
    assert_eq!(
        failed("apply", &[&edited, &request, &edited])["code"],
        "apply_failed"
    );
    assert_eq!(fs::read(&edited).unwrap(), edited_bytes);
}

#[test]
fn evaluation_errors_have_node_ids_and_failed_apply_preserves_existing_destination() {
    let temporary = TemporaryDirectory::new();
    let path = temporary.path("divide.morph");
    let mut graph = Graph::default();
    let divide = graph.add(NodeKind::Divide, [0.0, 0.0]).unwrap();
    save_graph(&path, graph.clone());
    let before = fs::read(&path).unwrap();
    let request = temporary.path("zero.json");
    fs::write(
        &request,
        serde_json::to_vec(&json!({
            "api_version": 1,
            "edits": [{"op":"set", "node":divide.to_string(), "input":"b", "value":0}]
        }))
        .unwrap(),
    )
    .unwrap();
    let error = failed("apply", &[&path, &request, &path]);
    assert_eq!(error["code"], "evaluation_failed");
    assert!(
        error["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["node_id"] == divide)
    );
    assert_eq!(fs::read(&path).unwrap(), before);

    graph
        .node_mut(divide)
        .unwrap()
        .params
        .insert("b".into(), 0.0);
    let invalid = temporary.path("evaluation-error.morph");
    save_graph(&invalid, graph);
    successful("validate", &[&invalid]);
    let error = failed("evaluate", &[&invalid]);
    assert_eq!(error["code"], "evaluation_failed");
    assert_eq!(error["nodes"][0]["node_id"], divide);
    assert_eq!(error["diagnostics"]["summary"]["root_failure_count"], 1);
    assert_eq!(
        error["diagnostics"]["root_failures"][0]["node"]["id"],
        divide
    );
    assert!(
        error["nodes"][0]["message"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
}

#[test]
fn diagnose_reports_independent_causes_and_downstream_errors_without_writing() {
    let temporary = TemporaryDirectory::new();
    let path = temporary.path("原因を探す.morph");
    let mut graph = Graph::default();
    let first = graph.add(NodeKind::Divide, [0.0, 0.0]).unwrap();
    let second = graph.add(NodeKind::Divide, [0.0, 200.0]).unwrap();
    for id in [first, second] {
        graph.node_mut(id).unwrap().params.insert("b".into(), 0.0);
    }
    let join = graph.add(NodeKind::Add, [240.0, 0.0]).unwrap();
    graph.connect(first, join, "a").unwrap();
    graph.connect(second, join, "b").unwrap();
    let downstream = graph.add(NodeKind::Multiply, [480.0, 0.0]).unwrap();
    graph.connect(join, downstream, "a").unwrap();
    let unrelated = graph.add(NodeKind::Number, [0.0, 400.0]).unwrap();
    let disabled = graph.add(NodeKind::Divide, [240.0, 400.0]).unwrap();
    graph.node_mut(disabled).unwrap().off = true;
    graph
        .node_mut(disabled)
        .unwrap()
        .params
        .insert("b".into(), 0.0);
    save_graph(&path, graph);
    let before = fs::read(&path).unwrap();

    let error = failed("diagnose", &[&path]);
    assert_eq!(error["code"], "evaluation_failed");
    let report = &error["diagnostics"];
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["causality"], "dependency_inference");
    assert_eq!(report["summary"]["node_count"], 6);
    assert_eq!(report["summary"]["failed_count"], 4);
    assert_eq!(report["summary"]["root_failure_count"], 2);
    assert_eq!(report["summary"]["blocked_count"], 2);
    assert_eq!(report["summary"]["disabled_count"], 1);
    assert_eq!(report["summary"]["unevaluated_count"], 0);
    assert_eq!(report["summary"]["complete"], true);
    assert_eq!(report["summary"]["cancelled"], false);
    assert_eq!(report["root_failures"][0]["node"]["id"], first);
    assert_eq!(report["root_failures"][1]["node"]["id"], second);
    for root in report["root_failures"].as_array().unwrap() {
        assert_eq!(root["affected_nodes"], json!([join, downstream]));
        assert_eq!(root["affected_count"], 2);
        assert_eq!(root["affected_nodes_truncated"], false);
    }
    for blocked in report["blocked_nodes"].as_array().unwrap() {
        assert_eq!(blocked["upstream_roots"], json!([first, second]));
        assert_eq!(blocked["upstream_root_count"], 2);
        assert!(!blocked["message"].as_str().unwrap().is_empty());
        assert_ne!(blocked["node"]["id"], unrelated);
        assert_ne!(blocked["node"]["id"], disabled);
    }
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn diagnose_success_returns_compact_measured_report_without_geometry_payloads() {
    let temporary = TemporaryDirectory::new();
    let path = temporary.path("box.morph");
    save_graph(&path, mesh_graph(true));
    let before = fs::read(&path).unwrap();
    let result = successful("diagnose", &[&path]);
    let report = &result["diagnostics"];
    assert_eq!(result["project"]["node_count"], 2);
    assert_eq!(report["summary"]["complete"], true);
    assert_eq!(report["summary"]["failed_count"], 0);
    assert_eq!(report["summary"]["computed_count"], 2);
    assert_eq!(report["summary"]["cached_count"], 0);
    assert!(
        report["summary"]["elapsed_ms"]
            .as_f64()
            .unwrap()
            .is_finite()
    );
    assert_eq!(report["hotspots"].as_array().unwrap().len(), 2);
    for hotspot in report["hotspots"].as_array().unwrap() {
        assert!(hotspot["elapsed_ms"].as_f64().unwrap() >= 0.0);
        assert_eq!(hotspot["cached"], false);
        assert_eq!(hotspot["completed"], true);
        assert!(hotspot.get("data").is_none());
    }
    assert!(report["root_failures"].as_array().unwrap().is_empty());
    assert!(report["blocked_nodes"].as_array().unwrap().is_empty());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn blocked_capabilities_and_oversized_requests_never_replace_destination() {
    let temporary = TemporaryDirectory::new();
    let request = temporary.path("blocked.json");
    let destination = temporary.path("keep.morph");
    fs::write(&destination, b"KEEP EXISTING DESTINATION").unwrap();
    for kind in ["script", "expression", "import_mesh", "cluster"] {
        fs::write(
            &request,
            serde_json::to_vec(&json!({
                "api_version":1,
                "edits":[{"op":"add","alias":"blocked","kind":kind,"position":[0,0]}]
            }))
            .unwrap(),
        )
        .unwrap();
        failed("build", &[&request, &destination]);
        assert_eq!(
            fs::read(&destination).unwrap(),
            b"KEEP EXISTING DESTINATION"
        );
    }
    fs::write(&request, vec![b' '; 1024 * 1024 + 1]).unwrap();
    assert_eq!(
        failed("build", &[&request, &destination])["code"],
        "request_size"
    );
    assert_eq!(
        fs::read(&destination).unwrap(),
        b"KEEP EXISTING DESTINATION"
    );

    let mut graph = Graph::default();
    graph.add(NodeKind::Script, [0.0, 0.0]).unwrap();
    let script_project = temporary.path("script.morph");
    save_graph(&script_project, graph);
    for command in ["validate", "evaluate", "diagnose"] {
        assert_eq!(
            failed(command, &[&script_project])["code"],
            "invalid_project"
        );
    }
    failed("export-stl", &[&script_project, &destination]);
    assert_eq!(
        fs::read(&destination).unwrap(),
        b"KEEP EXISTING DESTINATION"
    );
}

#[test]
fn explicit_mesh_output_roundtrips_stl_and_excludes_intermediate_meshes() {
    let temporary = TemporaryDirectory::new();
    let project = temporary.path("box.morph");
    let stl = temporary.path("box.stl");
    let mut graph = mesh_graph(true);
    // This unselected shape must never be exported merely because it is a mesh.
    graph.add(NodeKind::Box, [0.0, 200.0]).unwrap();
    save_graph(&project, graph);
    let evaluated = successful("evaluate", &[&project]);
    let preview = &node(&evaluated, 0)["data"]["preview"][0];
    assert_eq!(preview["kind"], "mesh");
    assert_eq!(preview["triangle_count"], 12);
    assert!(preview.get("vertices").is_none());
    assert!(preview.get("triangles").is_none());

    let report = successful("export-stl", &[&project, &stl]);
    assert_eq!(report["output_node_ids"], json!([1]));
    assert_eq!(report["mesh_count"], 1);
    assert_eq!(report["triangles"], 12);
    assert_eq!(report["skipped_values"], 0);
    assert_eq!(report["printability_verified"], false);
    let bytes = fs::read(stl).unwrap();
    assert_eq!(bytes.len(), 84 + 50 * 12);
    let mesh = nodes::import::parse_stl(&bytes, &|| false).unwrap();
    assert_eq!(mesh.triangles.len(), 12);
    let imported = persistence::mesh_stats(&[Tree::single(Value::Mesh(Arc::new(mesh)))]).unwrap();
    assert!(imported.is_closed());
    assert_eq!(
        imported.bounds.unwrap(),
        [[-10.0, -5.0, 0.0], [10.0, 5.0, 12.0]]
    );
    assert!((imported.signed_volume_mm3 - 2400.0).abs() < 1e-8);
}

#[test]
fn stl_suffix_rejects_a_valid_morph_destination_without_replacing_it() {
    let temporary = TemporaryDirectory::new();
    let source = temporary.path("入力の 作品.MORPH");
    let wrong = temporary.path("別の 作品.morph");
    let wrong_new = temporary.path("ここには作らない.OBJ");
    save_graph(&source, mesh_graph(true));
    save_graph(&wrong, mesh_graph(false));
    let original_source = fs::read(&source).unwrap();
    let original_wrong = fs::read(&wrong).unwrap();

    successful("validate", &[&wrong]);
    for dest in [&wrong, &wrong_new] {
        assert_eq!(
            failed("export-stl", &[&source, dest])["code"],
            "invalid_destination"
        );
    }
    assert_eq!(fs::read(&wrong).unwrap(), original_wrong);
    assert!(!wrong_new.exists());
    successful("validate", &[&wrong]);

    let uppercase = temporary.path("書き出し.STL");
    let extensionless = temporary.path("拡張子なし");
    successful("export-stl", &[&source, &uppercase]);
    successful("export-stl", &[&source, &extensionless]);
    assert_eq!(
        fs::read(uppercase).unwrap(),
        fs::read(extensionless).unwrap()
    );
    assert_eq!(fs::read(source).unwrap(), original_source);
}

#[test]
fn export_rejects_missing_mixed_and_disabled_outputs_before_writing() {
    let temporary = TemporaryDirectory::new();
    let project = temporary.path("selection.morph");
    let destination = temporary.path("keep.stl");
    fs::write(&destination, b"KEEP STL").unwrap();
    save_graph(&project, mesh_graph(false));
    assert_eq!(
        failed("export-stl", &[&project, &destination])["code"],
        "output_required"
    );

    let mut mixed = mesh_graph(true);
    let circle = mixed.add(NodeKind::Circle, [0.0, 200.0]).unwrap();
    let curve_output = mixed.add(NodeKind::Output, [240.0, 200.0]).unwrap();
    mixed.connect(circle, curve_output, "geometry").unwrap();
    save_graph(&project, mixed);
    let error = failed("export-stl", &[&project, &destination]);
    assert_eq!(error["code"], "unsupported_output");
    assert_eq!(error["nodes"][0]["node_id"], curve_output);
    assert_eq!(fs::read(&destination).unwrap(), b"KEEP STL");

    let mut disabled = mesh_graph(true);
    disabled.node_mut(1).unwrap().off = true;
    save_graph(&project, disabled);
    assert_eq!(
        failed("export-stl", &[&project, &destination])["code"],
        "disabled_output"
    );
    assert_eq!(fs::read(&destination).unwrap(), b"KEEP STL");
    let before = fs::read(&project).unwrap();
    assert_eq!(
        failed("export-stl", &[&project, &project])["code"],
        "invalid_destination"
    );
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn evaluation_previews_are_bounded_even_for_large_number_lists() {
    let temporary = TemporaryDirectory::new();
    let project = temporary.path("series.morph");
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0.0, 0.0]).unwrap();
    graph
        .node_mut(series)
        .unwrap()
        .params
        .insert("count".into(), 25.0);
    save_graph(&project, graph);
    let report = successful("evaluate", &[&project]);
    let data = &node(&report, series)["data"];
    assert_eq!(data["item_count"], 25);
    assert_eq!(data["preview"].as_array().unwrap().len(), 8);
    assert_eq!(data["preview_truncated"], true);
}

#[cfg(unix)]
#[test]
fn fifo_projects_return_json_errors_without_waiting_for_a_writer() {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let temporary = TemporaryDirectory::new();
    let fifo = temporary.path("input.morph");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("Unix CLI tests require mkfifo")
            .success()
    );

    for command in ["validate", "evaluate", "diagnose"] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
            .arg(command)
            .arg(&fifo)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {}
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("Could not poll {command}: {error}");
                }
            }
            if Instant::now() >= deadline {
                // Reap even the old blocking implementation so regression runs
                // fail promptly instead of hanging the entire test suite.
                let killed = child.kill();
                let waited = child.wait();
                panic!("{command} waited for a FIFO writer; kill={killed:?}; wait={waited:?}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        let report: Json = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "{command} did not return JSON: {error}; stderr={}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
        assert_eq!(output.status.code(), Some(1), "{command}: {report}");
        assert_eq!(report["ok"], false);
        assert_eq!(report["error"]["code"], "invalid_project");
        assert_eq!(report["error"]["message"], "project must be a regular file");
    }
}

#[test]
fn ghx_console_inspects_and_converts_without_modifying_source() {
    let temporary = TemporaryDirectory::new();
    let input = temporary.path("移行.ghx");
    let report = temporary.path("report.json");
    let output = temporary.path("converted.morph");
    let bytes = include_bytes!("../examples/interop/scalar-point.ghx");
    fs::write(&input, bytes).unwrap();

    let inspected = successful("inspect-ghx", &[&input, &report]);
    assert_eq!(inspected["evaluation_performed"], false);
    let details: Json = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
    assert_eq!(details["objects"].as_array().unwrap().len(), 2);
    assert_eq!(details["connections"].as_array().unwrap().len(), 1);
    assert_eq!(details["source_xml"], std::str::from_utf8(bytes).unwrap());

    let converted = successful("convert-ghx", &[&input, &output]);
    assert_eq!(converted["project"]["node_count"], 2);
    let project = persistence::load(&output).unwrap();
    let evaluation = graph_api::evaluate(&project.graph, &|| false).unwrap();
    assert_eq!(
        evaluation.outputs[&project.graph.nodes[1].id]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next(),
        Some(&Value::Point([7., 2., 3.]))
    );
    assert_eq!(fs::read(&input).unwrap(), bytes);
}

#[test]
fn ghx_console_rejects_unsupported_graph_without_overwriting_output() {
    let temporary = TemporaryDirectory::new();
    let input = temporary.path("unknown.ghx");
    let report = temporary.path("report.json");
    let output = temporary.path("existing.morph");
    let bytes = include_str!("../examples/interop/scalar-point.ghx").replace(
        "3581f42a-9592-4549-bd6b-1c0fc39d067b",
        "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
    );
    fs::write(&input, &bytes).unwrap();
    fs::write(&output, b"keep existing destination").unwrap();
    successful("inspect-ghx", &[&input, &report]);
    assert_eq!(
        failed("convert-ghx", &[&input, &output])["code"],
        "ghx_conversion_failed"
    );
    assert_eq!(fs::read(&output).unwrap(), b"keep existing destination");
    assert_eq!(fs::read_to_string(&input).unwrap(), bytes);
}

#[test]
fn evaluation_timeout_is_structured_and_preserves_project() {
    let temporary = TemporaryDirectory::new();
    let source = temporary.path("timeout.morph");
    save_graph(&source, mesh_graph(true));
    let original = fs::read(&source).unwrap();

    let error = failed(
        "evaluate",
        &[&source, Path::new("--timeout-ms"), Path::new("0")],
    );
    assert_eq!(error["code"], "evaluation_timeout");
    assert!(error["diagnostics"].is_object());
    assert_eq!(fs::read(&source).unwrap(), original);

    for value in ["-1", "", "1.5", "18446744073709551616"] {
        let (output, response) = invoke(
            "evaluate",
            &[&source, Path::new("--timeout-ms"), Path::new(value)],
        );
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(response["error"]["code"], "usage");
    }

    let ordinary = successful("evaluate", &[&source]);
    let bounded = successful(
        "evaluate",
        &[&source, Path::new("--timeout-ms"), Path::new("60000")],
    );
    assert_eq!(ordinary["project"], bounded["project"]);
    for (a, b) in ordinary["evaluation"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .zip(bounded["evaluation"]["nodes"].as_array().unwrap())
    {
        assert_eq!(a["node_id"], b["node_id"]);
        assert_eq!(a["data"], b["data"]);
    }
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn timeout_never_replaces_outputs_of_evaluating_commands() {
    let temporary = TemporaryDirectory::new();
    let source = temporary.path("source.morph");
    let request = temporary.path("build.json");
    let edit = temporary.path("edit.json");
    let ghx = temporary.path("scalar.ghx");
    let project_destination = temporary.path("destination.morph");
    let stl_destination = temporary.path("destination.stl");
    save_graph(&source, mesh_graph(true));
    fs::write(&request, include_bytes!("../examples/interop/ai-add.json")).unwrap();
    fs::write(&edit, br#"{"api_version":1,"edits":[]}"#).unwrap();
    fs::write(&ghx, include_bytes!("../examples/interop/scalar-point.ghx")).unwrap();
    let original = fs::read(&source).unwrap();
    let sentinel = b"existing destination";
    fs::write(&project_destination, sentinel).unwrap();
    fs::write(&stl_destination, sentinel).unwrap();

    for (command, mut paths) in [
        ("diagnose", vec![source.as_path()]),
        (
            "build",
            vec![request.as_path(), project_destination.as_path()],
        ),
        (
            "apply",
            vec![
                source.as_path(),
                edit.as_path(),
                project_destination.as_path(),
            ],
        ),
        (
            "apply",
            vec![source.as_path(), edit.as_path(), source.as_path()],
        ),
        (
            "export-stl",
            vec![source.as_path(), stl_destination.as_path()],
        ),
        (
            "convert-ghx",
            vec![ghx.as_path(), project_destination.as_path()],
        ),
    ] {
        paths.extend([Path::new("--timeout-ms"), Path::new("0")]);
        let error = failed(command, &paths);
        assert_eq!(error["code"], "evaluation_timeout", "{command}: {error}");
        assert!(error["diagnostics"].is_object());
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(&project_destination).unwrap(), sentinel);
        assert_eq!(fs::read(&stl_destination).unwrap(), sentinel);
    }

    let (output, response) = invoke(
        "validate",
        &[&source, Path::new("--timeout-ms"), Path::new("0")],
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(response["error"]["code"], "usage");
}

fn utf16_le_request(document: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xfe];
    bytes.extend(
        std::str::from_utf8(document)
            .unwrap()
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    bytes
}

#[test]
fn bom_build_accepts_utf8_and_never_rewrites_rejected_outputs() {
    let dir = TemporaryDirectory::new();
    let request = dir.path("日本語の 設計リクエスト.json");
    let output = dir.path("出力.morph");
    let document = include_bytes!("../examples/interop/ai-add.json");
    let prefix = b"\xef\xbb\xbf";
    let mut bytes = [prefix.as_slice(), document.as_slice()].concat();
    bytes.resize(1024 * 1024, b' ');
    fs::write(&request, &bytes).unwrap();
    let built = successful("build", &[&request, &output]);
    assert!(!built["evaluation"]["nodes"].as_array().unwrap().is_empty());
    assert_eq!(fs::read(&request).unwrap(), bytes);
    let original = fs::read(&output).unwrap();

    bytes.push(b' ');
    fs::write(&request, &bytes).unwrap();
    assert_eq!(
        failed("build", &[&request, &output])["code"],
        "request_size"
    );
    assert_eq!(fs::read(&output).unwrap(), original);
    assert_eq!(fs::read(&request).unwrap(), bytes);

    for rejected in [
        utf16_le_request(document),
        [prefix.as_slice(), prefix.as_slice(), document.as_slice()].concat(),
    ] {
        fs::write(&request, &rejected).unwrap();
        assert_eq!(
            failed("build", &[&request, &output])["code"],
            "invalid_request"
        );
        assert_eq!(fs::read(&output).unwrap(), original);
        assert_eq!(fs::read(&request).unwrap(), rejected);
    }
}

#[test]
fn bom_vector_cpu_accepts_utf8_but_preserves_the_original_size_limit() {
    let dir = TemporaryDirectory::new();
    let request = dir.path("日本語の ベクトル入力.json");
    let cpu = Path::new("cpu");
    let document = br#"{"lhs":[[1,2,3]],"rhs":[[4,5,6]]}"#;
    let prefix = b"\xef\xbb\xbf";
    let mut bytes = [prefix.as_slice(), document.as_slice()].concat();
    bytes.resize(1024 * 1024, b' ');
    fs::write(&request, &bytes).unwrap();
    let computed = successful("vector-add", &[&request, cpu]);
    assert_eq!(computed["values"], json!([[5.0, 7.0, 9.0]]));
    assert_eq!(fs::read(&request).unwrap(), bytes);

    bytes.push(b' ');
    fs::write(&request, &bytes).unwrap();
    assert_eq!(
        failed("vector-add", &[&request, cpu])["code"],
        "request_size"
    );
    assert_eq!(fs::read(&request).unwrap(), bytes);

    let utf16 = utf16_le_request(document);
    fs::write(&request, &utf16).unwrap();
    assert_eq!(
        failed("vector-add", &[&request, cpu])["code"],
        "invalid_request"
    );
    assert_eq!(fs::read(&request).unwrap(), utf16);
}

#[test]
fn console_vector_add_accepts_batch_and_rejects_invalid_input() {
    let dir = TemporaryDirectory::new();
    let request = dir.path("vectors.json");
    let cpu = Path::new("cpu");
    fs::write(
        &request,
        r#"{"lhs":[[1,2,-3],[-0.0,0,8]],"rhs":[[4,-2,5],[-0.0,2,0]]}"#,
    )
    .unwrap();
    let result = successful("vector-add", &[&request, cpu]);
    assert_eq!(result["requested_mode"], "cpu");
    assert_eq!(result["backend"], "cpu");
    let values = result["values"].as_array().unwrap();
    assert_eq!(values[0], json!([5.0, 0.0, 2.0]));
    assert!(values[1][0].as_f64().unwrap().is_sign_negative());
    assert!(result["adapter"].is_null());

    fs::write(&request, r#"{"lhs":[[1,2,3]],"rhs":[]}"#).unwrap();
    let error = failed("vector-add", &[&request, cpu]);
    assert_eq!(error["code"], "vector_length_mismatch");

    fs::write(&request, r#"{"lhs":[],"rhs":[]}"#).unwrap();
    let empty = successful("vector-add", &[&request, Path::new("gpu")]);
    assert_eq!(empty["values"], json!([]));
    assert_eq!(empty["requested_mode"], "gpu");
    assert_eq!(empty["backend"], "cpu");
    assert!(empty["adapter"].is_null());
}

#[test]
fn torsion_refuses_only_the_projected_nondifferentiable_knots_in_a_real_saved_graph() {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/normalized-knot-torsion.morph");
    let before = fs::read(&source).unwrap();
    let validation = successful("validate", &[&source]);
    assert_eq!(validation["project"]["node_count"], 42);
    let error = failed("evaluate", &[&source]);
    assert_eq!(error["code"], "evaluation_failed");
    let failures = error["diagnostics"]["root_failures"].as_array().unwrap();
    let mut actual = failures
        .iter()
        .map(|failure| {
            assert_eq!(failure["node"]["kind"], "curve_torsion");
            assert!(
                failure["message"]
                    .as_str()
                    .unwrap()
                    .contains("3階までの導関数の連続性を確認できない")
            );
            failure["node"]["id"].as_u64().unwrap()
        })
        .collect::<Vec<_>>();
    actual.sort_unstable();
    // Each neighboring control must remain finite in its own span.
    assert_eq!(actual, [37, 41]);
    assert_eq!(fs::read(source).unwrap(), before);
}

fn failed_gui_startup_probe(profile: &Path, report: &Path) {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    // The report failure occurs before eframe enters its event loop.
    // Isolate the profile and never terminate another user's process.
    let mut child = Command::new(env!("CARGO_BIN_EXE_NODES3D"))
        .arg("--startup-probe")
        .arg(report)
        .env("LOCALAPPDATA", profile)
        .env("XDG_DATA_HOME", profile)
        .current_dir(profile.parent().unwrap())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert_eq!(status.code(), Some(1), "unexpected startup exit: {status}");
            return;
        }
        if start.elapsed() >= Duration::from_secs(15) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("startup probe did not exit after report initialization failure");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn gui_startup_report_init_failure_is_bounded_and_preserves_user_data() {
    let temporary = TemporaryDirectory::new();
    let profile = temporary.path("日本語 profile");
    let data = profile.join(if cfg!(target_os = "windows") {
        "NODES"
    } else {
        "morphlet"
    });
    let missing_report = temporary.path("missing parent").join("probe.log");
    failed_gui_startup_probe(&profile, &missing_report);
    let log = data.join("startup-error.log");
    assert!(
        fs::read_to_string(&log)
            .unwrap()
            .contains("Cannot create startup report")
    );
    assert!(!missing_report.exists());
    assert!(!data.join("settings.txt").exists());

    let report = temporary.path("existing.log");
    fs::write(&report, b"previous evidence").unwrap();
    let settings = data.join("settings.txt");
    let recovery = data.join("recovery.morph");
    let favorites = data.join("favorites.json");
    let corrupt = [0xff, 0xfe, 0x80, 0x00];
    fs::write(&settings, corrupt).unwrap();
    fs::write(&recovery, b"recovery sentinel").unwrap();
    fs::write(&favorites, b"favorites sentinel").unwrap();

    failed_gui_startup_probe(&profile, &report);
    assert_eq!(fs::read(&report).unwrap(), b"previous evidence");
    assert_eq!(fs::read(settings).unwrap(), corrupt);
    assert_eq!(fs::read(recovery).unwrap(), b"recovery sentinel");
    assert_eq!(fs::read(favorites).unwrap(), b"favorites sentinel");
    assert!(
        fs::read_to_string(log)
            .unwrap()
            .contains("Cannot create startup report")
    );
}

// Exercise the same public Path boundaries from a real CLI process and a
// material import, not an independent imitation of the production path code.
#[test]
fn unicode_space_and_long_paths_preserve_project_asset_and_output() {
    let temp = TemporaryDirectory::new();
    let ordinary = temp.path("設計 🧩　（Ａ） data");
    fs::create_dir(&ordinary).unwrap();
    let mut long = ordinary.clone();
    for _ in 0..5 {
        long.push(format!("素材 🧩 {}", "x".repeat(65)));
    }
    fs::create_dir_all(&long).unwrap();
    #[cfg(windows)]
    assert!(long.to_str().unwrap().encode_utf16().count() > 260);

    for directory in [ordinary, long] {
        let project_path = directory.join("作品 🧩　（Ａ） data.morph");
        let asset_path = directory.join("素材 🧩　（Ａ） data.OBJ");
        let output_path = directory.join("出力 🧩　（Ａ） data.STL");
        let mut project = Project::new("path fixture", mesh_graph(true));
        persistence::save(&project_path, &project).unwrap();
        assert_eq!(persistence::load(&project_path).unwrap(), project);
        let original = fs::read(&project_path).unwrap();
        project.name = "更新 🧩".into();
        persistence::save_with_backup(&project_path, &project).unwrap();
        assert_eq!(persistence::load(&project_path).unwrap(), project);
        let backup = directory
            .join(".nodes-backups")
            .join(project_path.file_name().unwrap())
            .join("previous.morph");
        assert_eq!(fs::read(backup).unwrap(), original);
        assert_eq!(
            successful("validate", &[&project_path])["project"]["name"],
            project.name
        );

        fs::write(&asset_path, b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let asset = nodes::import::read_file(asset_path.to_str().unwrap(), &|| false).unwrap();
        assert_eq!(asset.vertices.len(), 3);
        assert_eq!(asset.triangles.len(), 1);
        let report = successful("export-stl", &[&project_path, &output_path]);
        assert_eq!(report["triangles"], 12);
        let mesh = nodes::import::read_file(output_path.to_str().unwrap(), &|| false).unwrap();
        assert_eq!(mesh.triangles.len(), 12);
        assert_eq!(fs::read(&output_path).unwrap().len(), 84 + 50 * 12);
        assert_eq!(persistence::load(&project_path).unwrap(), project);
    }
}

// A directory's Windows READONLY attribute is not a write-denying ACL.
// Deny only create-file/create-directory rights on a freshly owned child,
// without inheritance or recursion, then restore even if an assertion fails.
#[cfg(windows)]
struct WindowsDirectoryWriteDeny<'a>(&'a Path);

#[cfg(windows)]
impl Drop for WindowsDirectoryWriteDeny<'_> {
    fn drop(&mut self) {
        match Command::new("icacls.exe")
            .arg(self.0)
            .args(["/remove:d", "*S-1-1-0"])
            .output()
        {
            Ok(output) if output.status.success() => {}
            result => eprintln!("Could not restore fixture directory ACL: {result:?}"),
        }
    }
}

#[cfg(windows)]
#[test]
fn windows_acl_denied_directory_allows_reads_but_refuses_save_and_export() {
    let temp = TemporaryDirectory::new();
    let folder = temp.path("読み取り専用 🧩 data");
    fs::create_dir(&folder).unwrap();
    let project_path = folder.join("作品.morph");
    let asset_path = folder.join("素材.obj");
    let existing_output = folder.join("出力.stl");
    let new_output = folder.join("新規.stl");
    let mut project = Project::new("original", mesh_graph(true));
    persistence::save(&project_path, &project).unwrap();
    fs::write(&asset_path, b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    successful("export-stl", &[&project_path, &existing_output]);
    let original = fs::read(&project_path).unwrap();
    let original_output = fs::read(&existing_output).unwrap();

    let deny = WindowsDirectoryWriteDeny(&folder);
    let output = Command::new("icacls.exe")
        .arg(&folder)
        .args(["/deny", "*S-1-1-0:(WD,AD)"])
        .output()
        .unwrap();
    assert!(output.status.success(), "icacls deny failed: {output:?}");
    let probe = folder.join("permission-probe");
    let error = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(persistence::load(&project_path).unwrap(), project);
    successful("validate", &[&project_path]);
    let mesh = nodes::import::read_file(asset_path.to_str().unwrap(), &|| false).unwrap();
    assert_eq!(mesh.triangles.len(), 1);

    project.name = "must not overwrite".into();
    assert!(persistence::save_with_backup(&project_path, &project).is_err());
    assert!(persistence::save(&folder.join("新規.morph"), &project).is_err());
    failed("export-stl", &[&project_path, &existing_output]);
    failed("export-stl", &[&project_path, &new_output]);
    assert_eq!(fs::read(&project_path).unwrap(), original);
    assert_eq!(fs::read(&existing_output).unwrap(), original_output);
    assert!(!new_output.exists());
    assert!(!folder.join("新規.morph").exists());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);

    drop(deny);
    // Prove restoration rather than silently leaving an inaccessible fixture.
    fs::write(&probe, b"restored").unwrap();
    fs::remove_file(probe).unwrap();
}

#[test]
fn japanese_table_cli_roundtrip_and_fixed_graph() {
    let temporary = TemporaryDirectory::new();
    let csv = temporary.path("測定.csv");
    let xlsx = temporary.path("測定.xlsx");
    let json = temporary.path("測定.json");
    let morph = temporary.path("測定.morph");
    let tree = temporary.path("tree.json");
    let restored = temporary.path("restored.morph");
    let again = temporary.path("again.json");
    let report = temporary.path("report.xlsx");
    fs::write(&csv, "\u{feff}名前,値,欠損\r\n試料,12.5,\r\n").unwrap();
    let original = fs::read(&csv).unwrap();

    successful("table-convert", &[&csv, &xlsx]);
    successful("table-convert", &[&xlsx, &json]);
    let projected = successful("table-import-skip-text", &[&json, &morph]);
    assert_eq!(projected["missing"], 1);
    assert_eq!(projected["skipped_paths"].as_array().unwrap().len(), 4);
    assert_eq!(projected["fixed_snapshot"], true);
    let id_string = projected["node_id"].as_u64().unwrap().to_string();
    let id = Path::new(&id_string);
    successful("tree-export", &[&morph, id, &tree]);
    successful("tree-import", &[&tree, &restored]);
    successful("tree-export", &[&restored, Path::new("0"), &again]);
    assert_eq!(fs::read(&tree).unwrap(), fs::read(&again).unwrap());
    successful("table-export", &[&restored, Path::new("0"), &report]);
    assert_eq!(fs::read(&csv).unwrap(), original);
    assert!(failed("table-import", &[&csv, &morph])["code"].is_string());
    assert!(failed("table-convert", &[&csv, &csv])["code"].is_string());
    assert_eq!(fs::read(&csv).unwrap(), original);
}
