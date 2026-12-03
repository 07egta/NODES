//! Native evaluation must count time ticks in the active trim, not in its basis.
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
            "nodes-active-arc-{}-{}",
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
fn run(cmd: &str, paths: &[&Path], status: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .env("RAYON_NUM_THREADS", "1")
        .arg(cmd)
        .args(paths)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(status),
        "{cmd}: {} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn lengths(report: &Value) -> [f64; 2] {
    [27, 28].map(|id| {
        let nodes = report["result"]["evaluation"]["nodes"].as_array().unwrap();
        let node = nodes.iter().find(|n| n["node_id"] == id).unwrap();
        node["data"]["preview"][0]["value"].as_f64().unwrap()
    })
}

#[test]
fn an_unresolved_active_trim_refuses_without_replacing_a_saved_project() {
    let scratch = Scratch::new();
    let input = scratch.0.join("unit-short.morph");
    let saved = scratch.0.join("known-valid.morph");
    let edits = scratch.0.join("noop.json");
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();
    let plain = include_bytes!("fixtures/arc-active-trim-unit-plain64.morph");
    fs::write(&saved, plain).unwrap();
    let original = lengths(&run("evaluate", &[&saved], 0));
    for value in original {
        assert!((value - 1.978_906_202_137_435_3).abs() < 1e-10);
    }

    let fixtures: [&[u8]; 3] = [
        include_bytes!("fixtures/arc-active-trim-unit-short16.morph"),
        include_bytes!("fixtures/arc-active-trim-unit-short64.morph"),
        include_bytes!("fixtures/arc-active-trim-weak-short64.morph"),
    ];
    for bytes in fixtures {
        fs::write(&input, bytes).unwrap();
        run("validate", &[&input], 0);
        let refusal = run("evaluate", &[&input], 1);
        let errors = refusal["error"]["nodes"].as_array().unwrap();
        assert_eq!(errors.len(), 2);
        for id in [27, 28] {
            let error = errors.iter().find(|n| n["node_id"] == id).unwrap();
            assert!(error["message"].as_str().unwrap().contains("ノット区間"));
        }
        run("apply", &[&input, &edits, &saved], 1);
        assert_eq!(fs::read(&saved).unwrap(), plain);
        assert_eq!(fs::read(&input).unwrap(), bytes);
    }
}
