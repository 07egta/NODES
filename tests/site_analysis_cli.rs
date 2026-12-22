//! Actual offline console export fixture for Windows and Linux.
use serde_json::Value;
use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn synthetic_site_exports_a_closed_stl() {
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
    let dir = std::env::temp_dir().join(format!("nodes-site-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let request = dir.join("plane.json");
    let output = dir.join("plane.stl");
    fs::write(
        &request,
        include_str!("../examples/site_analysis/plane.json"),
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("site-analysis")
        .arg(&request)
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    let json: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(json["result"]["triangles"], 20);
    assert_eq!(json["result"]["missing_cells"], 0);
    assert_eq!(json["result"]["printability_verified"], false);
    assert_eq!(json["result"]["stl_max_vertex_rounding_mm"], 0.);
    assert_eq!(json["result"]["stl_signed_volume_mm3"], 5000.);
    let data = fs::read(&output).unwrap();
    assert_eq!(data.len(), 84 + 50 * 20);
    assert_eq!(u32::from_le_bytes(data[80..84].try_into().unwrap()), 20);
    let mesh = nodes::import::read_file(output.to_str().unwrap(), &|| false).unwrap();
    let volume = nodes::mesh_fabrication::signed_volume(&mesh, &|| false).unwrap();
    assert!((volume - 5000.).abs() < 1e-6, "{volume}");
    // A failed or cancelled request must not replace existing output.
    let before = fs::read(&output).unwrap();
    let mut invalid: Value =
        serde_json::from_str(include_str!("../examples/site_analysis/plane.json")).unwrap();
    invalid["dem_ascii"] = Value::String(
        invalid["dem_ascii"]
            .as_str()
            .unwrap()
            .replace("40", "-9999"),
    );
    fs::write(&request, serde_json::to_vec(&invalid).unwrap()).unwrap();
    let failed = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("site-analysis")
        .arg(&request)
        .arg(&output)
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(fs::read(&output).unwrap(), before);
    fs::write(
        &request,
        include_str!("../examples/site_analysis/plane.json"),
    )
    .unwrap();
    let cancelled = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("site-analysis")
        .arg(&request)
        .arg(&output)
        .args(["--timeout-ms", "0"])
        .output()
        .unwrap();
    assert_eq!(cancelled.status.code(), Some(1));
    assert_eq!(fs::read(&output).unwrap(), before);
    fs::remove_dir_all(&dir).unwrap();
}
