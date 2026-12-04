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
fn accepted_short_clock_has_certified_scalar_in_both_directions() {
    let tick = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let dir = Scratch(std::env::temp_dir().join(format!(
        "nodes-adjacent-end-knots-{}-{}",
        std::process::id(),
        tick.as_nanos()
    )));
    fs::create_dir(&dir.0).unwrap();
    let source = dir.0.join("end-trim.morph");
    let edits = dir.0.join("noop.json");
    let saved = dir.0.join("reopen.morph");
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();
    for (weight_exp, span_exp, ratio, z) in
        [(19, 8, 1., 0.), (13, 12, 1.5, 65_536.), (19, 12, 1.5, 0.)]
    {
        let mut shape: Value = serde_json::from_slice(include_bytes!(
            "fixtures/r25-dyadic-circle-forward-reverse.morph"
        ))
        .unwrap();
        let a = 2f64.powi(-weight_exp);
        let t = [1. - a * ratio, 1. - a / 16.];
        for node in shape["graph"]["nodes"].as_array_mut().unwrap() {
            let id = node["id"].as_u64().unwrap();
            if node["kind"] == "point" {
                node["params"]["z"] = serde_json::json!(z);
            }
            match id {
                5..=7 => {
                    node["params"]["value"] =
                        serde_json::json!([5., 4. * a, 5. * a * a][(id - 5) as usize])
                }
                10..=12 => node["params"]["value"] = serde_json::json!(1. - 2f64.powi(-span_exp)),
                13..=15 => node["params"]["value"] = serde_json::json!(1.),
                30 => {
                    node["params"]["start"] = serde_json::json!(t[0]);
                    node["params"]["end"] = serde_json::json!(t[1]);
                }
                _ => {}
            }
        }
        let theta = |v: f64| {
            let (u, v) = (1. - v, a * v);
            (30. * u * v + 24. * v * v).atan2(25. * u * u + 40. * u * v + 7. * v * v)
        };
        let expected = 25. * (theta(t[1]) - theta(t[0]));
        let bytes = serde_json::to_vec(&shape).unwrap();
        fs::write(&source, &bytes).unwrap();
        let actual = lengths(&cli("evaluate", &[&source]));
        assert_eq!(actual[0].to_bits(), actual[1].to_bits(), "{actual:?}");
        assert!(
            actual.iter().all(|v| (*v - expected).abs() < 5.1e-10),
            "{actual:?} vs {expected}"
        );
        if saved.exists() {
            fs::remove_file(&saved).unwrap();
        }
        cli("apply", &[&source, &edits, &saved]);
        assert_eq!(
            lengths(&cli("evaluate", &[&saved])).map(f64::to_bits),
            actual.map(f64::to_bits)
        );
        assert_eq!(
            cli("diff-content", &[&source, &saved])["result"]["changed"],
            false
        );
        assert_eq!(fs::read(&source).unwrap(), bytes);
    }
}
