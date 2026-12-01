//! Export coordinates must round-trip independently of the application's importer.
use nodes::model::{Mesh, Tree, Value};
use nodes::persistence;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("nodes-export-numeric-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn roundtrip(vertices: [[f64; 3]; 3]) -> Vec<[f64; 3]> {
    let temp = TempDir::new();
    let path = temp.0.join("precision.obj");
    let mesh = Mesh {
        vertices: vertices.to_vec(),
        triangles: vec![[0, 1, 2]],
    };
    let report =
        persistence::export_obj(&path, &[Tree::single(Value::Mesh(Arc::new(mesh)))]).unwrap();
    assert_eq!(report.degenerate_triangles, 0);
    let text = fs::read_to_string(path).unwrap();
    // Read standard OBJ vertex records directly, so an importer tolerance cannot
    // hide precision lost by the writer. The face indices must also survive.
    assert!(text.lines().any(|line| line == "f 1 2 3"));
    let decoded: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("v "))
        .map(|line| {
            let numbers: Vec<f64> = line
                .split_whitespace()
                .map(|word| word.parse().unwrap())
                .collect();
            <[f64; 3]>::try_from(numbers).unwrap()
        })
        .collect();
    assert_eq!(decoded.len(), vertices.len());
    for (actual, expected) in decoded.iter().zip(vertices) {
        assert_eq!(actual.map(f64::to_bits), expected.map(f64::to_bits));
    }
    decoded
}

#[test]
fn obj_preserves_a_valid_thin_triangle_instead_of_rounding_it_flat() {
    // The cross-product magnitude is 4e-9, above the exporter's 1e-12 limit.
    // Fixed nine-decimal output turns all Y coordinates into zero.
    let decoded = roundtrip([[0., 0., 0.], [10., 0., 0.], [5., 4e-10, 0.]]);
    assert!(decoded[1][0] * decoded[2][1] > 0.);
}

#[test]
fn obj_preserves_large_coordinates_and_small_offsets_together() {
    let translated = f64::from_bits(100_000_000.0_f64.to_bits() + 1);
    roundtrip([
        [translated, -100_000_000., 3e-10],
        [100_000_100., -100_000_000., 7e-10],
        [100_000_050., -99_999_999.75, -4e-10],
    ]);
}

#[test]
fn binary_stl_normal_matches_quantized_vertices() {
    let temp = TempDir::new();
    let path = temp.0.join("normal.stl");
    let mesh = Mesh {
        vertices: vec![
            [100_000_000., 0., 0.],
            [100_000_009., 1., 0.],
            [100_000_000., 0., 10.],
        ],
        triangles: vec![[0, 1, 2]],
    };
    let report =
        persistence::export_stl(&path, &[Tree::single(Value::Mesh(Arc::new(mesh)))]).unwrap();
    assert_eq!(report.open_edges, 3);
    assert!(!report.is_closed());
    let bytes = fs::read(path).unwrap();
    let read = |at: usize| f64::from(f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()));
    let n: [f64; 3] = std::array::from_fn(|axis| read(84 + axis * 4));
    let a: [f64; 3] = std::array::from_fn(|axis| read(96 + axis * 4));
    let b: [f64; 3] = std::array::from_fn(|axis| read(108 + axis * 4));
    let c: [f64; 3] = std::array::from_fn(|axis| read(120 + axis * 4));
    for p in [b, c] {
        let projection: f64 = (0..3).map(|axis| n[axis] * (p[axis] - a[axis])).sum();
        assert!(projection.abs() < 1.0e-6);
    }
    assert!((n.iter().map(|v| v * v).sum::<f64>() - 1.).abs() < 1.0e-6);
}

#[test]
fn binary_stl_reports_topology_after_separated_shells_round_to_contact() {
    fn box_at(x: f64) -> Tree {
        Tree::single(Value::Mesh(Arc::new(Mesh {
            vertices: [
                [-5., -5., 0.],
                [5., -5., 0.],
                [5., 5., 0.],
                [-5., 5., 0.],
                [-5., -5., 10.],
                [5., -5., 10.],
                [5., 5., 10.],
                [-5., 5., 10.],
            ]
            .map(|[px, py, pz]| [x + px, py, pz])
            .to_vec(),
            triangles: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        })))
    }

    let temp = TempDir::new();
    for (offset, expected_edges) in [(0., 0), (100_000., 4)] {
        let bodies = [box_at(offset), box_at(offset + 10.002)];
        assert!(persistence::mesh_stats(&bodies).unwrap().is_closed());
        let path = temp.0.join(format!("two-boxes-{offset}.stl"));
        let report = persistence::export_stl(&path, &bodies).unwrap();
        assert_eq!(report.triangles, 24);
        assert_eq!(report.non_manifold_edges, expected_edges);
        assert_eq!(report.open_edges, 0);
        assert_eq!(report.degenerate_triangles, 0);
        assert_eq!(report.is_closed(), expected_edges == 0);

        // Read vertices directly and independently count edge incidence on the
        // serialized data, avoiding reader auto-repair or tolerance settings.
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 84 + 24 * 50);
        let mut edges = std::collections::BTreeMap::new();
        for record in bytes[84..].as_chunks::<50>().0 {
            let points: [[u32; 3]; 3] = std::array::from_fn(|i| {
                std::array::from_fn(|axis| {
                    let start = 12 + i * 12 + axis * 4;
                    let bits = u32::from_le_bytes(record[start..start + 4].try_into().unwrap());
                    if f32::from_bits(bits) == 0. { 0 } else { bits }
                })
            });
            for i in 0..3 {
                let mut edge = [points[i], points[(i + 1) % 3]];
                edge.sort_unstable();
                *edges.entry(edge).or_insert(0) += 1;
            }
        }
        assert_eq!(
            edges.values().filter(|&&count| count > 2).count(),
            expected_edges
        );
    }
}

#[test]
fn binary_stl_still_preserves_the_destination_when_a_triangle_actually_collapses() {
    let temp = TempDir::new();
    let path = temp.0.join("existing.stl");
    let previous = b"previous output";
    fs::write(&path, previous).unwrap();
    let bodies = [Tree::single(Value::Mesh(Arc::new(Mesh {
        vertices: vec![
            [100_000., 0., 0.],
            [100_000.002, 0., 0.],
            [100_000., 1., 0.],
        ],
        triangles: vec![[0, 1, 2]],
    })))];
    assert_eq!(
        persistence::mesh_stats(&bodies)
            .unwrap()
            .degenerate_triangles,
        0
    );
    let error = persistence::export_stl(&path, &bodies).unwrap_err();
    assert!(error.contains("STL の座標精度"));
    assert_eq!(fs::read(path).unwrap(), previous);
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
}
