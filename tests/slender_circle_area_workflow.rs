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
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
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

#[test]
fn open_sheet_centroids_match_analytic_values_after_save_and_reopen() {
    let scratch = Scratch::new();
    let input = scratch.0.join("centroids.morph");
    let saved = scratch.0.join("centroids-saved.morph");
    let edits = scratch.0.join("noop.json");
    let mut project: Value = serde_json::from_slice(include_bytes!(
        "fixtures/slender-circle-r16-reversed-translated.morph"
    ))
    .unwrap();
    let nodes = project["graph"]["nodes"].as_array_mut().unwrap();
    for (id, body) in [(17, 3), (18, 14)] {
        nodes.push(serde_json::json!({
            "id": id,
            "kind": "exact_centroid",
            "name": format!("面積重心 {id}"),
            "position": [1870, 180 * (id - 17)],
            "inputs": {"brep": body},
            "params": {},
            "preview": false
        }));
    }
    project["graph"]["next_id"] = Value::from(19);
    let original = serde_json::to_vec(&project).unwrap();
    fs::write(&input, &original).unwrap();
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();

    let centers = |path: &Path| {
        let result = cli("evaluate", &[path]);
        let nodes = result["result"]["evaluation"]["nodes"].as_array().unwrap();
        [17, 18].map(|id| {
            let node = nodes.iter().find(|node| node["node_id"] == id).unwrap();
            let preview = node["data"]["preview"].as_array().unwrap();
            assert_eq!(preview.len(), 1);
            assert_eq!(preview[0]["kind"], "point");
            [0, 1, 2].map(|axis| preview[0]["value"][axis].as_f64().unwrap())
        })
    };

    let radius: f64 = 16.;
    let half_chord: f64 = 4.;
    let angle = (half_chord / radius).asin();
    let area = radius * radius * (angle - angle.sin() * angle.cos());
    let center = [65536., -32768., 16384.];
    // Integrate x * 2*sqrt(r^2-x^2) over the segment to get (2/3)*half_chord^3.
    let cap_x = center[0] + (2. / 3.) * half_chord.powi(3) / area;
    let before = centers(&input);
    let expected_centers = [center, [cap_x, center[1], center[2]]];
    for (actual, expected) in before.into_iter().zip(expected_centers) {
        for (got, want) in actual.into_iter().zip(expected) {
            assert!((got - want).abs() < 1e-9, "{actual:?} vs {expected:?}");
        }
    }

    cli("apply", &[&input, &edits, &saved]);
    assert_eq!(
        centers(&saved).map(|p| p.map(f64::to_bits)),
        before.map(|p| p.map(f64::to_bits))
    );
    assert_eq!(
        cli("diff-content", &[&input, &saved])["result"]["changed"],
        false
    );
    assert_eq!(fs::read(&input).unwrap(), original);
}
