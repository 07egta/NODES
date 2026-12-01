//! A mesh may have storage vertices that no printable triangle references.
use nodes::model::Mesh;
use nodes::stl_export::{ExportOptions, Level, OutputFormat, check_bodies, prepare_bodies, write_bodies};
use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};

static SERIAL: AtomicU64 = AtomicU64::new(0);

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let id = SERIAL.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("nodes-face-bounds-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mesh_with_unused_vertex() -> Mesh {
    Mesh {
        // The four referenced points make a positive, closed tetrahedron.
        vertices: vec![[0., 0., 4.], [2., 0., 4.], [0., 3., 4.], [0., 0., 9.], [100., -120., -50.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}

#[test]
fn binary_stl_bed_placement_uses_the_triangles_actually_written() {
    let source = mesh_with_unused_vertex();
    let options = ExportOptions::default();
    let prepared = prepare_bodies(&[source.clone()], &options).unwrap();
    let tmp = Temporary::new();
    let path = tmp.0.join("part.stl");
    write_bodies(OutputFormat::StlBinary, &path, &prepared, false).unwrap();
    let bytes = fs::read(path).unwrap();
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
    assert_eq!(count, 4);
    assert_eq!(bytes.len(), 84 + 50 * count as usize);
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for tri in bytes[84..].chunks_exact(50) {
        for corner in tri[12..48].chunks_exact(12) {
            for (axis, coordinate) in corner.chunks_exact(4).enumerate() {
                let v = f32::from_le_bytes(coordinate.try_into().unwrap());
                lo[axis] = lo[axis].min(v);
                hi[axis] = hi[axis].max(v);
            }
        }
    }
    eprintln!("serialized faces min={lo:?} max={hi:?}");
    assert_eq!(lo, [-1.0, -1.5, 0.0]);
    assert_eq!(hi, [1.0, 1.5, 5.0]);
    assert_eq!(prepared[0].triangles, source.triangles);
    assert_eq!(prepared[0].vertices.len(), source.vertices.len());
    assert_eq!(source.vertices[4], [100., -120., -50.]);
}

#[test]
fn suggested_bed_size_excludes_unreferenced_vertices() {
    let source = mesh_with_unused_vertex();
    let (checks, stats) = check_bodies(&[source], 20.0).unwrap();
    eprintln!("surface footprint={:?}", stats.size_mm);
    assert_eq!(stats.size_mm, [2., 3., 5.]);
    assert!(!checks.iter().any(|check| check.level == Level::Error), "{checks:?}");
}

#[test]
fn no_bed_option_keeps_the_existing_scale_only_semantics() {
    let source = mesh_with_unused_vertex();
    let options = ExportOptions { scale: 2., place_on_bed: false, ..ExportOptions::default() };
    let prepared = prepare_bodies(&[source], &options).unwrap();
    assert_eq!(prepared[0].vertices[0], [0., 0., 8.]);
    assert_eq!(prepared[0].vertices[4], [200., -240., -100.]);
}

#[test]
fn ignoring_unused_vertices_for_bounds_does_not_bypass_export_validation() {
    let mut bad_index = mesh_with_unused_vertex();
    bad_index.triangles[0][0] = 21;
    assert!(check_bodies(&[bad_index], 20.).is_err());
    let mut nonfinite = mesh_with_unused_vertex();
    nonfinite.vertices[4][0] = f64::NAN;
    assert!(check_bodies(&[nonfinite], 20.).is_err());
}
