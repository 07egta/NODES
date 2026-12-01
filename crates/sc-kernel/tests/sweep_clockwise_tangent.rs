//! Physically identical clockwise arc encodings must select the same exact CAD sweep.
use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
use solidcraft_kernel::{PathSeg, measure, sweep, sweep_sheet};
use std::f64::consts::{FRAC_PI_2, PI};

fn run(axis: Vec3, angle: f64) -> [PathSeg; 3] {
    let from = Vec3::new(0.0, 10.0, 0.0);
    let to = Vec3::new(20.0, 30.0, 0.0);
    [
        PathSeg::Line {
            a: Vec3::ZERO,
            b: from,
        },
        PathSeg::Arc {
            a: from,
            center: Vec3::new(20.0, 10.0, 0.0),
            axis,
            angle,
        },
        PathSeg::Line {
            a: to,
            b: Vec3::new(30.0, 30.0, 0.0),
        },
    ]
}

#[test]
fn line_arc_line_sweeps_do_not_depend_on_arc_sign_encoding() {
    let outer = Loop2::circle(Vec2::ZERO, 1.0);
    let region = Region2 {
        outer,
        holes: vec![],
    };
    let signed = run(Vec3::Z, -FRAC_PI_2);
    let reversed_axis = run(-Vec3::Z, FRAC_PI_2);
    let exact = sweep(&Plane::XZ, &region, &reversed_axis).unwrap();
    let same = sweep(&Plane::XZ, &region, &signed).unwrap();
    assert_eq!(
        same.face_count(),
        exact.face_count(),
        "clockwise sweep should use the same exact segment construction"
    );
    let bounds = same.outline_bounds();
    let reference = exact.outline_bounds();
    assert!(bounds.min.dist(reference.min) < 1e-9 && bounds.max.dist(reference.max) < 1e-9);
    assert!((bounds.min.x + 1.0).abs() < 1e-9 && (bounds.max.y - 31.0).abs() < 1e-9);
    let volume = measure(&same).unwrap().volume;
    let expected = PI * (20.0 + 20.0 * FRAC_PI_2);
    assert!(
        (volume - expected).abs() < expected * 1e-3,
        "{volume} vs {expected}"
    );
    let reference_volume = measure(&exact).unwrap().volume;
    assert!(
        (volume - reference_volume).abs() < 1e-5,
        "arc sign must not affect volume"
    );
}

#[test]
fn clockwise_arc_does_not_replace_sheet_segments_with_a_fitted_wall() {
    let c = [Loop2::circle(Vec2::ZERO, 1.0).segs];
    let positive = sweep_sheet(&Plane::XZ, &c, &run(-Vec3::Z, FRAC_PI_2)).unwrap();
    let negative = sweep_sheet(&Plane::XZ, &c, &run(Vec3::Z, -FRAC_PI_2)).unwrap();
    assert!(positive.is_surface() && negative.is_surface());
    assert_eq!(negative.face_count(), positive.face_count());
    let a = positive.outline_bounds();
    let b = negative.outline_bounds();
    assert!(a.min.dist(b.min) < 1e-9 && a.max.dist(b.max) < 1e-9);
}
