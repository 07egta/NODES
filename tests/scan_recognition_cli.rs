//! End-to-end JSON scan reporting, using the existing XYZ parser.
use nodes::surface_kernel::{ExactSurface, Surface};
use serde_json::Value;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("nodes-scan-{}-{stamp}.xyz", std::process::id()));
        let mut xyz = String::new();
        for i in 0..10 {
            for j in 0..10 {
                writeln!(
                    &mut xyz,
                    "{} {} {}",
                    i,
                    j,
                    ((i * 10 + j) as f64).sin() * 0.001
                )
                .unwrap();
            }
        }
        xyz.push_str("60 70 80\n");
        fs::write(&path, xyz).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
#[test]
fn console_recognizes_scan_and_returns_reconstructible_surface() {
    let fixture = Fixture::new();
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("recognize-scan")
        .arg(&fixture.0)
        .arg("0.02")
        .output()
        .unwrap();
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success(), "{response}");
    let result = &response["result"];
    assert_eq!(result["point_count"], 101);
    assert_eq!(result["unassigned_count"], 1);
    assert_eq!(result["confidence_is_probability"], false);
    assert_eq!(result["solids_completed"], false);
    let face = &result["faces"][0];
    assert_eq!(face["primitive"]["kind"], "plane");
    assert_eq!(face["inlier_count"], 100);
    assert!(face["residual"]["rms"].as_f64().unwrap() < 0.002);
    assert_eq!(face["residual"]["preview"].as_array().unwrap().len(), 8);
    let form: ExactSurface = serde_json::from_value(face["cad_support"].clone()).unwrap();
    let surface = Surface::from_exact_form(form).unwrap();
    assert!(surface.evaluate(0.5, 0.5).unwrap().point[2].abs() < 0.002);

    let invalid = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("recognize-scan")
        .arg(&fixture.0)
        .arg("NaN")
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(2));
    let cancelled = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("recognize-scan")
        .arg(&fixture.0)
        .arg("0.02")
        .args(["--timeout-ms", "0"])
        .output()
        .unwrap();
    assert_eq!(cancelled.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&cancelled.stdout).unwrap();
    assert_eq!(report["error"]["code"], "scan_timeout");
}
