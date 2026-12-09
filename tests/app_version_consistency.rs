//! Compare the real desktop and console executable version entry points.
//! A version match is NOT proof that two builds share a source commit.
use serde_json::{Value, json};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn invoke(binary: &Path, args: &[&str]) -> Output {
    let mut child = Command::new(binary)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start version fixture");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if child.try_wait().expect("poll version fixture").is_some() {
            return child.wait_with_output().expect("read version output");
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("version command did not exit without launching the GUI");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn verify_binaries(desktop: &Path, cli: &Path) {
    let gui = invoke(desktop, &["--version"]);
    assert!(gui.status.success(), "{gui:?}");
    assert_eq!(
        std::str::from_utf8(&gui.stdout).unwrap().trim_end(),
        format!("NODES {VERSION} (release status unverified)")
    );

    let console = invoke(cli, &["--version"]);
    assert!(console.status.success(), "{console:?}");
    let data: Value = serde_json::from_slice(&console.stdout).unwrap();
    assert_eq!(
        data,
        json!({
            "cli_version": 1,
            "api_version": nodes::graph_api::API_VERSION,
            "command": "--version",
            "ok": true,
            "result": {"app_version": VERSION, "release_status": "unverified"}
        })
    );
}

fn matches_development_manifest(manifest: &Value) -> bool {
    manifest["schema"] == 1
        && manifest["product"] == "NODES"
        && manifest["channel"] == "development"
        && manifest["version"] == VERSION
}

#[test]
fn real_binaries_report_the_same_compiled_application_version() {
    verify_binaries(
        Path::new(env!("CARGO_BIN_EXE_NODES")),
        Path::new(env!("CARGO_BIN_EXE_nodes-cli")),
    );
}

#[test]
fn version_commands_reject_extra_arguments() {
    let gui = invoke(
        Path::new(env!("CARGO_BIN_EXE_NODES")),
        &["--version", "extra"],
    );
    assert_eq!(gui.status.code(), Some(2));
    let cli = invoke(
        Path::new(env!("CARGO_BIN_EXE_nodes-cli")),
        &["--version", "extra"],
    );
    assert_eq!(cli.status.code(), Some(2));
    let data: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(data["ok"], false);
    assert_eq!(data["error"]["code"], "usage");
    assert_eq!(data["cli_version"], 1);
}

#[test]
fn development_manifest_version_and_channel_are_distinct() {
    let good = json!({
        "schema": 1,
        "product": "NODES",
        "channel": "development",
        "version": VERSION
    });
    assert!(matches_development_manifest(&good));
    for (field, wrong) in [
        ("version", json!("not-the-cargo-version")),
        ("channel", json!("stable")),
        ("product", json!("other")),
        ("schema", json!(2)),
    ] {
        let mut bad = good.clone();
        bad[field] = wrong;
        assert!(!matches_development_manifest(&bad));
    }
    let mut missing = good;
    missing.as_object_mut().unwrap().remove("version");
    assert!(!matches_development_manifest(&missing));
}

// Only run against an independently verified and trusted Windows Check package.
// The fixture checks version equality, not ZIP integrity, signatures or provenance.
#[cfg(windows)]
#[test]
#[ignore = "requires the extracted, independently verified same-candidate Windows Check ZIP"]
fn extracted_windows_check_package_versions_match() {
    let root = std::path::PathBuf::from(
        std::env::var_os("NODES_VERSION_PACKAGE_DIR").expect("set NODES_VERSION_PACKAGE_DIR"),
    );
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(root.join("BUILD-MANIFEST.json")).unwrap()).unwrap();
    assert!(matches_development_manifest(&manifest));
    verify_binaries(&root.join("NODES.exe"), &root.join("nodes-cli.exe"));
}
