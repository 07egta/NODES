//! Genuine GH binary rejection at the public CLI boundary, not a GH decoder test.
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const SAMPLE: &[u8] = include_bytes!("fixtures/gh-binary-cli-boundary/delaunay.gh");
const OLD: &[u8] = b"existing user destination must survive";
static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-gh-cli-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assert_refusal(command: &str, code: &str, input: &Path, output: &Path) {
    let response = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .arg(input)
        .arg(output)
        .output()
        .unwrap();
    assert_eq!(
        response.status.code(),
        Some(1),
        "{command}: stdout={}; stderr={}",
        String::from_utf8_lossy(&response.stdout),
        String::from_utf8_lossy(&response.stderr)
    );
    let json: Value = serde_json::from_slice(&response.stdout).unwrap();
    assert_eq!(json["command"].as_str(), Some(command));
    assert_eq!(json["ok"].as_bool(), Some(false));
    assert_eq!(json["error"]["code"].as_str(), Some(code));
    assert_eq!(
        json["error"]["message"].as_str(),
        Some("only .ghx is supported; save .gh as GHX first")
    );
    assert!(json.get("result").is_none());
    assert_eq!(fs::read(input).unwrap(), SAMPLE);
}

fn check_command(command: &str, code: &str, output_extension: &str) {
    assert_eq!(SAMPLE.len(), 2901);
    for suffix in ["gh", "GH"] {
        let temp = TempDir::new();
        let input = temp.0.join(format!("sample.{suffix}"));
        let output = temp.0.join(format!("destination.{output_extension}"));
        fs::write(&input, SAMPLE).unwrap();

        assert_refusal(command, code, &input, &output);
        assert!(!output.exists());
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);

        fs::write(&output, OLD).unwrap();
        assert_refusal(command, code, &input, &output);
        assert_eq!(fs::read(&output).unwrap(), OLD);
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 2);
    }
}

#[test]
fn inspection_rejects_binary_without_creating_or_replacing_report() {
    check_command("inspect-ghx", "ghx_inspection_failed", "json");
}

#[test]
fn migration_rejects_binary_without_creating_or_replacing_report() {
    check_command("migration-ghx", "ghx_migration_failed", "json");
}

#[test]
fn conversion_rejects_binary_without_creating_or_replacing_project() {
    check_command("convert-ghx", "ghx_conversion_failed", "morph");
}
