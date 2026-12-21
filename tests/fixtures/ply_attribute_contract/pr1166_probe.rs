//! Optional test for #1166 or its integrated successor. Copy into tests/ before use.
use nodes::import::ply;
use std::fs;
use std::path::Path;

const VERTICES: [[f64; 3]; 4] = [
    [1.25, -2.5, 0.125],
    [4.75, -2.5, 0.125],
    [1.25, 2.0, 0.125],
    [1.25, -2.5, 3.625],
];
const FACES: [[u32; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
const RGB: [[u8; 3]; 4] = [[0, 17, 255], [255, 1, 128], [12, 200, 3], [5, 9, 42]];

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ply_attribute_contract")
        .join(name);
    fs::read(path).unwrap()
}

#[test]
fn attributed_document_preserves_original_rgb_in_every_encoding() {
    for encoding in ["ascii", "le", "be"] {
        let bytes = fixture(&format!("rgb_{encoding}.ply"));
        let document = ply::parse(&bytes, &|| false).unwrap();
        assert_eq!(document.mesh.vertices, VERTICES);
        assert_eq!(document.mesh.triangles, FACES);
        assert_eq!(document.vertex_colors.as_deref(), Some(RGB.as_slice()));
        assert!(ply::parse_mesh(&bytes, &|| false).is_err());
    }
}

#[test]
fn valid_unsupported_properties_are_rejected_explicitly() {
    for encoding in ["ascii", "le", "be"] {
        for (kind, reason) in [
            ("normal", "Unsupported PLY vertex property: nx"),
            ("extra", "Unsupported PLY vertex property: confidence"),
            ("point", "Invalid or unsupported PLY header"),
        ] {
            let bytes = fixture(&format!("{kind}_{encoding}.ply"));
            let error = ply::parse(&bytes, &|| false).unwrap_err();
            assert!(error.contains(reason), "{kind}/{encoding}: {error}");
        }
    }
    for (name, reason) in [
        ("zero_face_ascii.ply", "PLY face count outside triangle mesh limits"),
        ("face_extra_ascii.ply", "Invalid or unsupported PLY header"),
    ] {
        let error = ply::parse(&fixture(name), &|| false).unwrap_err();
        assert!(error.contains(reason), "{name}: {error}");
    }
}
