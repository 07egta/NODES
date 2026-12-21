use nodes::export_3dm::encode_scene;
use nodes::import::parse_3dm_breps;
use nodes::kernel_bridge::{BrepValue, step_import};
use std::sync::Arc;

const RETRACING: &str = include_str!("fixtures/step/retracing-planar-edge.step");

fn imported_sheet(step: &str) -> Arc<BrepValue> {
    let mut bodies = step_import(step, &|| false).expect("read authored STEP sheet");
    assert_eq!(bodies.len(), 1);
    let body = bodies.pop().unwrap();
    assert_eq!(body.face_count(), 1);
    assert_eq!(body.edge_count(), 4);
    assert!(!body.native_is_closed());
    Arc::new(body)
}

#[test]
fn refuses_accumulated_retracing_on_a_straight_spline_boundary() {
    let body = imported_sheet(RETRACING);
    let tolerance = (body.body().size() * 1.0e-7).max(1.0e-9) * 100.0;
    assert!(0.000075 < tolerance && tolerance < 0.000225);
    let error = encode_scene(&[], &[body]).expect_err("a retracing trim is not one line");
    assert!(error.contains("直線でない稜線"), "{error}");
    assert!(error.contains("メッシュには変換しません"), "{error}");
}

#[test]
fn ordered_collinear_control_points_preserve_the_planar_face() {
    let forward = RETRACING.replace(
        "(#10,#201,#202,#203,#204,#11)",
        "(#10,#204,#203,#202,#201,#11)",
    );
    assert_ne!(forward, RETRACING);
    let (bytes, summary) =
        encode_scene(&[], &[imported_sheet(&forward)]).expect("write a monotone trim");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.meshes_written, 0);
    assert!(summary.warnings.is_empty());
    let bodies = parse_3dm_breps(&bytes, &|| false).expect("reopen native planar patch");
    let [sheet] = bodies.as_slice() else {
        panic!("one open sheet");
    };
    assert_eq!(sheet.face_count(), 1);
    assert_eq!(sheet.edge_count(), 4);
    assert!(!sheet.native_is_closed());
}
