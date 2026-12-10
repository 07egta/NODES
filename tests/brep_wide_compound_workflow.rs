//! End-to-end test in the default Cargo member, exercised by ordinary product CI.
use serde_json::Value as Json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const PROJECT: &[u8] = include_bytes!("fixtures/wide-closed-cylinder-compound.morph");

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let path = std::env::temp_dir().join(format!(
            "nodes-wide-compound-{}-{}",
            std::process::id(),
            now.as_nanos()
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

fn run(command: &str, args: &[&Path]) -> Json {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_nodes-cli"));
    cli.arg(command).args(args);
    if command == "evaluate" {
        cli.args(["--timeout-ms", "45000"]);
    }
    let output = cli.output().unwrap();
    assert!(
        output.status.success(),
        "{command}: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["ok"], true, "{json}");
    json
}

fn output(nodes: &[Json], id: u64) -> &Json {
    &nodes.iter().find(|n| n["node_id"] == id).unwrap()["data"]["preview"][0]
}

#[test]
fn wide_closed_cylinder_compound_keeps_total_volume_after_reopen() {
    let scratch = Scratch::new();
    let start = scratch.0.join("wide-closed-cylinder-compound.morph");
    let edits = scratch.0.join("unchanged.json");
    let saved = scratch.0.join("reopened.morph");
    fs::write(&start, PROJECT).unwrap();
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();
    run("validate", &[&start]);

    let before = run("evaluate", &[&start]);
    run("apply", &[&start, &edits, &saved]);
    run("validate", &[&saved]);
    let after = run("evaluate", &[&saved]);
    assert_eq!(fs::read(&start).unwrap(), PROJECT);
    let nodes = before["result"]["evaluation"]["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 9);
    let reopened = after["result"]["evaluation"]["nodes"].as_array().unwrap();
    assert_eq!(reopened.len(), nodes.len());
    for (old, new) in nodes.iter().zip(reopened) {
        for key in ["node_id", "kind", "disabled", "data"] {
            assert_eq!(
                old[key], new[key],
                "node {} changed field {key}",
                old["node_id"]
            );
        }
    }

    let compound = output(nodes, 3);
    assert_eq!(compound["kind"], "brep");
    assert_eq!(compound["closed"], true);
    assert_eq!(compound["faces"], 8);
    let vol = |i| output(nodes, i)["value"].as_f64().unwrap();
    let parts = vol(4) + vol(5);
    let total = vol(6);
    // Compare operands measured by the same kernel and an independent analytic
    // bound so the test cannot pass just by undercounting all bodies.
    let analytic = 500. * std::f64::consts::PI;
    assert!((parts - analytic).abs() <= analytic * 5e-4, "{parts}");
    assert!(
        (total - parts).abs() <= parts * 1e-5,
        "compound {total:.15e} mm³; parts {parts:.15e} mm³"
    );
    let centre = output(nodes, 7)["value"].as_array().unwrap();
    for (got, want) in centre.iter().zip([0., 0., 5.]) {
        assert!((got.as_f64().unwrap() - want).abs() < 1e-3, "{centre:?}");
    }
}
