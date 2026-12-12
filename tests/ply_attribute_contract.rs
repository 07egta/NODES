//! Independent PLY 1.0 fixtures: geometry, attributes, and explicit loss boundaries.
use nodes::import::{format_of, read_file};
use nodes::model::Mesh;
use nodes::stl_export::encode_ply;
use std::path::{Path, PathBuf};

const VERTICES: [[f64; 3]; 4] = [
    [1.25, -2.5, 0.125],
    [4.75, -2.5, 0.125],
    [1.25, 2.0, 0.125],
    [1.25, -2.5, 3.625],
];
const FACES: [[u32; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];

fn mesh() -> Mesh {
    Mesh {
        vertices: VERTICES.to_vec(),
        triangles: FACES.to_vec(),
    }
}

fn split_ply(bytes: &[u8]) -> (&str, &[u8]) {
    let marker = b"end_header\n";
    let end = bytes
        .windows(marker.len())
        .position(|window| window == marker)
        .expect("PLY header terminator")
        + marker.len();
    (std::str::from_utf8(&bytes[..end]).unwrap(), &bytes[end..])
}

fn schema(header: &str) -> Vec<&str> {
    header
        .lines()
        .filter(|line| !line.starts_with("comment "))
        .collect()
}

fn assert_reference(actual: &[u8], expected: &[u8]) {
    let (actual_header, actual_body) = split_ply(actual);
    let (expected_header, expected_body) = split_ply(expected);
    assert_eq!(schema(actual_header), schema(expected_header));
    assert_eq!(actual_body, expected_body, "independent binary payload");
}

#[test]
fn binary_le_export_matches_independent_xyz_payload() {
    let actual = encode_ply(&[mesh()], false).unwrap();
    let expected = include_bytes!("fixtures/ply_attribute_contract/xyz_le.ply");
    assert_reference(&actual, expected);
}

#[test]
fn palette_rgb_is_generated_not_arbitrary_vertex_color_preservation() {
    let actual = encode_ply(&[mesh()], true).unwrap();
    let expected = include_bytes!("fixtures/ply_attribute_contract/palette_le.ply");
    assert_reference(&actual, expected);
}

#[test]
fn point_only_input_is_not_a_supported_mesh_export() {
    let points = Mesh {
        vertices: VERTICES.to_vec(),
        triangles: Vec::new(),
    };
    for colored in [false, true] {
        assert!(encode_ply(std::slice::from_ref(&points), colored).is_err());
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ply_attribute_contract")
        .join(name)
}

#[test]
fn native_import_scope_and_loss_boundary() {
    let supported = format_of(&fixture("xyz_ascii.ply")).is_some();
    if !supported {
        eprintln!("PLY native import unavailable; this is not a round-trip pass");
    }
    for encoding in ["ascii", "le", "be"] {
        let path = fixture(&format!("xyz_{encoding}.ply"));
        let result = read_file(path.to_str().unwrap(), &|| false);
        if supported {
            let actual = result.unwrap();
            assert_eq!(actual.vertices, VERTICES);
            assert_eq!(actual.triangles, FACES);
        } else {
            assert!(result.is_err(), "unregistered PLY unexpectedly imported");
        }
        // This is the geometry-only Mesh API, not an attributed-document API.
        // It must not report success while silently losing these attributes.
        for kind in ["rgb", "normal", "extra", "point"] {
            let path = fixture(&format!("{kind}_{encoding}.ply"));
            assert!(
                read_file(path.to_str().unwrap(), &|| false).is_err(),
                "{kind}/{encoding}: geometry-only API must not silently lose data"
            );
        }
    }
    for name in [
        "zero_face_ascii.ply",
        "face_extra_ascii.ply",
        "palette_le.ply",
    ] {
        let path = fixture(name);
        assert!(read_file(path.to_str().unwrap(), &|| false).is_err());
    }
}
