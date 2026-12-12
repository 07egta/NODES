use nodes::export_3dm::encode_scene;
use nodes::import::parse_3dm_breps;
use nodes::kernel_bridge::step_import;
use std::sync::Arc;

const BUMP: &str = include_str!("fixtures/step/open-square-spline-bump.step");

#[test]
fn a_local_surface_bump_is_not_flattened_into_a_3dm_plane() {
    let body = step_import(BUMP, &|| false)
        .expect("read the authored open STEP sheet")
        .pop()
        .unwrap();
    assert_eq!(body.face_count(), 1);
    assert_eq!(body.edge_count(), 4);
    assert!(!body.native_is_closed());

    // Its straight, flat boundaries and the uniform quarter-grid can miss the
    // support of the one raised pole. Export must not invent a flat native face.
    let error = encode_scene(&[], &[Arc::new(body)]).expect_err("a bowed face cannot be flattened");
    assert!(error.contains("曲面"), "{error}");
    assert!(error.contains("メッシュには変換しません"), "{error}");
}

#[test]
fn the_same_spline_boundary_with_all_poles_coplanar_can_round_trip() {
    let pole = "#124=CARTESIAN_POINT('',(0.65,0.65,0.1));";
    assert_eq!(BUMP.matches(pole).count(), 1);
    let flat = BUMP.replace(pole, "#124=CARTESIAN_POINT('',(0.65,0.65,0.0));");
    let body = step_import(&flat, &|| false)
        .expect("read the coplanar STEP control")
        .pop()
        .unwrap();
    let (bytes, summary) = encode_scene(&[], &[Arc::new(body)]).expect("write the planar 3DM");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.meshes_written, 0);
    assert!(summary.warnings.is_empty());
    let bodies = parse_3dm_breps(&bytes, &|| false).expect("read back the coplanar control");
    let [sheet] = bodies.as_slice() else {
        panic!("one open sheet");
    };
    assert_eq!(sheet.face_count(), 1);
    assert_eq!(sheet.edge_count(), 4);
    assert!(!sheet.native_is_closed());
}
