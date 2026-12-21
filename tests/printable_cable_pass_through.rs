//! Real CLI/STL integration for an editable through-hole frame, not a codec test.
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

type Point = [i64; 3];
type Edge = (Point, Point);

struct TempDir(PathBuf);

impl TempDir {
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
            std::env::temp_dir().join(format!("nodes-cable-frame-{}-{stamp}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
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
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["ok"], true);
    report["result"].clone()
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn inspect_stl(path: &Path, dims: [i64; 5], reported_triangles: u64) {
    let [w, d, h, hole_w, hole_d] = dims;
    let bytes = fs::read(path).unwrap();
    assert!(bytes.len() >= 84);
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert!((1..=1024).contains(&count));
    assert_eq!(count as u64, reported_triangles);
    assert_eq!(bytes.len(), 84 + count * 50);

    let expected_lo = [-w / 2, -d / 2, 0];
    let expected_hi = [w / 2, d / 2, h];
    let mut lo = [i64::MAX; 3];
    let mut hi = [i64::MIN; 3];
    let mut edges = BTreeMap::<Edge, (usize, i32)>::new();
    let mut vertices = BTreeSet::new();
    let mut faces = BTreeSet::new();
    let mut six_volume = 0;
    let mut twice_area = 0;
    let mut twice_caps = 0;
    let mut twice_inner = 0;

    for facet in bytes[84..].as_chunks::<50>().0 {
        let points: [Point; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                let offset = 12 + 12 * i + 4 * j;
                let v = f32::from_le_bytes(facet[offset..offset + 4].try_into().unwrap());
                assert!(v.is_finite() && v.fract() == 0.0 && v.abs() <= 100.0);
                v as i64
            })
        });
        let [a, b, c] = points;
        let mut canonical = points;
        canonical.sort_unstable();
        assert!(faces.insert(canonical), "duplicate face");
        let normal = cross(sub(b, a), sub(c, a));
        assert_eq!(normal.iter().filter(|&&x| x != 0).count(), 1);
        let area: i64 = normal.iter().map(|x| x.abs()).sum();
        twice_area += area;
        six_volume += a.iter().zip(cross(b, c)).map(|(x, y)| x * y).sum::<i64>();

        for p in points {
            vertices.insert(p);
            for j in 0..3 {
                assert!((expected_lo[j]..=expected_hi[j]).contains(&p[j]));
                lo[j] = lo[j].min(p[j]);
                hi[j] = hi[j].max(p[j]);
            }
        }
        if normal[2] != 0 {
            assert!(a[2] == 0 || a[2] == h);
            assert_eq!(normal[2].signum(), if a[2] == 0 { -1 } else { 1 });
            // A cap triangle must lie wholly outside the open hole rectangle.
            assert!(
                points.iter().all(|p| p[0] <= -hole_w / 2)
                    || points.iter().all(|p| p[0] >= hole_w / 2)
                    || points.iter().all(|p| p[1] <= -hole_d / 2)
                    || points.iter().all(|p| p[1] >= hole_d / 2)
            );
            twice_caps += area;
        } else {
            let axis = usize::from(normal[0] == 0);
            let other = 1 - axis;
            let outer = [w / 2, d / 2][axis];
            let inner = [hole_w / 2, hole_d / 2][axis];
            let other_inner = [hole_w / 2, hole_d / 2][other];
            if a[axis].abs() == inner {
                assert!(points.iter().all(|p| p[other].abs() <= other_inner));
                assert_eq!(normal[axis].signum(), -a[axis].signum());
                twice_inner += area;
            } else {
                assert_eq!(a[axis].abs(), outer);
                assert_eq!(normal[axis].signum(), a[axis].signum());
            }
        }
        for (p, q) in [(a, b), (b, c), (c, a)] {
            let (edge, direction) = if p < q { ((p, q), 1) } else { ((q, p), -1) };
            let entry = edges.entry(edge).or_default();
            entry.0 += 1;
            entry.1 += direction;
        }
    }
    assert_eq!((lo, hi), (expected_lo, expected_hi));
    assert!(edges.values().all(|&(count, net)| count == 2 && net == 0));
    let mut reached = BTreeSet::new();
    let mut pending = vec![*vertices.first().unwrap()];
    while let Some(p) = pending.pop() {
        if reached.insert(p) {
            for &(a, b) in edges.keys() {
                if a == p {
                    pending.push(b);
                } else if b == p {
                    pending.push(a);
                }
            }
        }
    }
    assert_eq!(reached, vertices, "disconnected shell");
    assert_eq!(
        vertices.len() as i64 - edges.len() as i64 + count as i64,
        0,
        "expected one through-hole"
    );
    let section = w * d - hole_w * hole_d;
    assert_eq!(six_volume, 6 * section * h);
    assert_eq!(twice_caps, 4 * section);
    assert_eq!(twice_inner, 4 * (hole_w + hole_d) * h);
    assert_eq!(twice_area, 4 * section + 4 * (w + d + hole_w + hole_d) * h);
    println!(
        "{dims:?}: {count} triangles, volume={} mm^3",
        six_volume / 6
    );
}

#[test]
fn parameterized_cable_pass_through_exports_closed_stl() {
    let temp = TempDir::new();
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/printable-cable-pass-through");
    let source = directory.join("cable-pass-through.morph");
    let original = fs::read(&source).unwrap();
    let cases = [
        [50, 32, 6, 32, 16],
        [50, 32, 6, 36, 20],
        [50, 32, 10, 32, 16],
        [64, 42, 8, 44, 24],
    ];
    for (i, dims) in cases.into_iter().enumerate() {
        let project = if i == 0 {
            source.clone()
        } else {
            let request = if i == 3 {
                directory.join("resize-64x42x8.json")
            } else {
                let path = temp.0.join(format!("edit-{i}.json"));
                let edits: Vec<_> = dims
                    .iter()
                    .enumerate()
                    .map(|(id, value)| {
                        json!({"op":"set","node":id.to_string(),"input":"value","value":value})
                    })
                    .collect();
                fs::write(&path, json!({"api_version":1,"edits":edits}).to_string()).unwrap();
                path
            };
            let project = temp.0.join(format!("frame-{i}.morph"));
            cli("apply", &[&source, &request, &project]);
            project
        };
        cli("validate", &[&project]);
        let stl = temp.0.join(format!("frame-{i}.stl"));
        let report = cli("export-stl", &[&project, &stl]);
        assert_eq!(report["output_node_ids"], json!([10]));
        assert_eq!(report["mesh_count"], 1);
        assert_eq!(report["skipped_values"], 0);
        assert_eq!(report["printability_verified"], false);
        inspect_stl(&stl, dims, report["triangles"].as_u64().unwrap());
    }
    assert_eq!(fs::read(&source).unwrap(), original);
}
