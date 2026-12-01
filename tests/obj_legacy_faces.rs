//! Wavefront historically read the superseded face-outline keyword as a polygon face.
use nodes::import::parse_obj;
use nodes::mesh_fabrication::{audit, signed_volume};

const MIXED: &str = concat!(
    "# two tetrahedra\n",
    "o Modern\nv 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\n",
    "f 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n",
    "o Legacy\nv 10 0 0\nv 11 0 0\nv 10 1 0\nv 10 0 1\n",
    "fo 5 7 6\nfo -4 -3 -1\nfo 5 8 \\\n 7\nfo -3 -2 -1\n",
);

#[test]
fn mixed_modern_and_legacy_faces_do_not_silently_drop_a_model() {
    let model = parse_obj(MIXED.as_bytes(), &|| false).unwrap();
    let canonical = parse_obj(MIXED.replace("\nfo ", "\nf ").as_bytes(), &|| false).unwrap();
    eprintln!(
        "mixed closed mesh: {} vertices and {} triangles",
        model.vertices.len(),
        model.triangles.len()
    );
    assert_eq!(model.vertices.len(), 8);
    assert_eq!(model.triangles.len(), 8);
    assert_eq!(model.vertices, canonical.vertices);
    assert_eq!(model.triangles, canonical.triangles);
    assert!(audit(&model, &|| false).unwrap().closed_oriented());
    assert!((signed_volume(&model, &|| false).unwrap() - 1.0 / 3.0).abs() < 1e-12);
}

#[test]
fn invalid_legacy_face_fails_under_the_same_index_and_polygon_checks() {
    for invalid in ["0 2 3", "1 2 99", "1 1 2"] {
        let result = parse_obj(format!("{MIXED}fo {invalid}\n").as_bytes(), &|| false);
        assert!(
            result.is_err(),
            "invalid legacy face {invalid} dropped instead of rejected"
        );
    }
}

#[test]
fn unrelated_point_line_material_statements_remain_ignored() {
    let mesh = parse_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\no triangle\nusemtl dark\np 1\nl 1 2\nf 1 2 3\n",
        &|| false,
    )
    .unwrap();
    assert_eq!(mesh.vertices.len(), 3);
    assert_eq!(mesh.triangles.len(), 1);
}
