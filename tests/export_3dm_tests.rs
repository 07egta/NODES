//! Public round-trip checks for the Rhino `.3dm` mesh export path.
use nodes::export_3dm::{encode_meshes, meshes_from_trees, write_meshes};
use nodes::import::parse_3dm;
use nodes::model::{Mesh, Tree, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let number = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("nodes-export-3dm-{}-{number}", std::process::id()));
        fs::create_dir_all(&path).expect("create temporary directory");
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cube() -> Mesh {
    Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ],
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
    }
}

#[test]
fn tree_mesh_round_trips_through_3dm_and_parse_3dm() {
    let expected = cube();
    let tree = Tree::single(Value::Mesh(Arc::new(expected.clone())));
    let meshes = meshes_from_trees(&[tree]);
    assert_eq!(meshes.len(), 1);

    let (bytes, warnings) = encode_meshes(&meshes).expect("cube encodes");
    assert!(warnings.is_empty());
    let imported = parse_3dm(&bytes, &|| false).expect("NODES import reads the archive");
    assert_eq!(imported.vertices.len(), 8);
    assert_eq!(imported.triangles.len(), 12);
    for (actual, expected) in imported.vertices.iter().zip(&expected.vertices) {
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() <= 1.0e-9, "vertex {a} != {e}");
        }
    }
    for triangle in &imported.triangles {
        assert!(triangle.iter().all(|index| *index < 8));
    }
}

#[test]
fn write_meshes_writes_the_encoded_archive_and_reports_its_size() {
    let directory = TempDir::new();
    let path = directory.file("cube.3dm");
    let (expected, _) = encode_meshes(&[cube()]).expect("cube encodes");

    let written = write_meshes(&path, &[cube()]).expect("cube writes");
    assert_eq!(written, expected.len() as u64);
    assert_eq!(fs::read(&path).expect("read written archive"), expected);
}

#[test]
fn a_rejected_mesh_leaves_no_partial_file() {
    let directory = TempDir::new();
    let path = directory.file("rejected.3dm");
    let mut bad = cube();
    bad.vertices[0][0] = f64::NAN;

    let error = write_meshes(&path, &[bad]).expect_err("non-finite mesh is refused");
    assert!(error.contains("有限でない値"));
    assert!(!path.exists(), "a rejected mesh must not create a file");
    let leftovers = fs::read_dir(&directory.0)
        .expect("read temporary directory")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".morphlet-")
        })
        .count();
    assert_eq!(leftovers, 0, "no staging file is left behind");
}
