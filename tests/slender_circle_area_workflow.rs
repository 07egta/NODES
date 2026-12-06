//! Regression for a fine circular B-rep outline through native save and reopen.
use serde_json::Value;
use std::{
    fs,
    io::ErrorKind,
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
        let root = std::env::temp_dir();
        for index in 0..64 {
            let path = root.join(format!(
                "nodes-slender-cap-{}-{nonce}-{index}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("cannot create {path:?}: {error}"),
            }
        }
        panic!("64 names were already occupied for this test");
    }
}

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
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["ok"], true, "{command}");
    json
}

fn measure(path: &Path) -> [f64; 2] {
    let result = cli("evaluate", &[path]);
    let nodes = result["result"]["evaluation"]["nodes"].as_array().unwrap();
    [15, 16].map(|id| {
        let node = nodes.iter().find(|node| node["node_id"] == id).unwrap();
        node["data"]["preview"][0]["value"].as_f64().unwrap()
    })
}

#[test]
fn slender_circular_cap_has_analytic_area_after_save_and_reopen() {
    let scratch = Scratch::new();
    let input = scratch.0.join("input.morph");
    let saved = scratch.0.join("saved.morph");
    let edits = scratch.0.join("noop.json");
    let bytes = include_bytes!("fixtures/slender-circle-r16-reversed-translated.morph");
    fs::write(&input, bytes).unwrap();
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();

    // A circular segment is the sector minus the isosceles triangle. Its
    // half-angle follows from the 8 mm chord, independent of trim and meshing.
    let radius: f64 = 16.0;
    let half_chord: f64 = 4.0;
    let angle = (half_chord / radius).asin();
    let expected_disk = std::f64::consts::PI * radius * radius;
    let expected_cap = radius * radius * (angle - angle.sin() * angle.cos());
    let areas = measure(&input);
    assert!((areas[0] - expected_disk).abs() < 1.0e-8, "{areas:?}");
    assert!((areas[1] - expected_cap).abs() < 1.0e-8, "{areas:?}");

    cli("apply", &[&input, &edits, &saved]);
    assert_eq!(measure(&saved).map(f64::to_bits), areas.map(f64::to_bits));
    assert_eq!(
        cli("diff-content", &[&input, &saved])["result"]["changed"],
        false
    );
    assert_eq!(fs::read(&input).unwrap().as_slice(), bytes);
}
