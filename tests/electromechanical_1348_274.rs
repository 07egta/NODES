//! Independent fixture expectations. No external CAD application or hardware.
use nodes::kernel_bridge::{BrepValue, step_export, step_import};
use nodes::pcb_enclosure::{Pcb, Side};
use nodes::robot_clearance::{
    Arm, JointRange, Sphere, Verdict, Waypoint, check_trajectory, limited_planar_ik,
};
use serde_json::Value;
use std::f64::consts::PI;

const BOARD: &str = include_str!("fixtures/pcb/board_v1.json");
const STOP: &dyn Fn() -> bool = &|| false;

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} (tolerance {tolerance})"
    );
}

fn fixture() -> Value {
    serde_json::from_str(BOARD).unwrap()
}

fn parse(data: &Value) -> Result<Pcb, String> {
    Pcb::from_json(&data.to_string(), STOP)
}

fn volume(body: &BrepValue, expected: f64, tol: f64) {
    assert!(body.is_closed());
    close(body.volume().unwrap(), expected, tol);
}

fn bounds(body: &BrepValue) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &body.preview().vertices {
        for j in 0..3 {
            lo[j] = lo[j].min(p[j]);
            hi[j] = hi[j].max(p[j]);
        }
    }
    (lo, hi)
}

#[test]
fn pcb_geometry_opening_mounts_and_step() {
    let pcb = Pcb::from_json(BOARD, STOP).unwrap();
    let report = pcb.report(STOP).unwrap();
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    let [opening] = report.openings.as_slice() else {
        panic!("one connector opening expected");
    };
    assert_eq!(opening.id, "J1");
    assert_eq!(opening.side, Side::MaxX);
    close(opening.cutter.min[1], 34.5, 2e-6);
    close(opening.cutter.max[1], 45.5, 2e-6);
    close(opening.cutter.min[2], 1.1, 2e-6);
    close(opening.cutter.max[2], 8.5, 2e-6);

    let parts = pcb.build(STOP).unwrap();
    let expected_board = (60. * 40. - 2. * PI * 1.5_f64.powi(2)) * 1.6;
    volume(&parts.board, expected_board, 0.5);
    assert_eq!(parts.walls.len(), 4);
    assert_eq!(parts.posts.len(), 2);
    volume(&parts.floor, 70. * 50. * 2., 1e-6);
    volume(&parts.walls[0], 2. * 50. * 20., 1e-6);
    volume(&parts.walls[1], 2. * (50. * 20. - 11. * 7.4), 0.01);
    for post in &parts.posts {
        volume(post, PI * (9. - 2.25) * 5., 0.5);
    }
    let (lo, hi) = bounds(&parts.board);
    for j in 0..3 {
        close(lo[j], [10., 20., 0.][j], 1e-6);
        close(hi[j], [70., 60., 1.6][j], 1e-6);
    }

    // Native STEP codec, not metadata roundtrip or a third-party CAD fixture.
    let text = step_export(&[&parts.board], STOP).unwrap();
    let imported = step_import(&text, STOP).unwrap();
    assert_eq!(imported.len(), 1);
    volume(&imported[0], expected_board, 0.5);
    let (lo, hi) = bounds(&imported[0]);
    for j in 0..3 {
        close(lo[j], [10., 20., 0.][j], 1e-6);
        close(hi[j], [70., 60., 1.6][j], 1e-6);
    }
}

#[test]
fn pcb_json_normalizes_inches_and_rejects_unsupported_fields() {
    let mut data = fixture();
    data["units"] = Value::from("inch");
    data["outline"] = serde_json::json!([[1., 2.], [3., 2.], [3., 4.], [1., 4.]]);
    data["thickness"] = Value::from(0.0625);
    data["holes"] = serde_json::json!([{"id":"H","center":[1.5,2.5],"diameter":0.125}]);
    data["components"] = serde_json::json!([]);
    data["connectors"] = serde_json::json!([]);
    data["keepouts"] = serde_json::json!([]);
    data["enclosure"] = serde_json::json!({
        "cavity":{"min":[0.5,1.5,-0.25],"max":[3.5,4.5,1.]},
        "wall":0.1,"clearance":0.05,"post_wall":0.05
    });
    let board = parse(&data).unwrap();
    assert!(board.report(STOP).unwrap().issues.is_empty());
    let normalized: Value = serde_json::from_str(&board.normalized_json().unwrap()).unwrap();
    assert_eq!(normalized["units"], "mm");
    close(normalized["outline"][0][0].as_f64().unwrap(), 25.4, 1e-10);
    close(
        normalized["holes"][0]["diameter"].as_f64().unwrap(),
        3.175,
        1e-10,
    );
    close(normalized["thickness"].as_f64().unwrap(), 1.5875, 1e-10);
    assert_eq!(
        parse(&normalized).unwrap().normalized_json().unwrap(),
        board.normalized_json().unwrap()
    );

    for units in ["mil", "unknown"] {
        data["units"] = Value::from(units);
        assert!(parse(&data).is_err());
    }
    data["units"] = Value::from("inch");
    data["version"] = Value::from(2);
    assert!(parse(&data).is_err());
    data["version"] = Value::from(1);
    data["silently_ignored"] = Value::from(true);
    assert!(parse(&data).is_err());
    assert!(Pcb::from_json("(kicad_pcb ...)", STOP).is_err());
    assert!(Pcb::from_json(&" ".repeat(256 * 1024 + 1), STOP).is_err());
    assert!(Pcb::from_json(BOARD, &|| true).is_err());
}

#[test]
fn pcb_bad_outline_holes_and_clearances_fail_closed() {
    let mut data = fixture();
    data["outline"] = serde_json::json!([[10, 20], [70, 60], [70, 20], [10, 60]]);
    assert!(parse(&data).is_err());
    let mut data = fixture();
    data["holes"][0]["center"] = serde_json::json!([10, 20]);
    assert!(parse(&data).is_err());
    let mut data = fixture();
    data["holes"][1]["center"] = data["holes"][0]["center"].clone();
    assert!(parse(&data).is_err());

    let mut data = fixture();
    data["components"][0]["bounds"]["max"][2] = Value::from(16);
    let pcb = parse(&data).unwrap();
    assert!(
        pcb.report(STOP)
            .unwrap()
            .issues
            .iter()
            .any(|s| s.contains("U1"))
    );
    assert!(pcb.build(STOP).is_err());

    let mut data = fixture();
    data["connectors"][0]["bounds"]["max"][0] = Value::from(73.5);
    let pcb = parse(&data).unwrap();
    assert!(
        pcb.report(STOP)
            .unwrap()
            .issues
            .iter()
            .any(|s| s.contains("J1"))
    );
    assert!(pcb.build(STOP).is_err());

    let mut data = fixture();
    data["keepouts"][0]["bounds"] = serde_json::json!({"min":[16,26,-3],"max":[18,28,-1]});
    let pcb = parse(&data).unwrap();
    assert!(
        pcb.report(STOP)
            .unwrap()
            .issues
            .iter()
            .any(|s| s.contains("H1"))
    );

    let mut data = fixture();
    data["keepouts"][0]["bounds"] = serde_json::json!({"min":[26,31,2],"max":[30,35,4]});
    let pcb = parse(&data).unwrap();
    assert!(
        pcb.report(STOP)
            .unwrap()
            .issues
            .iter()
            .any(|s| s.contains("U1") && s.contains("K1"))
    );

    // A concave outline is supported; a mounting hole in the removed
    // corner must be rejected even though it is inside the outer AABB.
    let mut data = fixture();
    data["outline"] =
        serde_json::json!([[10, 20], [70, 20], [70, 60], [40, 60], [40, 40], [10, 40]]);
    assert!(parse(&data).is_ok());
    data["holes"][0]["center"] = serde_json::json!([20, 50]);
    assert!(parse(&data).is_err());
}

fn range(min_deg: f64, max_deg: f64) -> JointRange {
    JointRange { min_deg, max_deg }
}

#[test]
fn limited_ik_residual_branch_wrap_and_diagnostics() {
    let target = [40., 30.];
    let positive = limited_planar_ik(
        [40., 30.],
        target,
        [range(-5., 5.), range(80., 100.)],
        [0., 90.],
        STOP,
    )
    .unwrap();
    close(positive.angles_deg[0], 0., 1e-9);
    close(positive.angles_deg[1], 90., 1e-9);
    assert!(positive.residual_mm < 1e-9);
    let negative = limited_planar_ik(
        [40., 30.],
        target,
        [range(0., 90.), range(-100., -80.)],
        [70., -90.],
        STOP,
    )
    .unwrap();
    close(
        negative.angles_deg[0],
        2. * 30_f64.atan2(40.).to_degrees(),
        1e-9,
    );
    close(negative.angles_deg[1], -90., 1e-9);
    let wrapped = limited_planar_ik(
        [40., 30.],
        target,
        [range(355., 365.), range(440., 460.)],
        [360., 450.],
        STOP,
    )
    .unwrap();
    close(wrapped.angles_deg[0], 360., 1e-9);
    close(wrapped.angles_deg[1], 450., 1e-9);

    let limits = [range(-360., 360.); 2];
    for singular in [[70., 0.], [10., 0.]] {
        assert!(
            limited_planar_ik([40., 30.], singular, limits, [0.; 2], STOP)
                .unwrap_err()
                .contains("特異")
        );
    }
    assert!(limited_planar_ik([40., 30.], [71., 0.], limits, [0.; 2], STOP).is_err());
    assert!(
        limited_planar_ik([40., 30.], target, [range(-1., 1.); 2], [0.; 2], STOP)
            .unwrap_err()
            .contains("関節制限")
    );
    assert!(limited_planar_ik([40., 30.], target, limits, [0.; 2], &|| true).is_err());
}

fn arm() -> Arm {
    Arm {
        links_mm: [2., 1.],
        link_radii_mm: [0.1, 0.1],
        limits: [range(-180., 180.); 3],
    }
}

fn wp(time_s: f64, angles_deg: [f64; 3]) -> Waypoint {
    Waypoint { time_s, angles_deg }
}

#[test]
fn spatial_trajectory_never_certifies_unsampled_contact_as_clear() {
    let path = [wp(0., [0., 0., 90.]), wp(2., [90., 0., 90.])];
    let obstacle = Sphere {
        center_mm: [2_f64.sqrt(), 2_f64.sqrt(), 0.5],
        radius_mm: 0.05,
    };
    // Both endpoints are separated; the vertical second link passes exactly
    // through the center at yaw 45 degrees, t=1 s.
    let coarse = check_trajectory(arm(), &path, &[obstacle], 2, STOP).unwrap();
    assert_eq!(coarse.verdict, Verdict::Indeterminate);
    assert!(coarse.minimum_sample.signed_distance_mm > 0.);
    assert!(coarse.lower_bound_mm < 0.);
    let fine = check_trajectory(arm(), &path, &[obstacle], 3, STOP).unwrap();
    assert_eq!(fine.verdict, Verdict::Contact);
    assert_eq!(fine.minimum_sample.link, 1);
    close(fine.minimum_sample.time_s, 1., 1e-10);
    close(fine.minimum_sample.signed_distance_mm, -0.15, 1e-10);

    let far = Sphere {
        center_mm: [10., 10., 10.],
        radius_mm: 0.2,
    };
    let clear = check_trajectory(arm(), &path, &[far], 2, STOP).unwrap();
    assert_eq!(clear.verdict, Verdict::Clear);
    assert!(clear.lower_bound_mm > 0.);
    let multi = check_trajectory(arm(), &path, &[far, obstacle], 3, STOP).unwrap();
    assert_eq!(multi.minimum_sample.obstacle, 1);

    // The second time interval carries the same contact; its witness uses
    // authored seconds rather than a segment-local normalized parameter.
    let longer = [
        wp(0., [0., 0., 90.]),
        wp(4., [0., 0., 90.]),
        wp(8., [90., 0., 90.]),
    ];
    let contact = check_trajectory(arm(), &longer, &[obstacle], 3, STOP).unwrap();
    assert_eq!(contact.verdict, Verdict::Contact);
    close(contact.minimum_sample.time_s, 6., 1e-10);

    // Invalid ordering, limit violation, nonfinite input, sample cap, cancellation.
    assert!(check_trajectory(arm(), &[path[1], path[0]], &[far], 3, STOP).is_err());
    assert!(
        check_trajectory(arm(), &[path[0], wp(2., [181., 0., 90.])], &[far], 3, STOP,).is_err()
    );
    let invalid = Sphere {
        center_mm: [f64::NAN, 0., 0.],
        radius_mm: 1.,
    };
    assert!(check_trajectory(arm(), &path, &[invalid], 3, STOP).is_err());
    assert!(check_trajectory(arm(), &path, &[far], 513, STOP).is_err());
    assert!(check_trajectory(arm(), &path, &[far], 3, &|| true).is_err());
}
