//! Black-box contract for the existing offline shape-export API.
//! Inputs and exports are produced by the real nodes-cli process, not a codec.
use serde_json::{Value as Json, json};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-cli-export-api-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn invoke(root: &Path, command: &str, args: &[&Path], status: i32) -> Json {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .current_dir(root)
        .arg(command)
        .args(args)
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{command}: invalid JSON: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_eq!(output.status.code(), Some(status), "{command}: {report}");
    assert_eq!(report["cli_version"], 1);
    assert_eq!(report["api_version"], 1);
    assert_eq!(report["command"], command);
    assert_eq!(report["ok"], status == 0);
    report
}

fn success(root: &Path, command: &str, args: &[&Path]) -> Json {
    let report = invoke(root, command, args, 0);
    assert!(report.get("error").is_none());
    assert!(report["result"].is_object());
    report["result"].clone()
}

fn failure(root: &Path, command: &str, args: &[&Path], status: i32, code: &str) {
    let report = invoke(root, command, args, status);
    assert!(report.get("result").is_none());
    assert_eq!(report["error"]["code"], code);
    assert!(
        report["error"]["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty())
    );
    assert!(report["error"]["nodes"].is_array());
}

// Distinct analytically sized boxes: the third is never connected to an Output.
// In the multiple-output case the small box is intentionally requested twice.
fn build_project(fixture: &Fixture, name: &str, multiple: bool) -> PathBuf {
    let mut edits = Vec::new();
    for (alias, dimensions) in [
        ("small", [6, 4, 5]),
        ("large", [14, 8, 9]),
        ("unused", [30, 20, 17]),
    ] {
        edits.push(json!({
            "op": "add", "alias": alias, "kind": "box", "position": [0, 0]
        }));
        for (input, value) in ["width", "depth", "height"].into_iter().zip(dimensions) {
            edits.push(json!({"op":"set", "node":alias, "input":input, "value":value}));
        }
    }
    for (alias, source) in [("out_a", "small"), ("out_b", "large"), ("out_c", "small")]
        .into_iter()
        .take(if multiple { 3 } else { 1 })
    {
        edits.push(json!({
            "op": "add", "alias": alias, "kind": "output", "position": [240, 0]
        }));
        edits.push(json!({"op":"connect", "from":source, "to":alias, "input":"geometry"}));
    }
    let request = fixture.path(&format!("{name}.json"));
    let project = fixture.path(&format!("{name}.morph"));
    fs::write(
        &request,
        serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap(),
    )
    .unwrap();
    success(&fixture.0, "build", &[&request, &project]);
    assert!(project.is_file());
    project
}

fn entries(path: &Path) -> Vec<OsString> {
    let mut names: Vec<_> = fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    names
}

// A minimal independent byte receipt, not a second STL codec: distinguish
// the selected boxes by their exact, integer X coordinates in every facet.
fn assert_export(report: &Json, file: &Path, argument: &Path, multiple: bool) {
    assert_eq!(report["destination"], argument.to_str().unwrap());
    assert_eq!(report["format"], "binary_stl");
    assert_eq!(report["units"], "millimeters");
    assert_eq!(report["printability_verified"], false);
    let (ids, count, facets, bounds) = if multiple {
        (
            json!([3, 4, 5]),
            3,
            36,
            json!([[-7.0, -4.0, 0.0], [7.0, 4.0, 9.0]]),
        )
    } else {
        (
            json!([3]),
            1,
            12,
            json!([[-3.0, -2.0, 0.0], [3.0, 2.0, 5.0]]),
        )
    };
    assert_eq!(report["output_node_ids"], ids);
    assert_eq!(report["mesh_count"], count);
    assert_eq!(report["triangles"], facets);
    assert_eq!(report["bounds"], bounds);
    assert!(file.is_file(), "success must produce a regular file");
    let bytes = fs::read(file).unwrap();
    assert_eq!(bytes.len(), 84 + 50 * facets as usize);
    let stored_facets = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
    assert_eq!(stored_facets, facets);
    let mut small = 0;
    let mut large = 0;
    for facet in bytes[84..].as_chunks::<50>().0 {
        let x = [12, 24, 36]
            .map(|offset| f32::from_le_bytes(facet[offset..offset + 4].try_into().unwrap()).abs());
        if x == [3.0; 3] {
            small += 1;
        } else if x == [7.0; 3] {
            large += 1;
        } else {
            panic!("unexpected or unselected facet: {x:?}");
        }
    }
    assert_eq!((small, large), if multiple { (24, 12) } else { (12, 0) });
}

#[test]
fn selected_output_multiplicity_and_successful_replacement_are_observable() {
    let fixture = Fixture::new();
    let multi = build_project(&fixture, "multi", true);
    let single = build_project(&fixture, "single", false);
    let multi_before = fs::read(&multi).unwrap();
    let single_before = fs::read(&single).unwrap();
    let output_dir = fixture.path("output");
    fs::create_dir(&output_dir).unwrap();
    let sibling = output_dir.join("unrelated.stl");
    fs::write(&sibling, b"unrelated sentinel").unwrap();
    let relative = Path::new("output").join("selected.stl");
    let destination = fixture.0.join(&relative);
    assert!(!destination.exists());

    let result = success(&fixture.0, "export-stl", &[&multi, &relative]);
    assert_export(&result, &destination, &relative, true);
    let original = fs::read(&destination).unwrap();
    let before_entries = entries(&output_dir);

    let result = success(&fixture.0, "export-stl", &[&single, &destination]);
    assert_export(&result, &destination, &destination, false);
    assert_ne!(fs::read(&destination).unwrap(), original);
    assert_eq!(entries(&output_dir), before_entries);
    assert_eq!(fs::read(sibling).unwrap(), b"unrelated sentinel");
    assert_eq!(fs::read(multi).unwrap(), multi_before);
    assert_eq!(fs::read(single).unwrap(), single_before);
}

#[test]
fn other_shape_formats_are_not_silently_dispatched_by_the_public_cli() {
    let fixture = Fixture::new();
    let source = build_project(&fixture, "source", false);
    let source_before = fs::read(&source).unwrap();
    let existing = fixture.path("existing.obj");
    fs::write(&existing, b"keep existing OBJ").unwrap();
    let fresh = fixture.path("new.step");
    let before = entries(&fixture.0);

    failure(&fixture.0, "export-obj", &[&source, &existing], 2, "usage");
    failure(&fixture.0, "export-step", &[&source, &fresh], 2, "usage");
    for path in [&existing, &fresh] {
        failure(
            &fixture.0,
            "export-stl",
            &[&source, path],
            1,
            "invalid_destination",
        );
    }
    assert_eq!(fs::read(existing).unwrap(), b"keep existing OBJ");
    assert!(!fresh.exists());
    assert_eq!(entries(&fixture.0), before);
    assert_eq!(fs::read(source).unwrap(), source_before);
}

#[test]
fn missing_parent_and_directory_destination_fail_without_side_effects() {
    let fixture = Fixture::new();
    let source = build_project(&fixture, "source", false);
    let source_before = fs::read(&source).unwrap();
    let missing_parent = fixture.path("not-created");
    let missing = missing_parent.join("new.stl");
    let directory = fixture.path("directory.stl");
    fs::create_dir(&directory).unwrap();
    let sentinel = directory.join("keep");
    fs::write(&sentinel, b"directory sentinel").unwrap();
    let before = entries(&fixture.0);
    for path in [&missing, &directory] {
        failure(
            &fixture.0,
            "export-stl",
            &[&source, path],
            1,
            "export_failed",
        );
    }
    assert!(!missing_parent.exists());
    assert!(directory.is_dir());
    assert_eq!(fs::read(sentinel).unwrap(), b"directory sentinel");
    assert_eq!(entries(&directory), vec![OsString::from("keep")]);
    assert_eq!(entries(&fixture.0), before);
    assert_eq!(fs::read(source).unwrap(), source_before);
}

struct RestorePermissions<'a> {
    path: &'a Path,
    permissions: fs::Permissions,
}

impl Drop for RestorePermissions<'_> {
    fn drop(&mut self) {
        let _ = fs::set_permissions(self.path, self.permissions.clone());
    }
}

#[test]
fn read_only_existing_output_is_not_replaced() {
    let fixture = Fixture::new();
    let source = build_project(&fixture, "source", false);
    let source_before = fs::read(&source).unwrap();
    let destination = fixture.path("protected.stl");
    fs::write(&destination, b"protected bytes").unwrap();
    let permissions = fs::metadata(&destination).unwrap().permissions();
    let restore = RestorePermissions {
        path: &destination,
        permissions: permissions.clone(),
    };
    let mut readonly = permissions;
    readonly.set_readonly(true);
    fs::set_permissions(&destination, readonly).unwrap();
    assert!(fs::metadata(&destination).unwrap().permissions().readonly());
    let before = entries(&fixture.0);

    failure(
        &fixture.0,
        "export-stl",
        &[&source, &destination],
        1,
        "export_failed",
    );
    assert_eq!(fs::read(&destination).unwrap(), b"protected bytes");
    assert_eq!(entries(&fixture.0), before);
    assert_eq!(fs::read(source).unwrap(), source_before);
    drop(restore);
}

#[cfg(windows)]
#[test]
fn windows_exclusive_handle_denies_replacement_and_retry_succeeds() {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;

    let fixture = Fixture::new();
    let source = build_project(&fixture, "source", false);
    let source_before = fs::read(&source).unwrap();
    let destination = fixture.path("locked.stl");
    fs::write(&destination, b"locked bytes").unwrap();
    let mut lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&destination)
        .unwrap();
    // Prove that this handle actually prevents another writer from opening it.
    assert!(
        fs::OpenOptions::new()
            .write(true)
            .open(&destination)
            .is_err()
    );
    let before = entries(&fixture.0);
    failure(
        &fixture.0,
        "export-stl",
        &[&source, &destination],
        1,
        "export_failed",
    );
    let mut retained = Vec::new();
    lock.read_to_end(&mut retained).unwrap();
    assert_eq!(retained, b"locked bytes");
    drop(lock);
    assert_eq!(fs::read(&destination).unwrap(), b"locked bytes");
    assert_eq!(entries(&fixture.0), before);
    assert_eq!(fs::read(&source).unwrap(), source_before);

    let result = success(&fixture.0, "export-stl", &[&source, &destination]);
    assert_export(&result, &destination, &destination, false);
    assert_eq!(entries(&fixture.0), before);
    assert_eq!(fs::read(source).unwrap(), source_before);
}

#[cfg(unix)]
#[test]
fn unix_denied_parent_preserves_destination_and_creates_no_output() {
    use std::io::ErrorKind;
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new();
    let source = build_project(&fixture, "source", false);
    let source_before = fs::read(&source).unwrap();
    let directory = fixture.path("denied");
    fs::create_dir(&directory).unwrap();
    let existing = directory.join("existing.stl");
    let fresh = directory.join("fresh.stl");
    fs::write(&existing, b"existing bytes").unwrap();
    let restore = RestorePermissions {
        path: &directory,
        permissions: fs::metadata(&directory).unwrap().permissions(),
    };
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o555)).unwrap();
    let probe = directory.join("permission-probe");
    let probe_result = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe);
    match probe_result {
        Ok(file) => {
            // Root or a privileged runner can bypass mode bits. Never count
            // that environment as an observed permission-denial case.
            drop(file);
            drop(restore);
            fs::remove_file(probe).unwrap();
            eprintln!("Permission-denial case not exercised: privileged runner");
            return;
        }
        Err(error) => assert_eq!(error.kind(), ErrorKind::PermissionDenied),
    }
    let before = entries(&directory);
    for path in [&existing, &fresh] {
        failure(
            &fixture.0,
            "export-stl",
            &[&source, path],
            1,
            "export_failed",
        );
    }
    assert_eq!(fs::read(existing).unwrap(), b"existing bytes");
    assert!(!fresh.exists());
    assert_eq!(entries(&directory), before);
    assert_eq!(fs::read(source).unwrap(), source_before);
    drop(restore);
}
