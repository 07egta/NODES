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
