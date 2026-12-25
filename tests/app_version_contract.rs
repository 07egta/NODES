//! Verify the GUI binary, plus opt-in paired and package version checks.
//! The package check is explicitly opt-in: only execute locally trusted artifacts.
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn invoke(exe: &Path, args: &[&str]) -> Output {
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("cannot start {}: {error}", exe.display()));
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if child.try_wait().expect("poll version probe").is_some() {
            return child.wait_with_output().expect("collect version probe");
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("version probe timed out: {}", exe.display());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn json_output(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "invalid version response: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn gui_version(gui: &Path, expected: &str) -> Value {
    let gui = invoke(gui, &["--version"]);
    assert!(gui.status.success(), "{gui:?}");
    let gui = json_output(&gui);
    assert_eq!(gui["app_version"], expected);
    assert_eq!(gui.get("release_channel"), Some(&Value::Null));
    gui
}

fn assert_versions(gui: &Path, cli: &Path, expected: &str) {
    let gui = gui_version(gui, expected);
    let cli = invoke(cli, &["--version"]);
    assert!(cli.status.success(), "{cli:?}");
    let cli = json_output(&cli);
    assert_eq!(cli["ok"], true);
    assert_eq!(cli["cli_version"], 1);
    assert_eq!(cli["api_version"], nodes::graph_api::API_VERSION);
    assert_eq!(cli["result"], gui);
}

#[test]
fn compiled_gui_reports_the_cargo_package_version() {
    let gui = Path::new(env!("CARGO_BIN_EXE_NODES3D"));
    gui_version(gui, env!("CARGO_PKG_VERSION"));
    let invalid_gui = invoke(gui, &["--version", "extra"]);
    assert_eq!(invalid_gui.status.code(), Some(2));
}

#[test]
#[ignore = "requires integrated CLI version command from PR #2034"]
fn integrated_compiled_binaries_report_matching_versions() {
    assert_versions(
        Path::new(env!("CARGO_BIN_EXE_NODES3D")),
        Path::new(env!("CARGO_BIN_EXE_nodes-cli")),
        env!("CARGO_PKG_VERSION"),
    );
}

#[test]
#[ignore = "requires a trusted extracted Windows development ZIP and matching checkout"]
fn extracted_windows_zip_reports_manifest_version() {
    let directory = std::env::var_os("NODES_APP_VERSION_PACKAGE_DIR")
        .expect("set NODES_APP_VERSION_PACKAGE_DIR to the trusted extracted ZIP");
    let directory = Path::new(&directory);
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(directory.join("BUILD-MANIFEST.json"))
            .expect("BUILD-MANIFEST.json is required for this check"),
    )
    .expect("valid development ZIP manifest");
    let expected = env!("CARGO_PKG_VERSION");
    assert_eq!(manifest["product"], "NODES");
    assert_eq!(manifest["channel"], "development");
    assert_eq!(manifest["version"], expected);
    assert_versions(
        &directory.join("NODES3D.exe"),
        &directory.join("nodes-cli.exe"),
        expected,
    );
}
