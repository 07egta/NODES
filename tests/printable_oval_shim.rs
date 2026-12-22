//! End-to-end regression for the editable oval shim, not a codec unit test.
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const SEGMENTS: usize = 64;
const TRIANGLES: usize = 4 * SEGMENTS;
type Point = [f64; 3];
type VertexKey = [u32; 3];

struct TemporaryDirectory(PathBuf);

impl TemporaryDirectory {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path =
            std::env::temp_dir().join(format!("nodes-oval-shim-{}-{stamp}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(command: &str, paths: &[&Path]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{command}: stdout={}, stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["ok"], true, "{command}: {response}");
    response["result"].clone()
}

fn point(bytes: &[u8]) -> Point {
    std::array::from_fn(|i| {
        f64::from(f32::from_le_bytes(
            bytes[4 * i..4 * i + 4].try_into().unwrap(),
        ))
    })
}

fn key(p: Point) -> VertexKey {
    p.map(|v| if v == 0.0 { 0 } else { (v as f32).to_bits() })
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} (tolerance {tolerance})"
    );
}

fn check_stl(path: &Path, dimensions: Point, report: &Value) {
    let [width, depth, height] = dimensions;
    let angle = std::f64::consts::TAU / SEGMENTS as f64;
    let expected_volume = SEGMENTS as f64 * width * depth * height * angle.sin() / 8.0;
    assert_eq!(report["format"], "binary_stl");
    assert_eq!(report["units"], "millimeters");
    assert_eq!(report["output_node_ids"], json!([5]));
    assert_eq!(report["mesh_count"], 1);
    assert_eq!(report["triangles"], TRIANGLES);
    assert_eq!(report["topologically_closed"], true);
    assert_eq!(report["printability_verified"], false);
    for field in [
        "open_edges",
        "non_manifold_edges",
        "non_manifold_vertices",
        "inconsistent_edges",
        "duplicate_faces",
        "degenerate_triangles",
        "skipped_values",
    ] {
        assert_eq!(report[field], 0, "{field}: {report}");
    }
    close(
        report["signed_volume_mm3"].as_f64().unwrap(),
        expected_volume,
        expected_volume * 1e-6,
    );

    // Independently inspect the actual serialized f32 coordinates, not
    // a mesh reconstructed by the NODES importer or its topology checker.
    let bytes = fs::read(path).unwrap();
    assert_eq!(bytes.len(), 84 + 50 * TRIANGLES);
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
    assert_eq!(count as usize, TRIANGLES);
    let mut lower = [f64::INFINITY; 3];
    let mut upper = [f64::NEG_INFINITY; 3];
    let mut vertices = BTreeSet::new();
    let mut faces = BTreeSet::new();
    let mut edges = BTreeMap::<(VertexKey, VertexKey), (usize, i32)>::new();
    let mut volume = 0.0;
    for facet in bytes[84..].as_chunks::<50>().0 {
        let normal = point(&facet[..12]);
        let points = [
            point(&facet[12..24]),
            point(&facet[24..36]),
            point(&facet[36..48]),
        ];
        for p in points {
            for (axis, value) in p.into_iter().enumerate() {
                assert!(value.is_finite());
                lower[axis] = lower[axis].min(value);
                upper[axis] = upper[axis].max(value);
            }
            vertices.insert(key(p));
        }
        let [a, b, c] = points;
        let area_normal = cross(sub(b, a), sub(c, a));
        assert!(dot(area_normal, normal) > 0.0);
        close(dot(normal, normal), 1.0, 1e-6);
        volume += dot(a, cross(b, c)) / 6.0;
        let [a, b, c] = points.map(key);
        let mut face = [a, b, c];
        face.sort_unstable();
        assert!(faces.insert(face), "duplicate facet");
        for (from, to) in [(a, b), (b, c), (c, a)] {
            assert_ne!(from, to);
            let (edge, direction) = if from < to {
                ((from, to), 1)
            } else {
                ((to, from), -1)
            };
            let entry = edges.entry(edge).or_default();
            entry.0 += 1;
            entry.1 += direction;
        }
    }
    assert_eq!(vertices.len(), 2 * SEGMENTS + 2);
    assert_eq!(faces.len(), TRIANGLES);
    assert_eq!(edges.len(), 6 * SEGMENTS);
    for incidence in edges.values() {
        assert_eq!(*incidence, (2, 0), "open or inconsistent edge");
    }
    let mut neighbors = BTreeMap::<VertexKey, Vec<VertexKey>>::new();
    for &(a, b) in edges.keys() {
        neighbors.entry(a).or_default().push(b);
        neighbors.entry(b).or_default().push(a);
    }
    let mut reached = BTreeSet::new();
    let mut pending = vec![*vertices.first().unwrap()];
    while let Some(v) = pending.pop() {
        if reached.insert(v) {
            pending.extend(neighbors[&v].iter().copied());
        }
    }
    assert_eq!(reached, vertices, "disconnected mesh");
    assert_eq!(vertices.len() + faces.len(), edges.len() + 2);
    for (actual, expected) in lower.into_iter().zip([-width / 2.0, -depth / 2.0, 0.0]) {
        close(actual, expected, 1e-4);
    }
    for (actual, expected) in upper.into_iter().zip([width / 2.0, depth / 2.0, height]) {
        close(actual, expected, 1e-4);
    }
    close(volume, expected_volume, expected_volume * 1e-6);
    println!("STL {dimensions:?} mm: {count} triangles, signed volume {volume:.6} mm^3");
}

#[test]
fn oval_shim_independent_dimension_edits_and_binary_stl() {
    let temp = TemporaryDirectory::new();
    let source = temp.path("original.morph");
    let original = include_bytes!("../examples/printable-oval-shim/oval-shim.morph");
    fs::write(&source, original).unwrap();
    let validated = cli("validate", &[&source]);
    assert_eq!(validated["project"]["node_count"], 6);
    let initial = [40.0, 24.0, 5.0];
    for (index, dimensions) in [
        initial,
        [52.0, 24.0, 5.0],
        [40.0, 32.0, 5.0],
        [40.0, 24.0, 8.0],
        [52.0, 32.0, 8.0],
    ]
    .into_iter()
    .enumerate()
    {
        let edited = temp.path(&format!("case-{index}.morph"));
        let input = if index == 0 {
            &source
        } else {
            let request = temp.path("resize.json");
            if index == 4 {
                fs::write(
                    &request,
                    include_bytes!("../examples/printable-oval-shim/resize-52x32x8.json"),
                )
                .unwrap();
            } else {
                let mut edits = Vec::new();
                for (id, &value) in dimensions.iter().enumerate() {
                    if value != initial[id] {
                        edits.push(json!({
                            "op": "set", "node": id.to_string(), "input": "value", "value": value
                        }));
                    }
                }
                fs::write(
                    &request,
                    serde_json::to_vec(&json!({"api_version": 1, "edits": edits})).unwrap(),
                )
                .unwrap();
            }
            cli("apply", &[&source, &request, &edited]);
            &edited
        };
        cli("evaluate", &[input]);
        let stl = temp.path(&format!("case-{index}.stl"));
        let report = cli("export-stl", &[input, &stl]);
        check_stl(&stl, dimensions, &report);
        assert_eq!(fs::read(&source).unwrap().as_slice(), original);
    }
}
