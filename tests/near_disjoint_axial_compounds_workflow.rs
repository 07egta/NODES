//! Exercises nearly separated native axial compounds through the real console workflow.
use serde_json::{Value, json};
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
        .arg("--timeout-ms")
        .arg("30000")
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
fn input([x, y, z]: [f64; 3], [dx, dy]: [f64; 2], reverse: bool) -> Value {
    let mut nodes = Vec::new();
    let mut add = |kind: &str, params: Value, inputs: Value, preview: bool| {
        let id = nodes.len();
        nodes.push(json!({"id":id,"kind":kind,"name":kind,"position":[id as f64*160.,0.],"params":params,"inputs":inputs,"preview":preview}));
        id
    };
    let mut parts = [0usize; 2];
    for (i, (radius, height)) in [(5., 10.), (3., 4.)].into_iter().enumerate() {
        let c = add(
            "exact_cylinder",
            json!({"radius":radius,"height":height}),
            json!({}),
            false,
        );
        parts[i] = add(
            "exact_move",
            json!({"x":x+dx*i as f64,"y":y+dy*i as f64,"z":z}),
            json!({"brep":c}),
            false,
        );
        add("exact_volume", json!({}), json!({"brep":parts[i]}), false);
    }
    if reverse {
        parts.swap(0, 1);
    }
    let united = add(
        "exact_union",
        json!({}),
        json!({"brep":parts[0],"other":parts[1]}),
        true,
    );
    add("exact_volume", json!({}), json!({"brep":united}), false);
    json!({"schema_version":1,"name":"Asymmetric closed cylinder compound","graph":{"nodes":nodes,"next_id":8},"pan":[0.,0.],"zoom":1.})
}
fn measures(doc: &Value) -> [f64; 3] {
    let nodes = doc["result"]["evaluation"]["nodes"].as_array().unwrap();
    let data = |id| &nodes.iter().find(|n| n["node_id"] == id).unwrap()["data"]["preview"][0];
    assert_eq!(data(6)["closed"], true);
    assert_eq!(data(6)["faces"], 8);
    let sizes = [2, 5, 7].map(|id| data(id)["value"].as_f64().unwrap());
    for (q, c) in sizes.into_iter().zip([250., 36., 286.]) {
        let expected = c * std::f64::consts::PI;
        assert!((q - expected).abs() < 1e-8, "{q:.14} vs {expected:.14}");
    }
    sizes
}
#[test]
fn near_disjoint_axial_compounds_measure_both_materials_after_reopen() {
    let tick = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let dir = Scratch(std::env::temp_dir().join(format!(
        "nodes-compound-volume-{}-{}",
        std::process::id(),
        tick.as_nanos()
    )));
    fs::create_dir(&dir.0).unwrap();
    let src = dir.0.join("start.morph");
    let saved = dir.0.join("reopen.morph");
    let edits = dir.0.join("noop.json");
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();
    let rotated = |degrees: f64| {
        let angle = degrees.to_radians();
        [8.1 * angle.cos(), 8.1 * angle.sin()]
    };
    for (xyz, delta) in [
        ([0., 0., 0.], [8.1, 0.]),
        ([0., 0., 0.], [5.7, 5.7]),
        ([0., 0., 0.], rotated(22.5)),
        ([0., 0., 0.], rotated(11.25)),
        ([65_536., -65_536., 32.], [8.1, 0.]),
        ([-65_536., 65_536., -64.], [5.7, 5.7]),
        ([65_536., -65_536., 32.], rotated(22.5)),
        ([-65_536., 65_536., -64.], rotated(11.25)),
        ([0., 0., 0.], [16., 0.]),
    ] {
        for reverse in [false, true] {
            let bytes = serde_json::to_vec(&input(xyz, delta, reverse)).unwrap();
            fs::write(&src, &bytes).unwrap();
            let first = measures(&cli("evaluate", &[&src]));
            if saved.exists() {
                fs::remove_file(&saved).unwrap();
            }
            cli("apply", &[&src, &edits, &saved]);
            assert_eq!(
                measures(&cli("evaluate", &[&saved])).map(f64::to_bits),
                first.map(f64::to_bits),
                "{xyz:?} + {delta:?}; reverse={reverse}"
            );
            assert_eq!(fs::read(&src).unwrap(), bytes);
        }
    }
}
