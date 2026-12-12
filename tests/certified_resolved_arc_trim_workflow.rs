//! The resolved trim's scalar certificate is independent of its inverse arc table.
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
            "nodes-certified-trim-{}-{}",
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
fn cli(command: &str, paths: &[&Path], status: i32) -> Value {
    let p = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .env("RAYON_NUM_THREADS", "1")
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    assert_eq!(
        p.status.code(),
        Some(status),
        "{command}: {} {}",
        String::from_utf8_lossy(&p.stdout),
        String::from_utf8_lossy(&p.stderr)
    );
    serde_json::from_slice(&p.stdout).unwrap()
}
fn values(r: &Value) -> [f64; 2] {
    let nodes = r["result"]["evaluation"]["nodes"].as_array().unwrap();
    [27, 28].map(|i| {
        let n = nodes.iter().find(|n| n["node_id"] == i).unwrap();
        n["data"]["preview"][0]["value"].as_f64().unwrap()
    })
}
#[test]
fn resolved_shifted_trim_saves_its_scalar_without_inventing_inverse_points() {
    let d = Scratch::new();
    let input = d.0.join("resolved.morph");
    let inverse = d.0.join("inverse.morph");
    let saved = d.0.join("saved.morph");
    let edits = d.0.join("noop.json");
    let bytes = include_bytes!("fixtures/curve-scalar-trim-resolved.morph");
    fs::write(&input, bytes).unwrap();
    fs::write(
        &inverse,
        include_bytes!("fixtures/curve-scalar-trim-inverse-still-refused.morph"),
    )
    .unwrap();
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();
    let measured = values(&cli("evaluate", &[&input], 0));
    assert_eq!(measured[0].to_bits(), measured[1].to_bits());
    let geometric_oracle = 62.975_755_015_217_63_f64;
    assert!(
        measured
            .iter()
            .all(|x| (x - geometric_oracle).abs() < 5.1e-10)
    );
    cli("apply", &[&input, &edits, &saved], 0);
    assert_eq!(
        values(&cli("evaluate", &[&saved], 0)).map(f64::to_bits),
        measured.map(f64::to_bits)
    );
    assert_eq!(
        cli("diff-content", &[&input, &saved], 0)["result"]["changed"],
        false
    );
    let prior = fs::read(&saved).unwrap();
    let failure = cli("apply", &[&inverse, &edits, &saved], 1);
    let errors = failure["error"]["nodes"].as_array().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["node_id"], 29);
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("収束しません")
    );
    assert_eq!(fs::read(&saved).unwrap(), prior);
    assert_eq!(fs::read(&input).unwrap(), bytes);
}
