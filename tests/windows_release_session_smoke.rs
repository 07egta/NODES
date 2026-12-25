//! Headless release-session smoke across the two actual executable entry points.
//! This deliberately does not launch or certify the interactive Windows GUI.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!(
            "nodes-release-smoke-{}-{nonce}-日本語 QA",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("Preserved release smoke logs: {}", self.0.display());
        } else {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

fn binaries() -> (PathBuf, PathBuf) {
    let app = std::env::var_os("NODES_RELEASE_SMOKE_APP");
    let cli = std::env::var_os("NODES_RELEASE_SMOKE_CLI");
    match (app, cli) {
        (None, None) => (
            PathBuf::from(env!("CARGO_BIN_EXE_NODES3D")),
            PathBuf::from(env!("CARGO_BIN_EXE_nodes-cli")),
        ),
        (Some(app), Some(cli)) => {
            let app = PathBuf::from(app);
            let cli = PathBuf::from(cli);
            assert!(app.is_absolute() && app.is_file());
            assert!(cli.is_absolute() && cli.is_file());
            assert_ne!(
                fs::canonicalize(&app).unwrap(),
                fs::canonicalize(&cli).unwrap()
            );
            assert_eq!(
                fs::canonicalize(app.parent().unwrap()).unwrap(),
                fs::canonicalize(cli.parent().unwrap()).unwrap(),
                "use the two binaries from one verified package"
            );
            (app, cli)
        }
        _ => panic!("set both package overrides or neither"),
    }
}

fn write_json(path: &Path, value: Value) {
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}

fn invoke(
    scratch: &Scratch,
    step: &str,
    executable: &Path,
    command: &str,
    paths: &[&Path],
) -> (ExitStatus, Vec<u8>) {
    let stdout = scratch.path(&format!("{step}.stdout"));
    let stderr = scratch.path(&format!("{step}.stderr"));
    let mut child = Command::new(executable)
        .current_dir(&scratch.0)
        .arg(command)
        .args(paths)
        .stdin(Stdio::null())
        .stdout(Stdio::from(File::create(&stdout).unwrap()))
        .stderr(Stdio::from(File::create(&stderr).unwrap()))
        .spawn()
        .unwrap_or_else(|error| panic!("{step}: {error}"));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < Duration::from_secs(30) => {
                thread::sleep(Duration::from_millis(25));
            }
            result => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{step}: timeout or wait error: {result:?}");
            }
        }
    };
    let bytes = fs::read(stdout).unwrap();
    eprintln!("{step}: {status}");
    (status, bytes)
}

fn gui_headless(scratch: &Scratch, step: &str, app: &Path, command: &str, paths: &[&Path]) {
    let (status, _) = invoke(scratch, step, app, command, paths);
    assert!(status.success(), "{step}: {status}");
}

fn cli(scratch: &Scratch, step: &str, executable: &Path, command: &str, paths: &[&Path]) -> Value {
    let (status, bytes) = invoke(scratch, step, executable, command, paths);
    assert!(status.success(), "{step}: {status}");
    let response: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(response["ok"], true, "{step}: {response}");
    assert_eq!(response["command"], command);
    response["result"].clone()
}

fn assert_box_report(report: &Value) {
    assert_eq!(report["project"]["node_count"], 2);
    let nodes = report["evaluation"]["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 2);
    for id in [0, 1] {
        let node = nodes.iter().find(|node| node["node_id"] == id).unwrap();
        let mesh = &node["data"]["preview"][0];
        assert_eq!(mesh["kind"], "mesh");
        assert_eq!(mesh["triangle_count"], 12);
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

// Independent binary STL oracle: no NODES importer, geometry or stats API.
fn assert_box_stl(path: &Path, width: i32) {
    let bytes = fs::read(path).unwrap();
    assert_eq!(bytes.len(), 84 + 50 * 12);
    assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 12);
    let expected_corners: BTreeSet<[i32; 3]> = [-width / 2, width / 2]
        .into_iter()
        .flat_map(|x| {
            [-5, 5]
                .into_iter()
                .flat_map(move |y| [0, 12].into_iter().map(move |z| [x, y, z]))
        })
        .collect();
    let mut corners = BTreeSet::new();
    let mut edges = BTreeMap::<([i32; 3], [i32; 3]), [usize; 2]>::new();
    let mut area = 0.0;
    let mut volume = 0.0;
    for triangle in bytes[84..].as_chunks::<50>().0 {
        let vertices: [[f64; 3]; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|axis| {
                let start = 12 + i * 12 + axis * 4;
                f64::from(f32::from_le_bytes(
                    triangle[start..start + 4].try_into().unwrap(),
                ))
            })
        });
        let keys = vertices.map(|v| {
            assert!(v.iter().all(|x| x.is_finite()));
            let key = v.map(|x| x as i32);
            assert_eq!(v, key.map(f64::from));
            assert!(expected_corners.contains(&key));
            corners.insert(key);
            key
        });
        let [a, b, c] = vertices;
        let normal = cross(subtract(b, a), subtract(c, a));
        let face_area = dot(normal, normal).sqrt() / 2.0;
        assert!(face_area > 0.0);
        assert!((0..3).any(|axis| a[axis] == b[axis] && b[axis] == c[axis]));
        area += face_area;
        volume += dot(a, cross(b, c)) / 6.0;
        for (from, to) in [(keys[0], keys[1]), (keys[1], keys[2]), (keys[2], keys[0])] {
            assert_ne!(from, to);
            let (key, direction) = if from < to {
                ((from, to), 0)
            } else {
                ((to, from), 1)
            };
            edges.entry(key).or_default()[direction] += 1;
        }
    }
    assert_eq!(corners, expected_corners);
    assert_eq!(edges.len(), 18);
    assert!(edges.values().all(|counts| *counts == [1, 1]));
    let expected_area = f64::from(2 * (width * 10 + width * 12 + 10 * 12));
    assert!((area - expected_area).abs() < 1e-8);
    assert!((volume - f64::from(width * 10 * 12)).abs() < 1e-8);
}

#[test]
fn two_executable_release_session_preserves_geometry_and_previous_save() {
    let scratch = Scratch::new();
    let (app, console) = binaries();
    eprintln!(
        "headless app: {}; CLI: {}",
        app.display(),
        console.display()
    );
    let request = scratch.path("新規 箱.json");
    let original = scratch.path("原本 20.morph");
    let edit = scratch.path("寸法 編集.json");
    let edited = scratch.path("編集 24.morph");
    let before_stl = scratch.path("原本 20.stl");
    let after_stl = scratch.path("編集 24.stl");

    write_json(
        &request,
        json!({
            "api_version": 1,
            "edits": [
                {"op": "add", "alias": "box", "kind": "box", "position": [0, 0]},
                {"op": "add", "alias": "out", "kind": "output", "position": [240, 0]},
                {"op": "set", "node": "box", "input": "width", "value": 20},
                {"op": "set", "node": "box", "input": "depth", "value": 10},
                {"op": "set", "node": "box", "input": "height", "value": 12},
                {"op": "connect", "from": "box", "to": "out", "input": "geometry"}
            ]
        }),
    );
    gui_headless(
        &scratch,
        "01-build",
        &app,
        "--build-graph",
        &[&request, &original],
    );
    let original_bytes = fs::read(&original).unwrap();
    assert!(!original_bytes.is_empty());
    assert_box_report(&cli(
        &scratch,
        "02-reload",
        &console,
        "evaluate",
        &[&original],
    ));
    let before = cli(
        &scratch,
        "03-export",
        &console,
        "export-stl",
        &[&original, &before_stl],
    );
    assert_eq!(before["output_node_ids"], json!([1]));
    assert_box_stl(&before_stl, 20);

    write_json(
        &edit,
        json!({
            "api_version": 1,
            "edits": [{"op": "set", "node": "0", "input": "width", "value": 24}]
        }),
    );
    assert_box_report(&cli(
        &scratch,
        "04-edit",
        &console,
        "apply",
        &[&original, &edit, &edited],
    ));
    assert_eq!(fs::read(&original).unwrap(), original_bytes);
    let edited_bytes = fs::read(&edited).unwrap();
    assert_ne!(edited_bytes, original_bytes);
    gui_headless(&scratch, "05-validate", &app, "--validate", &[&edited]);
    assert_box_report(&cli(
        &scratch,
        "06-reload",
        &console,
        "evaluate",
        &[&edited],
    ));
    let after = cli(
        &scratch,
        "07-export",
        &console,
        "export-stl",
        &[&edited, &after_stl],
    );
    assert_eq!(after["output_node_ids"], json!([1]));
    assert_box_stl(&after_stl, 24);

    write_json(
        &edit,
        json!({
            "api_version": 1,
            "edits": [{"op": "set", "node": "999", "input": "width", "value": 99}]
        }),
    );
    let (status, bytes) = invoke(
        &scratch,
        "08-rejected-edit",
        &console,
        "apply",
        &[&edited, &edit, &edited],
    );
    assert_eq!(status.code(), Some(1));
    let response: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(response["ok"], false);
    assert_eq!(fs::read(&edited).unwrap(), edited_bytes);
    assert_eq!(fs::read(&original).unwrap(), original_bytes);
    gui_headless(
        &scratch,
        "09-final-validate",
        &app,
        "--validate",
        &[&edited],
    );
    assert_box_stl(&before_stl, 20);
    assert_box_stl(&after_stl, 24);
}
