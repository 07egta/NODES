//! Frozen historical native v1 files: actual Git blobs, not generated templates.
use nodes::persistence;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        loop {
            let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("nodes-historical-v1-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create historical test directory: {error}"),
            }
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Integer versus decimal JSON notation is immaterial for these small IDs and
// finite authored numbers. Compare numeric bits (including negative zero).
// Node positions and project pan/zoom use f32 in both historic and current v1;
// compare those fields at their actual storage precision.
fn assert_authored_json(old: &Value, new: &Value, path: &str, f32_field: bool) {
    match (old, new) {
        (Value::Number(a), Value::Number(b)) => {
            let a = a.as_f64().unwrap();
            let b = b.as_f64().unwrap();
            if f32_field {
                assert_eq!((a as f32).to_bits(), (b as f32).to_bits(), "{path}");
            } else {
                assert_eq!(a.to_bits(), b.to_bits(), "{path}");
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "{path}");
            for (index, (a, b)) in a.iter().zip(b).enumerate() {
                assert_authored_json(a, b, &format!("{path}/{index}"), f32_field);
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            assert_eq!(a.len(), b.len(), "{path}");
            for (key, a) in a {
                let next = format!("{path}/{key}");
                let b = b.get(key).unwrap_or_else(|| panic!("missing {next}"));
                let view_field = matches!(key.as_str(), "pan" | "zoom")
                    || (key == "position" && path.starts_with("/graph/nodes/"));
                assert_authored_json(a, b, &next, view_field);
            }
        }
        _ => assert_eq!(old, new, "{path}"),
    }
}

fn check(source: &[u8]) {
    let dir = TempDir::new();
    let original = dir.0.join("original.morph");
    let copy = dir.0.join("copy.morph");
    fs::write(&original, source).unwrap();
    let old: Value = serde_json::from_slice(source).unwrap();
    let project = persistence::load(&original).unwrap();
    assert_eq!(project.schema_version, 1);
    assert!(project.controls.is_empty());
    assert!(project.graph.groups.is_empty());
    assert!(project.graph.notes.is_empty());
    assert!(project.graph.clusters.is_empty());
    assert_eq!(fs::read(&original).unwrap(), source);

    persistence::save(&copy, &project).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&copy).unwrap()).unwrap();
    assert_authored_json(&old, &saved, "", false);
    assert_eq!(persistence::load(&copy).unwrap(), project);
    assert_eq!(fs::read(&original).unwrap(), source);
}

#[test]
fn morphlet_02() {
    check(include_bytes!(
        "fixtures/historical_native_v1/morphlet-02.morph"
    ));
}

#[test]
fn morphlet_03() {
    check(include_bytes!(
        "fixtures/historical_native_v1/morphlet-03.morph"
    ));
}

#[test]
fn circle_divisions() {
    check(include_bytes!(
        "fixtures/historical_native_v1/circle-divisions.morph"
    ));
}

#[test]
fn gui_signed_zero() {
    check(include_bytes!(
        "fixtures/historical_native_v1/gui-signed-zero.morph"
    ));
}

#[test]
fn schwarz_p() {
    check(include_bytes!(
        "fixtures/historical_native_v1/schwarz-p.morph"
    ));
}

#[test]
fn short_knot_span_baked() {
    check(include_bytes!(
        "fixtures/historical_native_v1/short-knot-span-baked.morph"
    ));
}
