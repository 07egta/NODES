//! Independent negative smoke fixtures across product trust boundaries.
use nodes::import::read_file;
use nodes::node_package::Package;
use nodes::script::{ScriptInputs, run_script};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("nodes-security-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn malformed_files_are_rejected_without_writes() {
    let dir = TempDir::new();
    let bytes = b"\xff\xfe\0PK\x03\x04";
    for suffix in ["stl", "obj", "3dm", "3mf"] {
        let path = dir.0.join(format!("fixture.{suffix}"));
        fs::write(&path, bytes).unwrap();
        assert!(read_file(path.to_str().unwrap(), &|| false).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let path = dir.0.join("fixture.package");
    fs::write(&path, bytes).unwrap();
    assert!(Package::load(&path).is_err());
    assert!(Package::load(&dir.0).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 5);
}

#[test]
fn script_host_has_no_process_network_or_file_capability() {
    let dir = TempDir::new();
    let sentinel = dir.0.join("sentinel.txt");
    fs::write(&sentinel, b"unchanged").unwrap();
    let literal = serde_json::to_string(sentinel.to_str().unwrap()).unwrap();
    let attempted_write = format!("write_file({literal}, \"test\")");
    let inputs = ScriptInputs {
        numbers: [vec![1.], vec![2.], vec![3.], vec![4.]],
        geometry: None,
    };
    assert!(run_script("1 + 2", &inputs, &|| false).is_ok());
    for source in [
        r#"import "std/net" as net; 1"#,
        attempted_write.as_str(),
        r#"http_get("https://example.invalid")"#,
        r#"spawn("nodes-security-fixture")"#,
    ] {
        assert!(run_script(source, &inputs, &|| false).is_err());
    }
    assert_eq!(fs::read(&sentinel).unwrap(), b"unchanged");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}
