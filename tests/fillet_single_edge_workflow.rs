//! Public CLI regression for the native closed-shell gates shared by fillets.
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let path = std::env::temp_dir().join(format!(
            "nodes-single-edge-fillet-{}-{}",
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

fn cli(command: &str, paths: &[&Path]) -> Value {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_nodes-cli"));
    cli.env("RAYON_NUM_THREADS", "1").arg(command).args(paths);
    if command == "evaluate" {
        cli.args(["--timeout-ms", "30000"]);
    }
    let result = cli.output().unwrap();
    assert!(
        result.status.success(),
        "{command}: {} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let v: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(v["ok"], true, "{v}");
    v
}

fn node(id: u64, kind: &str, params: Value, inputs: Value) -> Value {
    json!({
        "id": id, "kind": kind, "name": kind, "position": [200 * id, 0],
        "params": params, "inputs": inputs, "preview": false
    })
}

#[test]
fn selected_edge_fillets_keep_closed_topology_and_volume_after_reopen() {
    let temp = Scratch::new();
    let project = temp.0.join("single-edge-fillet.morph");
    let edits = temp.0.join("noop.json");
    let saved = temp.0.join("single-edge-fillet-saved.morph");
    let nodes = vec![
        node(
            0,
            "exact_box",
            json!({"width": 10., "depth": 10., "height": 10.}),
            json!({}),
        ),
        node(
            1,
            "exact_fillet",
            json!({"edge": 0, "radius": 1.}),
            json!({"brep": 0}),
        ),
        node(
            2,
            "exact_fillet_variable",
            json!({"edge": 0, "r0": 0.5, "r1": 1.}),
            json!({"brep": 0}),
        ),
        node(3, "exact_volume", json!({}), json!({"brep": 1})),
        node(4, "exact_volume", json!({}), json!({"brep": 2})),
    ];
    let bytes = serde_json::to_vec(&json!({
        "schema_version": 1, "name": "Single-edge fillets",
        "graph": {"nodes": nodes, "next_id": 5},
        "pan": [0., 0.], "zoom": 1.
    }))
    .unwrap();
    fs::write(&project, &bytes).unwrap();
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();
    cli("validate", &[&project]);
    let before = cli("evaluate", &[&project]);
    cli("apply", &[&project, &edits, &saved]);
    cli("validate", &[&saved]);
    let reopened = cli("evaluate", &[&saved]);
    assert_eq!(fs::read(project).unwrap(), bytes);

    let find = |result: &Value, id| {
        result["result"]["evaluation"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["node_id"] == id)
            .unwrap()
            .clone()
    };
    for id in 1..=4_u64 {
        let a = find(&before, id);
        let b = find(&reopened, id);
        assert_eq!(a["data"], b["data"], "node {id}");
    }
    for id in [1, 2] {
        let v = find(&before, id);
        let p = &v["data"]["preview"][0];
        assert_eq!(p["kind"], "brep");
        assert_eq!(p["closed"], true);
        assert_eq!(p["faces"], 7);
    }
    // The missing cross-sectional area is a square minus a quarter disk.
    // A linear radius uses the average of r² over its edge.
    let missing = 10. * (1. - std::f64::consts::FRAC_PI_4);
    for (id, avg_r2) in [(3, 1.), (4, (0.25 + 0.5 + 1.) / 3.)] {
        let v = find(&before, id);
        let p = &v["data"]["preview"][0];
        let volume = p["value"].as_f64().unwrap();
        let analytic = 1000. - missing * avg_r2;
        assert!(
            (volume - analytic).abs() < 0.005,
            "node {id}: {volume} vs {analytic}"
        );
    }
}
