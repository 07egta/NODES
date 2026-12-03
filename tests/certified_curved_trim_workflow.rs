use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn cli(command: &str, paths: &[&Path]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .env("RAYON_NUM_THREADS", "1")
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{command}: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
fn lengths(r: &Value) -> [f64; 2] {
    let nodes = r["result"]["evaluation"]["nodes"].as_array().unwrap();
    [27, 28].map(|id| {
        let node = nodes.iter().find(|n| n["node_id"] == id).unwrap();
        node["data"]["preview"][0]["value"].as_f64().unwrap()
    })
}
#[test]
fn weighted_circular_trim_keeps_length_after_reverse_and_reopen() {
    let tick = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let dir = Scratch(std::env::temp_dir().join(format!(
        "nodes-curved-length-{}-{}",
        std::process::id(),
        tick.as_nanos()
    )));
    fs::create_dir(&dir.0).unwrap();
    let source = dir.0.join("original.morph");
    let edits = dir.0.join("noop.json");
    let saved = dir.0.join("saved.morph");
    let bytes = include_bytes!("fixtures/r25-dyadic-circle-forward-reverse.morph");
    fs::write(&source, bytes).unwrap();
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();
    let first = lengths(&cli("evaluate", &[&source]));
    // With a=2^-18, u=a(1-t), v=t and θ=atan2(30uv+24v²,25u²+40uv+7v²),
    // the exact length is 25 times the change in θ. The knots are shifted.
    let theta = |t: f64| {
        let u = 2f64.powi(-18) * (1. - t);
        let v = t;
        (30. * u * v + 24. * v * v).atan2(25. * u * u + 40. * u * v + 7. * v * v)
    };
    let oracle = 25. * (theta(0.125) - theta(2f64.powi(-38)));
    assert!(
        first.iter().all(|x| (*x - oracle).abs() < 5.1e-10),
        "{first:?} vs {oracle}"
    );
    cli("apply", &[&source, &edits, &saved]);
    assert_eq!(
        lengths(&cli("evaluate", &[&saved])).map(f64::to_bits),
        first.map(f64::to_bits)
    );
    assert_eq!(fs::read(&source).unwrap(), bytes);
}
