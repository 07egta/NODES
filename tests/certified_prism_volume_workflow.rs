//! Actual graph volume reads carried rational geometry when the exact prism gate can prove it.
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let tick = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let path = std::env::temp_dir().join(format!(
            "nodes-certified-prism-{}-{}",
            std::process::id(),
            tick.as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn cli(command: &str, paths: &[&Path]) -> Value {
    let proc = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .env("RAYON_NUM_THREADS", "1")
        .arg(command)
        .args(paths)
        .args(["--timeout-ms", "30000"])
        .output()
        .unwrap();
    assert_eq!(
        proc.status.code(),
        Some(0),
        "{command}: {} {}",
        String::from_utf8_lossy(&proc.stdout),
        String::from_utf8_lossy(&proc.stderr)
    );
    let result: Value = serde_json::from_slice(&proc.stdout).unwrap();
    assert_eq!(result["ok"], true, "{result}");
    result
}
fn volume(report: &Value) -> f64 {
    let nodes = report["result"]["evaluation"]["nodes"].as_array().unwrap();
    let node = nodes.iter().find(|n| n["node_id"] == 2).unwrap();
    node["data"]["preview"][0]["value"].as_f64().unwrap()
}
#[test]
fn translated_brep_prism_volume_is_precise_after_saving_and_reopening() {
    let dir = Scratch::new();
    let project = dir.0.join("certified-prism.morph");
    let edits = dir.0.join("noop.json");
    let saved = dir.0.join("certified-prism-reopened.morph");
    let bytes = serde_json::to_vec(&serde_json::json!({
        "schema_version":1, "name":"Certified prism",
        "graph":{"nodes":[
            {"id":0,"kind":"exact_cylinder","name":"円柱","position":[0.,0.],
             "params":{"radius":1.,"height":2.},"inputs":{},"preview":false},
            {"id":1,"kind":"exact_move","name":"移動","position":[200.,0.],
             "params":{"x":10.,"y":-10.,"z":0.},"inputs":{"brep":0},"preview":false},
            {"id":2,"kind":"exact_volume","name":"体積","position":[400.,0.],
             "params":{},"inputs":{"brep":1},"preview":false}
        ],"next_id":3},"pan":[0.,0.],"zoom":1.
    }))
    .unwrap();
    fs::write(&project, &bytes).unwrap();
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();
    let measured = volume(&cli("evaluate", &[&project]));
    let oracle = 2.0 * std::f64::consts::PI;
    assert!((measured - oracle).abs() < 1e-9, "{measured} vs {oracle}");
    cli("apply", &[&project, &edits, &saved]);
    assert_eq!(
        volume(&cli("evaluate", &[&saved])).to_bits(),
        measured.to_bits()
    );
    assert_eq!(fs::read(&project).unwrap(), bytes);
}
