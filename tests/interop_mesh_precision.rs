use nodes::export_3dm::encode_meshes;
use nodes::import::{parse_3dm, parse_3mf, parse_obj, parse_stl};
use nodes::model::Mesh;
use nodes::stl_export::{OutputFormat, encode_3mf, write_bodies};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nodes-interop-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assert_tetrahedron(mesh: &Mesh) {
    assert_eq!(mesh.vertices.len(), 4);
    assert_eq!(mesh.triangles.len(), 4);
    for expected in [
        [1.25, -2.5, 0.5],
        [3.25, -2.5, 0.5],
        [1.25, 0.5, 0.5],
        [1.25, -2.5, 4.5],
    ] {
        assert!(mesh.vertices.iter().any(|actual| {
            actual
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() <= 1e-8)
        }));
    }
    let mut edges = BTreeMap::new();
    for &[a, b, c] in &mesh.triangles {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            assert!((u as usize) < mesh.vertices.len());
            assert!((v as usize) < mesh.vertices.len());
            assert_ne!(u, v);
            *edges.entry((u.min(v), u.max(v))).or_insert(0) += 1;
        }
    }
    assert_eq!(edges.len(), 6);
    assert!(edges.values().all(|&count| count == 2));
    let volume = nodes::mesh_fabrication::signed_volume(mesh, &|| false).unwrap();
    assert!((volume - 4.).abs() <= 1e-8, "signed volume: {volume}");
}

#[test]
fn independent_obj_fixture_roundtrips_across_four_mesh_formats() {
    let bytes = include_bytes!("fixtures/interop/offset-tetrahedron.obj");
    let original = parse_obj(bytes, &|| false).unwrap();
    assert_tetrahedron(&original);
    let dir = Scratch::new();
    for (name, format) in [
        ("binary.stl", OutputFormat::StlBinary),
        ("ascii.stl", OutputFormat::StlAscii),
        ("mesh.obj", OutputFormat::Obj),
    ] {
        let path = dir.0.join(name);
        write_bodies(format, &path, std::slice::from_ref(&original), false).unwrap();
        let encoded = fs::read(path).unwrap();
        let imported = if format == OutputFormat::Obj {
            parse_obj(&encoded, &|| false).unwrap()
        } else {
            parse_stl(&encoded, &|| false).unwrap()
        };
        assert_tetrahedron(&imported);
    }
    let encoded = encode_3mf(std::slice::from_ref(&original)).unwrap();
    assert_tetrahedron(&parse_3mf(&encoded, &|| false).unwrap());
    let (encoded, warnings) = encode_meshes(&[original]).unwrap();
    assert!(warnings.is_empty());
    assert_tetrahedron(&parse_3dm(&encoded, &|| false).unwrap());
}

#[test]
fn external_opennurbs_mesh_retains_geometry_after_reencoding() {
    // Provenance and distribution terms: docs/development/3DM_MESH_IMPORT.md.
    let source = include_bytes!("fixtures/opennurbs/v7_my_mesh.3dm");
    let original = parse_3dm(source, &|| false).unwrap();
    assert_eq!(original.vertices.len(), 9);
    assert_eq!(original.triangles.len(), 6);
    assert!(original.vertices.contains(&[1., 1.5, 5.]));
    let (encoded, warnings) = encode_meshes(std::slice::from_ref(&original)).unwrap();
    assert!(warnings.is_empty());
    let back = parse_3dm(&encoded, &|| false).unwrap();
    assert_eq!(back.triangles, original.triangles);
    assert_eq!(back.vertices.len(), original.vertices.len());
    for (actual, expected) in back.vertices.iter().zip(&original.vertices) {
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() <= 1e-6)
        );
    }
}
