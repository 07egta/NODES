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

#[test]
fn weighted_near_retrace_survives_both_ends_of_shifted_knots() {
    let tick = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let dir = Scratch(std::env::temp_dir().join(format!(
        "nodes-near-retrace-{}-{}",
        std::process::id(),
        tick.as_nanos()
    )));
    fs::create_dir(&dir.0).unwrap();
    let source = dir.0.join("retrace.morph");
    let edits = dir.0.join("noop.json");
    let saved = dir.0.join("reopened.morph");
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();
    let base: Value = serde_json::from_slice(include_bytes!(
        "fixtures/r25-dyadic-circle-forward-reverse.morph"
    ))
    .unwrap();
    for (lift, expected) in [
        (0., 6.399_999_995_017_036),
        (1. / 32., 6.400_008_133_024_068),
    ] {
        for permute in [false, true] {
            let mut shape = base.clone();
            let nodes = shape["graph"]["nodes"].as_array_mut().unwrap();
            for node in nodes {
                let id = node["id"].as_u64().unwrap();
                match id {
                    0..=2 => {
                        let [x, y, z] = [[0., 0., 0.], [12., 0., 0.], [0., lift, 0.]][id as usize];
                        let [x, y, z] = if permute { [-y, z, x] } else { [x, y, z] };
                        node["params"] = serde_json::json!({"x":x,"y":y,"z":z});
                    }
                    5..=7 => {
                        node["params"]["value"] = serde_json::json!(
                            [2f64.powi(-38), 1., 2f64.powi(-30)][(id - 5) as usize]
                        )
                    }
                    30 => {
                        node["params"]["start"] = serde_json::json!(2f64.powi(-38));
                        node["params"]["end"] = serde_json::json!(1. - 2f64.powi(-29));
                    }
                    _ => {}
                }
            }
            let raw = serde_json::to_vec(&shape).unwrap();
            fs::write(&source, &raw).unwrap();
            let actual = lengths(&cli("evaluate", &[&source]));
            assert!(
                actual.iter().all(|v| (*v - expected).abs() < 5.1e-10),
                "{lift}/{permute}: {actual:?} vs {expected}"
            );
            if saved.exists() {
                fs::remove_file(&saved).unwrap();
            }
            cli("apply", &[&source, &edits, &saved]);
            assert_eq!(
                lengths(&cli("evaluate", &[&saved])).map(f64::to_bits),
                actual.map(f64::to_bits)
            );
            assert_eq!(fs::read(&source).unwrap(), raw);
        }
    }
}

#[test]
fn two_nearby_end_knots_measure_without_parameter_cancellation() {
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
    let mut shape: Value = serde_json::from_slice(include_bytes!(
        "fixtures/r25-dyadic-circle-forward-reverse.morph"
    ))
    .unwrap();
    let a = 2f64.powi(-19);
    let t = [1. - a, 1. - a / 16.];
    for node in shape["graph"]["nodes"].as_array_mut().unwrap() {
        let id = node["id"].as_u64().unwrap();
        match id {
            5..=7 => {
                node["params"]["value"] =
                    serde_json::json!([5., 4. * a, 5. * a * a][(id - 5) as usize])
            }
            10..=12 => node["params"]["value"] = serde_json::json!(1. - 2f64.powi(-18)),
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
    assert!(
        actual.iter().all(|v| (*v - expected).abs() < 5.1e-10),
        "{actual:?} vs {expected}"
    );
    cli("apply", &[&source, &edits, &saved]);
    assert_eq!(
        lengths(&cli("evaluate", &[&saved])).map(f64::to_bits),
        actual.map(f64::to_bits)
    );
    assert_eq!(fs::read(&source).unwrap(), bytes);
}
