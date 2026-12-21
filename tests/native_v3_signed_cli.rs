//! Opt-in V3 CLI process verification; depends on the separately staged CLI.
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{PortRef, list_item, native_file::NativePortProject};
use nodes::persistence::{Project, ports::native::save_copy};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

#[test]
fn real_v3_cli_routes_signed_endpoints_without_changing_the_source() {
    assert_signed_lanes(1.);
}

#[test]
fn real_v3_cli_reports_partial_lane_failure_without_dropping_success() {
    assert_signed_lanes(0.);
}

fn assert_signed_lanes(index: f64) {
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "nodes-native-v3-cli-{}-{nonce}",
        std::process::id()
    )));
    fs::create_dir(&scratch.0).unwrap();
    let path = scratch.0.join("符号付き形状.morph");
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let item = graph.add(NodeKind::ListItem, [120., 0.]).unwrap();
    graph
        .bake_node(
            source,
            &Tree {
                branches: BTreeMap::from([(
                    vec![8, 4],
                    vec![Value::Number(11.), Value::Number(12.), Value::Number(13.)],
                )]),
            },
        )
        .unwrap();
    let p = &mut graph.node_mut(item).unwrap().params;
    p.insert("index".into(), index);
    p.insert("wrap".into(), 0.);
    let mut doc = NativePortProject::from_legacy(Project::new("V3 CLI", graph)).unwrap();
    list_item::resize(&mut doc.graph, item, (0, 0), (1, 1)).unwrap();
    doc.graph
        .connect(PortRef::primary(source), item, "list")
        .unwrap();
    save_copy(&path, &doc).unwrap();
    let before = fs::read(&path).unwrap();
    let minus = list_item::port_id(-1).unwrap();
    let plus = list_item::port_id(1).unwrap();
    let receipt = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("port-evaluate-v3")
        .arg(&path)
        .arg(format!("{item}:{minus},{item}:{plus}"))
        .output()
        .unwrap();
    let partial = index == 0.;
    assert_eq!(
        receipt.status.code(),
        Some(i32::from(partial)),
        "stdout: {}; stderr: {}",
        String::from_utf8_lossy(&receipt.stdout),
        String::from_utf8_lossy(&receipt.stderr),
    );
    let summary: Json = serde_json::from_slice(&receipt.stdout).unwrap();
    assert_eq!(summary["command"], "port-evaluate-v3");
    assert_eq!(summary["ok"], !partial);
    let report = if partial {
        assert_eq!(summary["error"]["code"], "evaluation_failed");
        &summary["error"]["port_evaluation"]
    } else {
        &summary["result"]
    };
    let outputs = report["outputs"].as_array().unwrap();
    assert_eq!(outputs.len(), 2);
    let right = if partial { 12. } else { 13. };
    for (lane, (out, (port, value))) in outputs
        .iter()
        .zip([(minus, 11.), (plus, right)])
        .enumerate()
    {
        assert_eq!(
            out["endpoint"],
            json!({"node":item.to_string(),"port":port})
        );
        if partial && lane == 0 {
            assert_eq!(out["status"], "error");
        } else {
            assert_eq!(out["status"], "ok");
            assert_eq!(out["data"]["branch_preview"][0]["path"], json!([8, 4]));
            assert_eq!(out["data"]["preview"][0]["value"], value);
        }
    }
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
}

#[test]
fn real_v3_cli_locates_samples_beyond_the_branch_preview_limit() {
    use nodes::multi_port::PortProject;

    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "nodes-native-v3-preview-path-{}-{nonce}",
        std::process::id()
    )));
    fs::create_dir(&scratch.0).unwrap();

    let run = |path_digit: u32| {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let indices = graph.add(NodeKind::Number, [0., 120.]).unwrap();
        let item = graph.add(NodeKind::ListItem, [120., 0.]).unwrap();
        let mut branches = (1..=8)
            .map(|path| (vec![path], Vec::new()))
            .collect::<BTreeMap<_, _>>();
        branches.insert(
            vec![path_digit],
            (100..=110)
                .map(|value| Value::Number(f64::from(value)))
                .collect(),
        );
        graph.bake_node(source, &Tree { branches }).unwrap();
        graph
            .bake_node(
                indices,
                &Tree {
                    branches: BTreeMap::from([(
                        vec![0],
                        (0..10)
                            .map(|index| Value::Number(f64::from(index)))
                            .collect(),
                    )]),
                },
            )
            .unwrap();
        graph
            .node_mut(item)
            .unwrap()
            .params
            .insert("wrap".into(), 0.);
        let mut doc =
            NativePortProject::from_legacy(Project::new("V3 CLI branch preview", graph)).unwrap();
        assert!(list_item::resize(&mut doc.graph, item, (0, 0), (0, 1)).unwrap());
        doc.graph
            .connect(PortRef::primary(source), item, "list")
            .unwrap();
        doc.graph
            .connect(PortRef::primary(indices), item, "index")
            .unwrap();
        let path = scratch.0.join(format!("枝-{path_digit}.morph"));
        save_copy(&path, &doc).unwrap();
        let before = fs::read(&path).unwrap();
        let plus = list_item::port_id(1).unwrap();
        let receipt = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
            .arg("port-evaluate-v3")
            .arg(&path)
            .arg(format!("{item}:{plus}"))
            .output()
            .unwrap();
        assert!(
            receipt.status.success(),
            "stdout: {}; stderr: {}",
            String::from_utf8_lossy(&receipt.stdout),
            String::from_utf8_lossy(&receipt.stderr),
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        let report: Json = serde_json::from_slice(&receipt.stdout).unwrap();
        assert_eq!(report["ok"], true);
        assert_eq!(report["result"]["preview_limit_per_output"], 8);
        report["result"]["outputs"][0]["data"].clone()
    };
    for (path, data) in [(99, run(99)), (100, run(100))] {
        assert_eq!(data["branch_count"], 9);
        assert_eq!(data["empty_branches"], 8);
        assert_eq!(data["item_count"], 10);
        assert_eq!(data["branch_preview_truncated"], true);
        assert_eq!(data["preview_truncated"], true);
        let branch_preview = data["branch_preview"].as_array().unwrap();
        assert_eq!(branch_preview.len(), 8);
        assert!(
            branch_preview
                .iter()
                .all(|branch| branch["item_count"] == 0)
        );
        let preview = data["preview"].as_array().unwrap();
        assert_eq!(preview.len(), 8);
        let locations = data["preview_locations"]
            .as_array()
            .expect("V3 samples must retain their branch path beyond the branch preview");
        assert_eq!(locations.len(), preview.len());
        for (index, (sample, location)) in preview.iter().zip(locations).enumerate() {
            assert_eq!(sample["value"], (101 + index) as f64);
            assert_eq!(*location, json!({"path": [path], "item_index": index}));
        }
    }

    // The existing V2 command must not acquire the new V3 field.
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let old = PortProject::from_legacy(Project::new("V2 CLI control", graph))
        .unwrap()
        .encode()
        .unwrap();
    let path = scratch.0.join("従来.morph");
    fs::write(&path, &old).unwrap();
    let receipt = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("port-evaluate")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        receipt.status.success(),
        "{}",
        String::from_utf8_lossy(&receipt.stdout)
    );
    let report: Json = serde_json::from_slice(&receipt.stdout).unwrap();
    let data = &report["result"]["outputs"][0]["data"];
    assert_eq!(data["preview"][0]["value"], 1.0);
    assert!(data.get("preview_locations").is_none());
    assert_eq!(fs::read(&path).unwrap(), old);
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 3);
}
