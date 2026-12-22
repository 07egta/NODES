//! A closed transported rational prism must not lose its analytic volume
//! merely because the midpoint used to select its integration chart rounds.
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

const PROJECT: &[u8] = include_bytes!("fixtures/wide-closed-cylinder-compound.morph");

fn cli(subcommand: &str, paths: &[&Path]) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nodes-cli"));
    command
        .env("RAYON_NUM_THREADS", "1")
        .arg(subcommand)
        .args(paths);
    if matches!(subcommand, "evaluate" | "apply") {
        command.args(["--timeout-ms", "45000"]);
    }
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{subcommand}: {}",
        String::from_utf8_lossy(&result.stdout)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

fn volumes(project: &Path) -> [f64; 3] {
    let receipt = cli("evaluate", &[project]);
    let nodes = receipt["result"]["evaluation"]["nodes"].as_array().unwrap();
    let value = |id| &nodes.iter().find(|row| row["node_id"] == id).unwrap()["data"]["preview"][0];
    assert_eq!(value(3)["closed"], true);
    assert_eq!(value(3)["faces"], 8);
    [4, 5, 6].map(|id| value(id)["value"].as_f64().unwrap())
}

#[test]
fn shifted_round_prisms_remain_precise_at_rounding_sensitive_offsets() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stamp = format!(
        "{stamp}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let dir = std::env::temp_dir().join(format!(
        "nodes-brep-rounded-chart-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir(&dir).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let dir = Cleanup(dir);
    let edits = dir.0.join("noop.json");
    fs::write(&edits, br#"{"api_version":1,"edits":[]}"#).unwrap();
    let analytic = 500. * std::f64::consts::PI;
    for [left, right] in [
        [-512., 512.],
        [-16384., 16384.],
        [-65536., 512.],
        [-65536., 65536.],
    ] {
        let mut fixture: Value = serde_json::from_slice(PROJECT).unwrap();
        let nodes = fixture["graph"]["nodes"].as_array_mut().unwrap();
        for (id, x) in [(1, left), (2, right)] {
            nodes.iter_mut().find(|n| n["id"] == id).unwrap()["params"]["x"] = Value::from(x);
        }
        let src = dir.0.join(format!("{left}-{right}.morph"));
        let saved = dir.0.join(format!("{left}-{right}.saved.morph"));
        let bytes = serde_json::to_vec_pretty(&fixture).unwrap();
        fs::write(&src, &bytes).unwrap();
        let [a, b, total] = volumes(&src);
        assert!(
            (a + b - total).abs() < 3e-8,
            "{left}, {right}: {a}, {b}, {total}"
        );
        assert!(
            (a - analytic / 2.).abs() < 3e-8,
            "{left}, {right}: left {a}"
        );
        assert!(
            (b - analytic / 2.).abs() < 3e-8,
            "{left}, {right}: right {b}"
        );
        assert!((total - analytic).abs() < 3e-8, "{left}, {right}: {total}");
        cli("apply", &[&src, &edits, &saved]);
        assert_eq!(
            volumes(&saved).map(f64::to_bits),
            [a, b, total].map(f64::to_bits)
        );
        assert_eq!(
            cli("diff-content", &[&src, &saved])["result"]["changed"],
            false
        );
        assert_eq!(fs::read(&src).unwrap(), bytes);
    }
}
