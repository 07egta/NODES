//! Filesystem-bound OBJ/MTL audit, complementary to the corner-index fixtures.
//! Current public Mesh I/O is geometry-only. These tests do not claim MTL support.
use nodes::import::read_file;
use nodes::model::{Mesh, Tree, Value};
use nodes::persistence::export_obj;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const OBJ: &str = "mtllib fixture.mtl\n\
v 2 1 0\n\
v 5 1 0\n\
v 2 3 0\n\
vt 0 0\n\
vt 1 0\n\
vt 0 1\n\
vn 0 0 1\n\
usemtl copper\n\
f -3/-3/-1 -2/-2/-1 -1/-1/-1\n";
const MTL: &[u8] = b"newmtl copper\nKd 0.75 0.5 0.25\n";
const EXPECTED: [[f64; 3]; 3] = [[2., 1., 0.], [5., 1., 0.], [2., 3., 0.]];

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-obj-mtl-sidecar-{}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn entries(&self) -> Vec<OsString> {
        let mut names: Vec<_> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort_unstable();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(path: &Path) -> Mesh {
    read_file(path.to_str().unwrap(), &|| false).unwrap()
}

fn assert_triangle(mesh: &Mesh) {
    assert_eq!(mesh.vertices.len(), 3);
    assert_eq!(mesh.triangles.len(), 1);
    let actual = mesh.triangles[0].map(|i| mesh.vertices[i as usize]);
    assert!(
        (0..3).any(|shift| (0..3).all(|i| actual[i] == EXPECTED[(i + shift) % 3])),
        "missing or reversed triangle: {actual:?}"
    );
}

#[test]
fn obj_geometry_is_independent_of_external_mtl_file_state() {
    let dir = TempDir::new();
    let obj = dir.join("fixture.obj");
    let mtl = dir.join("fixture.mtl");
    fs::write(&obj, OBJ).unwrap();

    // Real sibling file transitions, not just parse_obj on an in-memory string.
    fs::write(&mtl, MTL).unwrap();
    let present = read(&obj);
    assert_triangle(&present);
    assert_eq!(fs::read(&mtl).unwrap(), MTL);

    fs::remove_file(&mtl).unwrap();
    assert!(!mtl.exists());
    let absent = read(&obj);
    assert_eq!(absent, present);
    assert!(!mtl.exists());

    let invalid = b"not an MTL file\n\xff\x00\n";
    fs::write(&mtl, invalid).unwrap();
    assert_eq!(read(&obj), present);
    assert_eq!(fs::read(&mtl).unwrap(), invalid);

    fs::remove_file(&mtl).unwrap();
    fs::create_dir(&mtl).unwrap();
    assert_eq!(read(&obj), present);
    assert!(mtl.is_dir());

    // Restore a valid sidecar and confirm the same geometry again.
    fs::remove_dir(&mtl).unwrap();
    fs::write(&mtl, MTL).unwrap();
    assert_eq!(read(&obj), present);
}

#[test]
fn geometry_only_obj_export_does_not_publish_or_overwrite_mtl() {
    let source = TempDir::new();
    let obj = source.join("fixture.obj");
    fs::write(&obj, OBJ).unwrap();
    fs::write(source.join("fixture.mtl"), MTL).unwrap();
    let mesh = read(&obj);
    assert_triangle(&mesh);
    let trees = [Tree::single(Value::Mesh(Arc::new(mesh)))];

    let destination = TempDir::new();
    let output = destination.join("export.obj");
    let sidecar = destination.join("export.mtl");
    let report = export_obj(&output, &trees).unwrap();
    assert_eq!(report.triangles, 1);
    assert_eq!(destination.entries(), [OsString::from("export.obj")]);
    assert!(!sidecar.exists());

    let text = fs::read_to_string(&output).unwrap();
    assert!(
        !text.lines().any(|line| matches!(
            line.split_whitespace().next(),
            Some("mtllib" | "usemtl" | "vt" | "vn")
        )),
        "geometry-only export must not imply retained attributes"
    );
    assert_triangle(&read(&output));

    // A pre-existing user-owned sidecar is not an export target.
    let sentinel = b"newmtl existing\nKd 0.1 0.2 0.3\n";
    fs::write(&sidecar, sentinel).unwrap();
    let report = export_obj(&output, &trees).unwrap();
    assert_eq!(report.triangles, 1);
    assert_eq!(fs::read(&sidecar).unwrap(), sentinel);
    assert_eq!(fs::read(source.join("fixture.mtl")).unwrap(), MTL);
    assert_eq!(
        destination.entries(),
        [OsString::from("export.mtl"), OsString::from("export.obj")]
    );
    assert_triangle(&read(&output));
}
