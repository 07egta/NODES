//! Subprocess contract tests; no external AI client or GUI needed.
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let time = format!(
            "{time}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!(
            "nodes-ai-files-{}-{time}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn put(&self, name: &str, data: impl AsRef<[u8]>) {
        fs::write(self.path(name), data).unwrap();
    }

    fn run(&self, args: &[&str], grant: Option<&str>) -> Value {
        invoke(Some(&self.0), args, grant)
    }

    fn ok(&self, args: &[&str], grant: Option<&str>) -> Value {
        let reply = self.run(args, grant);
        assert_eq!(reply["ok"], true, "{reply}");
        reply["result"].clone()
    }

    fn reject(&self, args: &[&str], grant: Option<&str>, code: &str) {
        let reply = self.run(args, grant);
        assert_eq!(reply["ok"], false, "{reply}");
        assert_eq!(reply["error"]["code"], code, "{reply}");
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn invoke(root: Option<&Path>, args: &[&str], grant: Option<&str>) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nodes-cli"));
    command.arg("files").args(args);
    command.env_remove("NODES_AI_WORKSPACE");
    command.env_remove("NODES_AI_OVERWRITE");
    if let Some(root) = root {
        command.env("NODES_AI_WORKSPACE", root);
    }
    if let Some(grant) = grant {
        command.env("NODES_AI_OVERWRITE", grant);
    }
    let output = command.output().unwrap();
    let reply: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stdout)));
    assert_eq!(output.status.success(), reply["ok"] == true, "{reply}");
    reply
}

const TRIANGLE: &str = "v 0 0 0\nv 2 0 0\nv 0 3 0\nf 1 2 3\n";
const CREATE: &str =
    r#"{"api_version":1,"edits":[{"op":"add","alias":"n","kind":"number","position":[0,0]}]}"#;

#[test]
fn create_load_copy_and_confirmed_overwrite() {
    let ws = Workspace::new();
    ws.put("edit.json", CREATE);
    let created = ws.ok(&["create", "edit.json", "作品.morph"], None);
    assert_eq!(created["replaced"], false);
    assert_eq!(created["reload_verified"], true);
    let loaded = ws.ok(&["load", "作品.morph"], None);
    assert_eq!(loaded["project"]["node_count"], 1);
    assert_eq!(loaded["evaluation_performed"], false);
    let original = fs::read(ws.path("作品.morph")).unwrap();
    ws.ok(&["save", "作品.morph", "copy.morph"], None);
    assert_eq!(fs::read(ws.path("copy.morph")).unwrap(), original);
    ws.reject(
        &["save", "作品.morph", "copy.morph"],
        None,
        "overwrite_required",
    );
    ws.reject(
        &["save", "作品.morph", "copy.morph"],
        Some("different.morph"),
        "overwrite_required",
    );
    let replaced = ws.ok(&["save", "作品.morph", "copy.morph"], Some("copy.morph"));
    assert_eq!(replaced["replaced"], true);
    assert_eq!(fs::read(ws.path("copy.morph")).unwrap(), original);

    ws.put(
        "set.json",
        r#"{"api_version":1,"edits":[{"op":"set","node":"0","input":"value","value":7}]}"#,
    );
    ws.ok(
        &["apply", "copy.morph", "set.json", "copy.morph"],
        Some("copy.morph"),
    );
    let changed = nodes::persistence::load(&ws.path("copy.morph")).unwrap();
    assert_eq!(changed.graph.nodes[0].params["value"], 7.0);
    assert_eq!(fs::read(ws.path("作品.morph")).unwrap(), original);
}

#[test]
fn mesh_import_is_source_independent_and_export_matches_triangle() {
    let ws = Workspace::new();
    ws.put("triangle.obj", TRIANGLE);
    let imported = ws.ok(&["import", "triangle.obj", "mesh.morph"], None);
    assert_eq!(imported["details"]["geometry_only"], true);
    assert_eq!(imported["details"]["metadata_preserved"], false);
    fs::remove_file(ws.path("triangle.obj")).unwrap();
    ws.ok(&["load", "mesh.morph"], None);
    let stl = ws.ok(&["export", "mesh.morph", "triangle.stl"], None);
    assert_eq!(stl["details"]["triangles"], 1);
    let bytes = fs::read(ws.path("triangle.stl")).unwrap();
    assert_eq!(bytes.len(), 134);
    assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 1);
    let points: Vec<[f32; 3]> = (0..3)
        .map(|index| {
            let start = 96 + index * 12;
            std::array::from_fn(|axis| {
                let offset = start + axis * 4;
                f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
            })
        })
        .collect();
    assert!(points.contains(&[0.0, 0.0, 0.0]));
    assert!(points.contains(&[2.0, 0.0, 0.0]));
    assert!(points.contains(&[0.0, 3.0, 0.0]));
    // 3MF requires a closed positive-volume mesh; reject this open triangle.
    ws.reject(&["export", "mesh.morph", "open.3mf"], None, "codec_failed");
    assert!(!ws.path("open.3mf").exists());
    ws.ok(&["export", "mesh.morph", "triangle.obj"], None);
    ws.ok(&["import", "triangle.stl", "from-stl.morph"], None);

    // Outward winding, analytic volume 1/6, four vertices and four faces.
    ws.put(
        "tetra.obj",
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n",
    );
    ws.ok(&["import", "tetra.obj", "tetra.morph"], None);
    ws.ok(&["export", "tetra.morph", "tetra.3mf"], None);
    let bytes = fs::read(ws.path("tetra.3mf")).unwrap();
    let mesh = nodes::import::parse_3mf(&bytes, &|| false).unwrap();
    assert_eq!(mesh.triangles.len(), 4);
    assert_eq!(mesh.vertices.len(), 4);
    ws.ok(&["import", "tetra.3mf", "from-3mf.morph"], None);
}

#[test]
fn native_step_import_and_export() {
    let ws = Workspace::new();
    let body = nodes::kernel_bridge::box_solid(2.0, 3.0, 4.0, &|| false).unwrap();
    let step = nodes::kernel_bridge::step_export(&[&body], &|| false).unwrap();
    // A STEP file edited as UTF-8 can gain a leading byte-order mark.
    ws.put("box.step", format!("\u{feff}{step}"));
    let imported = ws.ok(&["import", "box.step", "box.morph"], None);
    assert_eq!(imported["details"]["representation"], "native_brep");
    fs::remove_file(ws.path("box.step")).unwrap();
    let exported = ws.ok(&["export", "box.morph", "again.step"], None);
    assert_eq!(exported["details"]["body_count"], 1);
    let text = fs::read_to_string(ws.path("again.step")).unwrap();
    let bodies = nodes::kernel_bridge::step_import(&text, &|| false).unwrap();
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0].face_count(), 6);
    let volume = bodies[0].volume().unwrap();
    assert!((volume - 24.0).abs() < 1.0e-6, "{volume}");
    ws.reject(
        &["export", "box.morph", "wrong.stl"],
        None,
        "unsupported_geometry",
    );
    assert!(!ws.path("wrong.stl").exists());
}

#[test]
fn malformed_inputs_and_failures_do_not_replace_existing_data() {
    let ws = Workspace::new();
    ws.put("good.json", CREATE);
    ws.ok(&["create", "good.json", "existing.morph"], None);
    let original = fs::read(ws.path("existing.morph")).unwrap();
    ws.put("bad.json", b"{");
    ws.reject(
        &["create", "bad.json", "existing.morph"],
        Some("existing.morph"),
        "codec_failed",
    );
    ws.put("bad.stl", b"invalid STL");
    ws.reject(
        &["import", "bad.stl", "existing.morph"],
        Some("existing.morph"),
        "codec_failed",
    );
    assert_eq!(fs::read(ws.path("existing.morph")).unwrap(), original);
    ws.put("bad.morph", b"{");
    ws.reject(&["load", "bad.morph"], None, "codec_failed");
    ws.reject(&["save", "bad.morph", "new.morph"], None, "codec_failed");
    assert!(!ws.path("new.morph").exists());
    ws.put("triangle.obj", TRIANGLE);
    ws.ok(&["import", "triangle.obj", "mesh.morph"], None);
    ws.put("existing.step", b"previous data");
    ws.reject(
        &["export", "mesh.morph", "existing.step"],
        Some("existing.step"),
        "unsupported_geometry",
    );
    assert_eq!(
        fs::read(ws.path("existing.step")).unwrap(),
        b"previous data"
    );
    assert!(fs::read_dir(&ws.0).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".nodes-ai-")
    }));
}

#[test]
fn authority_and_path_rejections() {
    let ws = Workspace::new();
    let no_root = invoke(None, &["load", "sample.morph"], None);
    assert_eq!(no_root["error"]["code"], "workspace_required");
    ws.put("edit.json", CREATE);
    for name in [
        "../outside.morph",
        r"C:\other.morph",
        "NUL.morph",
        "x:ads.morph",
    ] {
        ws.reject(&["create", "edit.json", name], Some(name), "invalid_path");
    }
    ws.reject(&["load", "../outside.morph"], None, "invalid_path");
    fs::create_dir(ws.path("directory.morph")).unwrap();
    ws.reject(&["load", "directory.morph"], None, "invalid_path");
    ws.reject(
        &["create", "edit.json", "directory.morph"],
        Some("directory.morph"),
        "invalid_path",
    );
    let file = fs::File::create(ws.path("large.morph")).unwrap();
    file.set_len(nodes::persistence::MAX_PROJECT_BYTES as u64 + 1)
        .unwrap();
    ws.reject(&["load", "large.morph"], None, "file_too_large");
    ws.reject(
        &["create", "edit.json", "wrong.stl"],
        None,
        "unsupported_format",
    );
}

#[cfg(unix)]
#[test]
fn links_to_outside_are_rejected_even_with_confirmation() {
    use std::os::unix::fs::symlink;
    let ws = Workspace::new();
    let other = Workspace::new();
    other.put("outside.morph", b"outside");
    ws.put("edit.json", CREATE);
    symlink(other.path("outside.morph"), ws.path("link.morph")).unwrap();
    ws.reject(&["load", "link.morph"], None, "invalid_path");
    ws.reject(
        &["create", "edit.json", "link.morph"],
        Some("link.morph"),
        "invalid_path",
    );
    fs::hard_link(other.path("outside.morph"), ws.path("hard.morph")).unwrap();
    ws.reject(&["load", "hard.morph"], None, "invalid_path");
    assert_eq!(fs::read(other.path("outside.morph")).unwrap(), b"outside");
}

#[test]
fn read_only_destination_remains_intact() {
    let ws = Workspace::new();
    ws.put("edit.json", CREATE);
    ws.ok(&["create", "edit.json", "target.morph"], None);
    let path = ws.path("target.morph");
    let original = fs::read(&path).unwrap();
    let previous = fs::metadata(&path).unwrap().permissions();
    let mut readonly = previous.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let reply = ws.run(
        &["create", "edit.json", "target.morph"],
        Some("target.morph"),
    );
    fs::set_permissions(&path, previous).unwrap();
    assert_eq!(reply["error"]["code"], "invalid_path");
    assert_eq!(fs::read(path).unwrap(), original);
}
