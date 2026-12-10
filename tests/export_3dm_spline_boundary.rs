use nodes::export_3dm::encode_scene;
use nodes::import::parse_3dm_breps;
use nodes::kernel_bridge::BrepValue;
use solidcraft_geom::{Loop2, Plane, Region2, Seg2, Vec2};
use std::sync::Arc;

fn sheet_with_cubic_boundary(bow: f64) -> (Arc<BrepValue>, Seg2) {
    let a = Vec2::new(0.0, 0.0);
    let b = Vec2::new(100.0, 0.0);
    let c = Vec2::new(100.0, 100.0);
    let d = Vec2::new(0.0, 100.0);
    let curve = Seg2::Cubic {
        p0: a,
        p1: Vec2::new(100.0 / 3.0, bow),
        p2: Vec2::new(200.0 / 3.0, -bow),
        p3: b,
    };
    let region = Region2 {
        outer: Loop2 {
            segs: vec![
                curve,
                Seg2::Line { a: b, b: c },
                Seg2::Line { a: c, b: d },
                Seg2::Line { a: d, b: a },
            ],
        },
        holes: Vec::new(),
    };
    let body = solidcraft_kernel::patch_region(&Plane::XY, &region).expect("planar sheet");
    (
        Arc::new(BrepValue::new(body, &|| false).expect("valid planar B-rep")),
        curve,
    )
}

#[test]
fn refuses_curvature_between_old_sampling_parameters() {
    let (brep, curve) = sheet_with_cubic_boundary(0.005);
    assert_eq!(brep.face_count(), 1);
    let tolerance = (brep.body().size() * 1.0e-7).max(1.0e-9) * 100.0;
    assert!((0..=8).all(|i| curve.point_at(f64::from(i) / 8.0).y.abs() <= tolerance));
    let extremum = 0.5 - 3.0_f64.sqrt() / 6.0;
    let deviation = curve.point_at(extremum).y.abs();
    assert!(
        deviation > tolerance,
        "analytic deviation {deviation} <= tolerance {tolerance}"
    );

    let error = encode_scene(&[], &[brep]).expect_err("do not replace the hidden bow with a line");
    assert!(error.contains("直線でない稜線"), "{error}");
    assert!(error.contains("メッシュには変換しません"), "{error}");
}

#[test]
fn a_certified_straight_cubic_boundary_still_round_trips() {
    let (brep, _) = sheet_with_cubic_boundary(0.0);
    let (bytes, summary) =
        encode_scene(&[], &[brep]).expect("straight cubic may be kept as a line");
    assert_eq!(summary.breps_written, 1);
    assert_eq!(summary.meshes_written, 0);
    assert!(summary.warnings.is_empty());
    let bodies = parse_3dm_breps(&bytes, &|| false).expect("reopen native planar patch");
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0].face_count(), 1);
    assert!(!bodies[0].is_closed());
}
