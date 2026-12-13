//! Read-only machine-readable registry and extension contract checks.
use nodes::extension_contract::{PackageContract, audit_registry, inspect_package, verify_package};
use nodes::node_package::Package;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

fn read_contract(path: &Path) -> Result<PackageContract, String> {
    const LIMIT: u64 = 64 * 1024;
    let metadata = fs::metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err("contract must be a regular JSON file of at most 64 KiB".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("contract must be a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err("contract exceeds 64 KiB".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

fn run(args: &[OsString]) -> Result<(bool, Value), String> {
    match args {
        [command] if command == "registry" => {
            let report = audit_registry();
            Ok((
                report.errors.is_empty(),
                json!({"report": report, "evaluation_performed": false}),
            ))
        }
        [command, path] if command == "inspect" => {
            let package = Package::load(Path::new(path))?;
            Ok((
                true,
                json!({
                    "contract": inspect_package(&package)?,
                    "evaluation_performed": false,
                    "trust_verified": false,
                }),
            ))
        }
        [command, path, expected] if command == "verify" => {
            let package = Package::load(Path::new(path))?;
            verify_package(&package, &read_contract(Path::new(expected))?)?;
            Ok((
                true,
                json!({"contract_matched": true, "evaluation_performed": false, "trust_verified": false}),
            ))
        }
        _ => Err("Usage: nodes-contract-audit registry | inspect FILE.nodespkg | verify FILE.nodespkg CONTRACT.json".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (ok, mut result) = match run(&args) {
        Ok(result) => result,
        Err(error) => (false, json!({"error": error})),
    };
    result["ok"] = json!(ok);
    result["schema_version"] = json!(1);
    println!("{result}");
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
