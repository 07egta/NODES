//! End-to-end check for translation-sensitive native cylinder cuts.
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
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!(
            "nodes-translated-cut-{}-{nonce}",
            std::process::id()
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

fn model(radius: f64, z: f64) -> Value {
    let node = |id: u32, kind: &str, params: Value, inputs: Value| {
        json!({
            "id": id, "kind": kind, "name": kind, "position": [f64::from(id) * 150.0, 0.0],
            "params": params, "inputs": inputs, "preview": true
        })
    };
    let nodes = [
        node(
            0,
            "exact_box",
            json!({"width":10.0,"depth":10.0,"height":10.0}),
            json!({}),
        ),
        node(
            1,
            "exact_move",
            json!({"x":0.0,"y":0.0,"z":z}),
            json!({"brep":0}),
        ),
        node(
            2,
            "exact_cylinder",
            json!({"radius":radius,"height":20.0}),
            json!({}),
        ),
        node(
            3,
            "exact_move",
            json!({"x":0.0,"y":0.0,"z":z-5.0}),
            json!({"brep":2}),
        ),
        node(
            4,
            "exact_difference",
            json!({}),
            json!({"brep":1,"other":3}),
        ),
        node(5, "exact_volume", json!({}), json!({"brep":4})),
    ];
    json!({"schema_version":1,"name":"Thin corner cut","graph":{"next_id":6,"nodes":nodes}})
}

fn cli(command: &str, paths: &[&Path]) -> Value {
    let process = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .env("RAYON_NUM_THREADS", "1")
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    let json: Value = serde_json::from_slice(&process.stdout).unwrap();
    assert_eq!(json["ok"], process.status.success(), "{command}: {json}");
    json
}

fn preview(path: &Path) -> (Value, f64) {
    let json = cli("evaluate", &[path]);
    assert_eq!(json["ok"], true, "{json}");
    let nodes = json["result"]["evaluation"]["nodes"].as_array().unwrap();
    let preview = |id| &nodes.iter().find(|node| node["node_id"] == id).unwrap()["data"]["preview"];
    (preview(4).clone(), preview(5)[0]["value"].as_f64().unwrap())
}

#[test]
fn cut_keeps_four_tiny_corner_remnants_after_z_translation() {
    let scratch = Scratch::new();
    let actual = scratch.0.join("input.morph");
    let copy = scratch.0.join("copy.morph");
    let edits = scratch.0.join("noop.json");
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();

    // Independent high-precision integral: the four corner areas times the box height.
    let expected = 4.561118362955336e-5_f64;
    for z in [0.0, -2.0, 2.0, 2048.0] {
        let src = serde_json::to_vec(&model(7.07, z)).unwrap();
        fs::write(&actual, &src).unwrap();
        let (brep, volume) = preview(&actual);
        assert_eq!(brep[0]["closed"], true, "{brep}");
        assert_eq!(brep[0]["faces"], 20, "{brep}");
        assert!((volume - expected).abs() < 1e-8, "{z}: {volume}");
        assert_eq!(cli("apply", &[&actual, &edits, &copy])["ok"], true);
        let (reopened, reopened_volume) = preview(&copy);
        assert_eq!(reopened, brep);
        assert_eq!(reopened_volume.to_bits(), volume.to_bits());
    }
    fs::write(&actual, serde_json::to_vec(&model(7.08, 2.0)).unwrap()).unwrap();
    let covered = cli("evaluate", &[&actual]);
    assert_eq!(covered["ok"], false);
    let failures = covered["error"]["diagnostics"]["root_failures"]
        .as_array()
        .unwrap();
    assert!(
        failures.iter().any(|failure| {
            failure["node"]["id"] == 4
                && failure["message"]
                    .as_str()
                    .is_some_and(|msg| msg.contains("結果が空です"))
        }),
        "{covered}"
    );
}
