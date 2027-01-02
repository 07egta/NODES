//! STL/OBJ allocation-path regressions, exercising public file APIs.
use nodes::import::{parse_obj, parse_stl, read_file};
use nodes::model::{Mesh, Tree, Value};
use nodes::{persistence, stl_export};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("nodes-stl-obj-io-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn join(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tetra(x: f64) -> Mesh {
    Mesh {
        vertices: vec![[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.], [x, 0., 1.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
    }
}

fn binary(triangles: &[[[f32; 3]; 3]]) -> Vec<u8> {
    let mut bytes = vec![0; 80];
    bytes.extend_from_slice(&(triangles.len() as u32).to_le_bytes());
    for triangle in triangles {
        bytes.extend_from_slice(&[0; 12]);
        for p in triangle {
            for v in p {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&[0; 2]);
    }
    bytes
}

fn read(path: &Path) -> Mesh {
    read_file(path.to_str().unwrap(), &|| false).unwrap()
}

fn faces(mesh: &Mesh) -> Vec<[[f64; 3]; 3]> {
    mesh.triangles
        .iter()
        .map(|t| t.map(|i| mesh.vertices[i as usize]))
        .collect()
}

#[test]
fn compact_import_preserves_first_use_order_even_after_dropped_facets() {
    let good = [[2., 0., 0.], [0., 0., 0.], [0., 1., 0.]];
    let unused = [[4., 0., 0.], [2., 0., 0.], [3., 0., 0.]];
    let mesh = parse_stl(&binary(&[unused, good]), &|| false).unwrap();
    assert_eq!(mesh.vertices, good.map(|p| p.map(f64::from)));
    assert_eq!(mesh.triangles, [[0, 1, 2]]);

    let ordinary = parse_stl(&binary(&[good]), &|| false).unwrap();
    assert_eq!(mesh, ordinary);
}

#[test]
fn supported_obj_records_preserve_geometry_and_order() {
    let text = b"mtllib nonexistent.mtl\no sample\ng face\nusemtl black\n\
                 v 0 0 0\nv 1 0 0\nv 0 1 0\nv 20 20 20\n\
                 vt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\n\
                 f -4/-3/-1 -3/-2/-1 -2/-1/-1\n";
    let mesh = parse_obj(text, &|| false).unwrap();
    assert_eq!(mesh.vertices, [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]);
    assert_eq!(mesh.triangles, [[0, 1, 2]]);
    // Geometry-only import must not resolve external MTL paths.
}

#[test]
fn borrowed_writers_match_tree_writers_and_roundtrip_geometry() {
    let dir = TempDir::new();
    let bodies = [tetra(0.), tetra(3.)];
    let trees: Vec<_> = bodies
        .iter()
        .map(|m| Tree::single(Value::Mesh(Arc::new(m.clone()))))
        .collect();
    let expected: Vec<_> = bodies.iter().flat_map(faces).collect();
    for (format, name) in [
        (stl_export::OutputFormat::StlBinary, "binary.stl"),
        (stl_export::OutputFormat::StlAscii, "ascii.stl"),
        (stl_export::OutputFormat::Obj, "mesh.obj"),
    ] {
        let path = dir.join(name);
        let summary = stl_export::write_bodies(format, &path, &bodies, false).unwrap();
        assert_eq!(summary.triangles, 8);
        assert_eq!(faces(&read(&path)), expected);
        let reference = dir.join(&format!("tree-{name}"));
        match format {
            stl_export::OutputFormat::StlBinary => {
                let report = persistence::export_stl(&reference, &trees).unwrap();
                assert!(report.is_closed());
                let bytes = fs::read(&path).unwrap();
                assert_eq!(bytes, fs::read(reference).unwrap());
                assert_eq!(bytes.len(), 84 + 50 * 8);
                assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 8);
                // The first tetrahedron face lies in XY, wound clockwise.
                let normal_z = f32::from_le_bytes(bytes[92..96].try_into().unwrap());
                assert_eq!(normal_z, -1.);
                assert_eq!(&bytes[132..134], &[0, 0]);
            }
            stl_export::OutputFormat::Obj => {
                let report = persistence::export_obj(&reference, &trees).unwrap();
                assert!(report.is_closed());
                assert_eq!(fs::read(&path).unwrap(), fs::read(reference).unwrap());
            }
            _ => {}
        }
    }
}

#[test]
fn malformed_inputs_and_exports_never_return_partial_geometry() {
    let mut malformed = binary(&[[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]]);
    malformed.pop();
    assert!(parse_stl(&malformed, &|| false).is_err());
    let malformed = binary(&[[[f32::NAN, 0., 0.], [1., 0., 0.], [0., 1., 0.]]]);
    assert!(parse_stl(&malformed, &|| false).is_err());
    assert!(parse_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 -4\n", &|| false).is_err());
    let dir = TempDir::new();
    let mut invalid = tetra(0.);
    invalid.triangles[0][2] = u32::MAX;
    for (format, name) in [
        (stl_export::OutputFormat::StlBinary, "invalid.stl"),
        (stl_export::OutputFormat::StlAscii, "invalid-ascii.stl"),
        (stl_export::OutputFormat::Obj, "invalid.obj"),
    ] {
        let path = dir.join(name);
        fs::write(&path, b"previous file").unwrap();
        assert!(
            stl_export::write_bodies(format, &path, std::slice::from_ref(&invalid), false).is_err()
        );
        assert_eq!(fs::read(path).unwrap(), b"previous file");
    }
}

#[test]
fn streamed_binary_and_slice_parsers_agree_on_valid_and_corrupt_files() {
    let dir = TempDir::new();
    let path = dir.join("stream.stl");
    let mut bytes = binary(&[
        [[4., 0., 0.], [2., 0., 0.], [3., 0., 0.]],
        [[2., 0., 0.], [0., 0., 0.], [0., 1., 0.]],
    ]);
    bytes[..5].copy_from_slice(b"solid");
    fs::write(&path, &bytes).unwrap();
    let expected = parse_stl(&bytes, &|| false).unwrap();
    assert_eq!(read(&path), expected);

    for padding in 4..=16 {
        let mut padded = bytes.clone();
        padded.extend((0..padding).map(|i| (i as u8).wrapping_mul(29).wrapping_add(7)));
        fs::write(&path, &padded).unwrap();
        assert_eq!(read(&path), expected, "file padding {padding}");
        assert_eq!(
            parse_stl(&padded, &|| false).unwrap(),
            expected,
            "slice padding {padding}"
        );
    }
    for padding in [1usize, 2, 3, 17, 128] {
        let mut padded = bytes.clone();
        padded.resize(bytes.len() + padding, 0);
        fs::write(&path, &padded).unwrap();
        assert!(
            read_file(path.to_str().unwrap(), &|| false).is_err(),
            "file padding {padding}"
        );
        assert!(
            parse_stl(&padded, &|| false).is_err(),
            "slice padding {padding}"
        );
    }
    for cut in [1usize, 2, 49, 50] {
        let truncated = &bytes[..bytes.len() - cut];
        fs::write(&path, truncated).unwrap();
        assert!(
            read_file(path.to_str().unwrap(), &|| false).is_err(),
            "file truncated {cut}"
        );
        assert!(
            parse_stl(truncated, &|| false).is_err(),
            "slice truncated {cut}"
        );
    }
    let mut wrong_count = bytes.clone();
    wrong_count[80..84].copy_from_slice(&1u32.to_le_bytes());
    fs::write(&path, &wrong_count).unwrap();
    assert!(read_file(path.to_str().unwrap(), &|| false).is_err());
    assert!(parse_stl(&wrong_count, &|| false).is_err());
}

#[test]
fn streamed_binary_cancellation_and_declared_limit_are_checked() {
    let dir = TempDir::new();
    let path = dir.join("cancel.stl");
    let faces = 10_000;
    let triangle = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
    fs::write(&path, binary(&vec![triangle; faces])).unwrap();
    let checks = std::cell::Cell::new(0usize);
    let stop = || {
        checks.set(checks.get() + 1);
        checks.get() >= 3
    };
    assert!(read_file(path.to_str().unwrap(), &stop).is_err());

    // Sparse, exact-length binary file whose declared count exceeds the
    // application limit. Reject it before reading/allocating facet data.
    let count = (nodes::model::MAX_TRIANGLES + 1) as u32;
    let file = fs::File::create(&path).unwrap();
    file.set_len(84 + 50 * u64::from(count)).unwrap();
    drop(file);
    let mut header = [0u8; 84];
    header[80..].copy_from_slice(&count.to_le_bytes());
    let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, &header).unwrap();
    drop(file);
    assert!(read_file(path.to_str().unwrap(), &|| false).is_err());
}
