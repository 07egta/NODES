//! Exercise the real console binary without project, network or GUI access.
use serde_json::{Value, json};
use std::process::Command;

#[test]
fn app_version_is_independent_of_protocol_and_does_not_claim_release_channel() {
    for command in ["version", "--version"] {
        let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
            .arg(command)
            .output()
            .expect("launch nodes-cli");
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            report,
            json!({
                "cli_version": 1,
                "api_version": nodes::graph_api::API_VERSION,
                "command": command,
                "ok": true,
                "result": {
                    "app_version": env!("CARGO_PKG_VERSION"),
                    "release_channel": null
                }
            })
        );
    }
}

#[test]
fn version_rejects_extra_arguments_with_existing_usage_contract() {
    for command in ["version", "--version"] {
        let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
            .args([command, "unexpected"])
            .output()
            .expect("launch nodes-cli");
        assert_eq!(output.status.code(), Some(2));
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["ok"], false);
        assert_eq!(report["error"]["code"], "usage");
        assert_eq!(report["cli_version"], 1);
    }
}

#[test]
fn help_advertises_version_command() {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("nodes-cli version (or --version)"));
}
