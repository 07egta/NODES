//! Independent trimesh fixture and indexed PLY round-trip expectations.
use nodes::import::{Format, format_of, ply, read_file};
use nodes::model::Mesh;
use nodes::stl_export::{BODY_PALETTE, encode_ply};
use std::cell::Cell;
use std::path::Path;

const FOREIGN: &str = include_str!("fixtures/interop/trimesh-offset-tetrahedron.ply");

fn expected() -> Mesh {
    Mesh {
        vertices: vec![
            [10.25, -2.5, 0.125],
            [12.25, -2.5, 0.125],
            [10.25, 0.5, 0.125],
            [10.25, -2.5, 4.125],
        ],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}

fn assert_mesh(actual: &Mesh, expected: &Mesh) {
    assert_eq!(actual.vertices, expected.vertices);
    assert_eq!(actual.triangles, expected.triangles);
}

#[test]
fn external_ascii_fixture_and_native_file_path() {
    assert_eq!(format_of(Path::new("example.PLY")), Some(Format::Ply));
    let doc = ply::parse(FOREIGN.as_bytes(), &|| false).unwrap();
    assert!(doc.vertex_colors.is_none());
    assert_mesh(&doc.mesh, &expected());
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/interop/trimesh-offset-tetrahedron.ply");
    assert_mesh(
        &read_file(path.to_str().unwrap(), &|| false).unwrap(),
        &expected(),
    );
    let bytes = encode_ply(&[doc.mesh], false).unwrap();
    assert_mesh(&ply::parse_mesh(&bytes, &|| false).unwrap(), &expected());
}

#[test]
fn f64_roundtrip_does_not_weld_or_reorder() {
    let mesh = Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [0.0000002, 0.0, 0.0],
            [0.0, 100.12345678901234, 0.0],
            [0.0, 0.0, 0.0],
            [5.0, 6.0, 7.0],
        ],
        triangles: vec![[0, 1, 2], [3, 2, 4]],
    };
    let bytes = encode_ply(std::slice::from_ref(&mesh), false).unwrap();
    let decoded = ply::parse_mesh(&bytes, &|| false).unwrap();
    assert_mesh(&decoded, &mesh);
    for (actual, original) in decoded.vertices.iter().zip(&mesh.vertices) {
        assert_eq!(actual.map(f64::to_bits), original.map(f64::to_bits));
    }
}

#[test]
fn multiple_bodies_and_colors_remain_explicit() {
    let first = expected();
    let mut second = expected();
    for point in &mut second.vertices {
        point[0] += 100.;
    }
    let bytes = encode_ply(&[first.clone(), second.clone()], true).unwrap();
    let doc = ply::parse(&bytes, &|| false).unwrap();
    assert_eq!(
        doc.mesh.vertices,
        [first.vertices, second.vertices].concat()
    );
    let mut faces = first.triangles;
    faces.extend(second.triangles.into_iter().map(|t| t.map(|i| i + 4)));
    assert_eq!(doc.mesh.triangles, faces);
    assert_eq!(
        doc.vertex_colors.unwrap(),
        [vec![BODY_PALETTE[0]; 4], vec![BODY_PALETTE[1]; 4]].concat()
    );
    assert!(ply::parse_mesh(&bytes, &|| false).is_err());
}

#[test]
fn big_endian_and_reordered_properties() {
    let mut bytes = b"ply\r\nformat binary_big_endian 1.0\r\nelement vertex 3\r\nproperty double z\r\nproperty float y\r\nproperty double x\r\nelement face 1\r\nproperty list uchar int vertex_index\r\nend_header\r\n".to_vec();
    for [x, y, z] in [
        [0.25_f64, 0.5_f64, 1.25_f64],
        [3., 0.5, 1.25],
        [0.25, 2., 1.25],
    ] {
        bytes.extend_from_slice(&z.to_be_bytes());
        bytes.extend_from_slice(&(y as f32).to_be_bytes());
        bytes.extend_from_slice(&x.to_be_bytes());
    }
    bytes.push(3);
    for index in [0_i32, 2, 1] {
        bytes.extend_from_slice(&index.to_be_bytes());
    }
    let doc = ply::parse(&bytes, &|| false).unwrap();
    assert_eq!(
        doc.mesh.vertices,
        vec![[0.25, 0.5, 1.25], [3., 0.5, 1.25], [0.25, 2., 1.25]]
    );
    assert_eq!(doc.mesh.triangles, vec![[0, 2, 1]]);
}

#[test]
fn rejects_bad_headers_bodies_and_attributes_without_partial_success() {
    for (from, to) in [
        ("element vertex 4", "element vertex 250001"),
        ("element face 4", "element face 500001"),
        ("property float y", "property float x"),
        ("property float y", "property float ny"),
        ("property float z", "property float z\nproperty uchar red"),
        ("format ascii 1.0", "format ascii 2.0"),
        ("10.25000000 -2.50000000", "NaN -2.50000000"),
        ("3 0 2 1", "3 -1 2 1"),
        ("3 0 2 1", "3 4 2 1"),
        ("3 0 2 1", "3 0 0 1"),
        ("3 0 2 1", "4 0 2 1 3"),
        ("3 1 2 3", "3 1 2"),
    ] {
        let bad = FOREIGN.replacen(from, to, 1);
        assert_ne!(bad, FOREIGN);
        assert!(ply::parse(bad.as_bytes(), &|| false).is_err(), "{from}");
    }
    assert!(ply::parse(format!("{FOREIGN}3 0 1 2").as_bytes(), &|| false).is_err());
    let bytes = encode_ply(&[expected()], false).unwrap();
    assert!(ply::parse(&bytes[..bytes.len() - 1], &|| false).is_err());
    let mut extra = bytes;
    extra.push(0);
    assert!(ply::parse(&extra, &|| false).is_err());
    let long_header = format!("ply\ncomment {}\n", "a".repeat(65536));
    assert!(ply::parse(long_header.as_bytes(), &|| false).is_err());
}

#[test]
fn cancellation_is_checked_inside_vertex_decoding() {
    let mut mesh = expected();
    mesh.vertices.resize(1_025, [1., 2., 3.]);
    let bytes = encode_ply(&[mesh], false).unwrap();
    let calls = Cell::new(0);
    let stopped = || {
        calls.set(calls.get() + 1);
        calls.get() >= 4
    };
    assert!(ply::parse(&bytes, &stopped).is_err());
    assert_eq!(calls.get(), 4);
}
