//! PLY encodes the original f64 vertices and indices, not an STL-style welded triangle soup.
use nodes::model::Mesh;
use nodes::stl_export::{OutputFormat, encode_ply, numbered_path, write_bodies_colored};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static SERIAL: AtomicU64 = AtomicU64::new(0);
struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let n = SERIAL.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("nodes-indexed-ply-{}-{n}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sliver() -> Mesh {
    // Both X coordinates in the same 1e-6 mm weld bucket, but the long face has area 2e-6 mm².
    Mesh {
        vertices: vec![[1e-7, 0., 0.], [2e-7, 0., 0.], [0., 40., 0.]],
        triangles: vec![[0, 1, 2]],
    }
}

fn check_payload(bytes: &[u8], mesh: &Mesh, rgb: bool) {
    let end = b"end_header\n";
    let offset = bytes.windows(end.len()).position(|w| w == end).unwrap() + end.len();
    let header = std::str::from_utf8(&bytes[..offset]).unwrap();
    assert!(header.contains("property double x\n") && header.contains("element face 1\n"));
    let vertex_size = 24 + if rgb { 3 } else { 0 };
    assert_eq!(bytes.len(), offset + vertex_size * 3 + 13);
    for (record, expected) in bytes[offset..]
        .chunks_exact(vertex_size)
        .take(3)
        .zip(&mesh.vertices)
    {
        for (part, x) in record[..24].chunks_exact(8).zip(expected) {
            assert_eq!(u64::from_le_bytes(part.try_into().unwrap()), x.to_bits());
        }
    }
    let face = &bytes[offset + vertex_size * 3..];
    assert_eq!(face[0], 3);
    let corners: Vec<_> = face[1..]
        .chunks_exact(4)
        .map(|i| u32::from_le_bytes(i.try_into().unwrap()))
        .collect();
    assert_eq!(corners, [0, 1, 2]);
}

#[test]
fn f64_ply_preserves_distinct_close_vertices_and_original_winding() {
    let mesh = sliver();
    let bytes = encode_ply(std::slice::from_ref(&mesh), false).unwrap();
    check_payload(&bytes, &mesh, false);
}

#[test]
fn colored_split_ply_emits_both_bodies_with_their_exact_f64_coordinates() {
    let first = sliver();
    let mut second = sliver();
    for xyz in &mut second.vertices {
        xyz[2] = 20.;
    }
    let temporary = Temporary::new();
    let base = temporary.0.join("slivers.ply");
    let summary = write_bodies_colored(
        OutputFormat::Ply,
        &base,
        &[first.clone(), second.clone()],
        true,
        true,
    )
    .unwrap();
    assert_eq!(summary.triangles, 2);
    assert_eq!(
        summary.files,
        [numbered_path(&base, 1, 2), numbered_path(&base, 2, 2)]
    );
    for (path, mesh) in summary.files.iter().zip([&first, &second]) {
        check_payload(&fs::read(path).unwrap(), mesh, true);
    }
}

#[test]
fn truly_degenerate_or_invalid_ply_is_still_refused() {
    let mut mesh = sliver();
    mesh.vertices[1] = mesh.vertices[0];
    assert!(encode_ply(&[mesh.clone()], false).is_err());
    mesh.vertices[1][0] = 1.;
    mesh.triangles[0][1] = 0;
    assert!(encode_ply(&[mesh.clone()], false).is_err());
    mesh.triangles[0][1] = 3;
    assert!(encode_ply(&[mesh.clone()], false).is_err());
    mesh.triangles[0][1] = 1;
    mesh.vertices[1][0] = f64::INFINITY;
    assert!(encode_ply(&[mesh], false).is_err());
}

#[test]
fn stl_still_enforces_its_welded_print_precision() {
    let temporary = Temporary::new();
    let path = temporary.0.join("sliver.stl");
    for format in [OutputFormat::StlBinary, OutputFormat::StlAscii] {
        assert!(write_bodies_colored(format, &path, &[sliver()], false, false).is_err());
        assert!(!path.exists());
    }
}
