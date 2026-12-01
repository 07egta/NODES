use nodes::kernel_bridge::step_import_document;
use solidcraft_kernel::measure;

const BOX: &str = include_str!("fixtures/step/faceted-polygon-box.step");

#[test]
fn planar_polygon_faces_stay_closed_with_either_bound_orientation() {
    let reversed = BOX
        .replace(
            "#23=POLY_LOOP('',(#14,#15,#16,#17));",
            "#23=POLY_LOOP('',(#17,#16,#15,#14));",
        )
        .replace(
            "#24=FACE_OUTER_BOUND('',#23,.T.);",
            "#24=FACE_OUTER_BOUND('',#23,.F.);",
        );
    assert_ne!(BOX, reversed);
    for text in [BOX, &reversed] {
        let imported = step_import_document(text, &|| false).unwrap();
        assert!(imported.warnings.is_empty());
        let [body] = imported.bodies.as_slice() else {
            panic!("expected one body");
        };
        assert!(body.closed);
        assert_eq!(body.file_faces, 6);
        assert_eq!(body.body.shell_count(), 1);
        let volume = measure(&body.body).unwrap().volume;
        assert!((volume - 30.).abs() < 1e-6, "got {volume} mm³");
    }
}

#[test]
fn real_winding_error_is_not_healed_by_edge_reuse() {
    let invalid = BOX.replace(
        "#23=POLY_LOOP('',(#14,#15,#16,#17));",
        "#23=POLY_LOOP('',(#17,#16,#15,#14));",
    );
    assert_ne!(BOX, invalid);
    assert!(step_import_document(&invalid, &|| false).is_err());
}
