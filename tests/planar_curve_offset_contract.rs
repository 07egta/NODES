//! Independent planar Offset contract fixtures for #892, #988, #993 and #1140.
//! Expectations use analytic geometry, not another NODES offset implementation.
//! Preview has a left-positive XY contract; ExactOffsetCurve is right-positive
//! relative to +Z (positive outward for CCW). Do not silently equate the signs.
//! Ignored tests are outstanding contracts, not passing regressions. Run them
//! explicitly after the corresponding owner changes:
//! cargo test --locked --test planar_curve_offset_contract -- --include-ignored
//! No Rhino/Grasshopper runtime or general offset/corner-style parity is claimed.

use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::curve_nodes;
use nodes::kernel_bridge as kb;
use nodes::kernel_ops;
use nodes::model::{Curve, NodeKind, Value};
use std::{f64::consts::TAU, sync::Arc};

fn near(actual: [f64; 3], expected: [f64; 3], tolerance: f64) {
    let distance = (actual[0] - expected[0])
        .hypot(actual[1] - expected[1])
        .hypot(actual[2] - expected[2]);
    assert!(
        distance <= tolerance,
        "{actual:?} != {expected:?}; residual {distance}"
    );
}

fn preview(points: &[[f64; 3]], closed: bool, distance: f64) -> Result<Arc<Curve>, String> {
    let input = Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }));
    let distance = Value::Number(distance);
    let output =
        curve_nodes::run_item(NodeKind::CurveOffsetPreview, &[&input, &distance], &|| {
            false
        })?;
    let [Value::Curve(curve)] = output.as_slice() else {
        panic!("expected exactly one curve");
    };
    Ok(Arc::clone(curve))
}

fn check_preview(curve: &Curve, expected: &[[f64; 3]], closed: bool) {
    assert_eq!(curve.closed, closed);
    assert_eq!(curve.points.len(), expected.len());
    assert!(curve.geometry.is_none());
    for (&actual, &want) in curve.points.iter().zip(expected) {
        near(actual, want, 1e-10);
    }
}

const RECT: [[f64; 3]; 4] = [[0., 0., 7.], [10., 0., 7.], [10., 6., 7.], [0., 6., 7.]];

#[test]
fn preview_oblique_line_signed_distance_and_reversal() {
    // Direction (3,4)/5 has unit left normal (-4,3)/5.
    let input = [[11., -9., 7.], [14., -5., 7.]];
    let left = [[9., -7.5, 7.], [12., -3.5, 7.]];
    let right = [[13., -10.5, 7.], [16., -6.5, 7.]];
    check_preview(&preview(&input, false, 2.5).unwrap(), &left, false);
    check_preview(&preview(&input, false, -2.5).unwrap(), &right, false);
    check_preview(
        &preview(&[input[1], input[0]], false, 2.5).unwrap(),
        &[right[1], right[0]],
        false,
    );
    check_preview(&preview(&input, false, 0.).unwrap(), &input, false);
}

#[test]
fn preview_open_right_angle_uses_intersection_of_shifted_lines() {
    let input = [[0., 0., 7.], [10., 0., 7.], [10., 6., 7.]];
    // Inward lines y=2 and x=8 meet at (8,2), not an averaged normal.
    let left = [[0., 2., 7.], [8., 2., 7.], [8., 6., 7.]];
    let right = [[0., -2., 7.], [12., -2., 7.], [12., 6., 7.]];
    check_preview(&preview(&input, false, 2.).unwrap(), &left, false);
    check_preview(&preview(&input, false, -2.).unwrap(), &right, false);
}

#[test]
fn preview_rectangle_preserves_closed_seam_and_winding() {
    let inner = [[1., 1., 7.], [9., 1., 7.], [9., 5., 7.], [1., 5., 7.]];
    let outer = [[-1., -1., 7.], [11., -1., 7.], [11., 7., 7.], [-1., 7., 7.]];
    check_preview(&preview(&RECT, true, 1.).unwrap(), &inner, true);
    check_preview(&preview(&RECT, true, -1.).unwrap(), &outer, true);

    let mut clockwise = RECT;
    clockwise.reverse();
    let mut expected = outer;
    expected.reverse();
    check_preview(&preview(&clockwise, true, 1.).unwrap(), &expected, true);
}

#[test]
fn preview_rejects_non_xy_and_undefined_reversal_corner() {
    let tilted = [[0., 0., 0.], [10., 0., 1.], [10., 6., 1.]];
    let fold = [[0., 0., 0.], [10., 0., 0.], [0., 0., 0.]];
    assert!(preview(&tilted, false, 1.).is_err());
    assert!(preview(&fold, false, 1.).is_err());
}

#[test]
#[ignore = "Known preview gap: collapsed/inverted loops are not rejected on pinned main"]
fn preview_rejects_collapsed_and_over_eroded_rectangle() {
    // Inradius=3. At 3 the result has zero area; at 4 a naive miter
    // construction produces an inverted loop. Neither is a valid offset.
    // Single-Curve API cannot express an empty set: explicit error is the
    // proposed safe contract, not a claim about GH's empty-tree behavior.
    assert!(preview(&RECT, true, 3.).is_err());
    assert!(preview(&RECT, true, 4.).is_err());
}

#[test]
#[ignore = "Exact offset owner #892; pinned main plane fitting requires three samples"]
fn exact_oblique_line_has_analytic_right_normal() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::polyline(vec![[11., -9., 7.], [14., -5., 7.]], false).unwrap(),
    );
    let input = kb::curve_value(g, &|| false).unwrap();
    let out = kernel_ops::offset_curve(&input, 2.5, &|| false).unwrap();
    assert!(!out.closed);
    let h = out.geometry.as_ref().expect("native line");
    near(h.point(0.).unwrap(), [13., -10.5, 7.], 1e-9);
    near(h.point(1.).unwrap(), [16., -6.5, 7.], 1e-9);
    near(h.point(0.5).unwrap(), [14.5, -8.5, 7.], 1e-9);
}

fn tilted_circle() -> CurveGeometry {
    // Orthogonal radius vectors of length 5; unit normal (0,-0.8,0.6).
    CurveGeometry::arc([5., -7., 11.], [5., 0., 0.], [0., 3., 4.], 0., TAU).unwrap()
}

#[test]
#[ignore = "Exact offset owner #892; analytic radius/seam contract awaits integration"]
fn exact_tilted_circle_signed_radius_plane_and_seam() {
    let g = tilted_circle();
    for (source, orientation) in [(g.clone(), 1.), (g.reversed(), -1.)] {
        let input = kb::curve_value(source, &|| false).unwrap();
        for d in [-1.5, 1.5] {
            let out = kernel_ops::offset_curve(&input, d, &|| false).unwrap();
            assert!(out.closed);
            let h = out.geometry.as_ref().expect("native circle");
            near(h.point(0.).unwrap(), h.point(1.).unwrap(), 1e-8);
            let radius = 5. + orientation * d;
            for i in 0..=32 {
                let p = h.point(f64::from(i) / 32.).unwrap();
                let q = [p[0] - 5., p[1] + 7., p[2] - 11.];
                let r = q[0].hypot(q[1]).hypot(q[2]);
                assert!((r - radius).abs() <= 1e-8, "radius {r} != {radius}");
                assert!((-0.8 * q[1] + 0.6 * q[2]).abs() <= 1e-8);
            }
        }
    }
}

#[test]
#[ignore = "Exact offset owner #892; collapse contract awaits integration"]
fn exact_tilted_circle_rejects_collapse_and_past_collapse() {
    let g = tilted_circle();
    for (source, inward) in [(g.clone(), -1.), (g.reversed(), 1.)] {
        let input = kb::curve_value(source, &|| false).unwrap();
        for magnitude in [5., 6.] {
            assert!(kernel_ops::offset_curve(&input, inward * magnitude, &|| false).is_err());
        }
    }
}

// ---- CurveOffset2d (cavalier_contours): round joins, arcs, multiple offsets, self-intersections.

fn offset_2d(
    points: &[[f64; 3]],
    closed: bool,
    distance: f64,
    count: f64,
) -> Result<Vec<Value>, String> {
    let input = Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }));
    let distance = Value::Number(distance);
    let count = Value::Number(count);
    curve_nodes::run_item(
        NodeKind::CurveOffset2d,
        &[&input, &distance, &count],
        &|| false,
    )
}

fn as_curve(value: &Value) -> &Curve {
    match value {
        Value::Curve(curve) => curve.as_ref(),
        other => panic!("expected a curve, got {other:?}"),
    }
}

fn shoelace(points: &[[f64; 3]]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.
}

fn orient(o: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn properly_cross(p1: [f64; 3], p2: [f64; 3], q1: [f64; 3], q2: [f64; 3]) -> bool {
    orient(q1, q2, p1) * orient(q1, q2, p2) < -1e-12
        && orient(p1, p2, q1) * orient(p1, p2, q2) < -1e-12
}

fn assert_simple_loop(points: &[[f64; 3]]) {
    let n = points.len();
    for i in 0..n {
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let (a, b) = (points[i], points[(i + 1) % n]);
            let (c, d) = (points[j], points[(j + 1) % n]);
            assert!(!properly_cross(a, b, c, d), "segments {i} and {j} cross");
        }
    }
}

const CCW_SQUARE: [[f64; 3]; 4] = [[0., 0., 0.], [10., 0., 0.], [10., 10., 0.], [0., 10., 0.]];

#[test]
fn offset_2d_square_inward_is_mitred_and_outward_has_round_corners() {
    let inward = offset_2d(&CCW_SQUARE, true, 1., 1.).unwrap();
    let [inner] = inward.as_slice() else {
        panic!("expected one loop");
    };
    let inner = as_curve(inner);
    assert!(inner.closed);
    assert!((shoelace(&inner.points) - 64.).abs() < 1e-9);

    // Outward: four quarter-circle joins of radius 1 add pi to the 100 + 4 * 10 of the sides.
    let outward = offset_2d(&CCW_SQUARE, true, -1., 1.).unwrap();
    let [outer] = outward.as_slice() else {
        panic!("expected one loop");
    };
    let outer = as_curve(outer);
    assert!((shoelace(&outer.points) - (140. + std::f64::consts::PI)).abs() < 1e-3);
}

#[test]
fn offset_2d_zero_distance_returns_the_input() {
    let out = offset_2d(&CCW_SQUARE, true, 0., 3.).unwrap();
    let [only] = out.as_slice() else {
        panic!("expected the input once");
    };
    let curve = as_curve(only);
    assert!(curve.closed);
    assert_eq!(curve.points, CCW_SQUARE.to_vec());
}

#[test]
fn offset_2d_multiple_offsets_are_ordered_by_step() {
    let out = offset_2d(&CCW_SQUARE, true, 1., 3.).unwrap();
    assert_eq!(out.len(), 3);
    for (value, side) in out.iter().zip([8., 6., 4.]) {
        assert!((shoelace(&as_curve(value).points) - side * side).abs() < 1e-9);
    }
}

#[test]
fn offset_2d_open_line_keeps_open_ends() {
    let line = [[0., 0., 0.], [10., 0., 0.]];
    let out = offset_2d(&line, false, 1., 1.).unwrap();
    let [only] = out.as_slice() else {
        panic!("expected one open curve");
    };
    let curve = as_curve(only);
    assert!(!curve.closed);
    near(curve.points[0], [0., 1., 0.], 1e-9);
    near(*curve.points.last().unwrap(), [10., 1., 0.], 1e-9);
}

#[test]
fn offset_2d_removes_self_intersections() {
    // A bow-tie: the two crossing edges must not survive as a self-intersecting loop.
    let bowtie = [[0., 0., 0.], [10., 10., 0.], [10., 0., 0.], [0., 10., 0.]];
    let out = offset_2d(&bowtie, true, 0.5, 1.).unwrap();
    assert!(!out.is_empty());
    for value in &out {
        assert_simple_loop(&as_curve(value).points);
    }
}

#[test]
fn offset_2d_keeps_round_profiles_round() {
    // A circle given as a fine sample: outward offset 1 stays on a circle of radius 6.
    let circle: Vec<[f64; 3]> = (0..360)
        .map(|k| {
            let a = (k as f64).to_radians();
            [5. * a.cos(), 5. * a.sin(), 0.]
        })
        .collect();
    let out = offset_2d(&circle, true, -1., 1.).unwrap();
    let [only] = out.as_slice() else {
        panic!("expected one loop");
    };
    for p in &as_curve(only).points {
        assert!((p[0].hypot(p[1]) - 6.).abs() < 1e-3);
    }
}

#[test]
fn offset_2d_rejects_hostile_inputs() {
    assert!(offset_2d(&CCW_SQUARE, true, f64::NAN, 1.).is_err());
    assert!(offset_2d(&CCW_SQUARE, true, f64::INFINITY, 1.).is_err());
    assert!(offset_2d(&CCW_SQUARE, true, 1., 0.).is_err());
    assert!(offset_2d(&CCW_SQUARE, true, 1., 65.).is_err());
    assert!(offset_2d(&CCW_SQUARE, true, 1., 1.5).is_err());
    assert!(offset_2d(&[[0., 0., 0.], [1., 0., 0.], [0., 1., 2.]], true, 1., 1.).is_err());
    assert!(offset_2d(&[[0., 0., 0.]], false, 1., 1.).is_err());
    assert!(offset_2d(&[[f64::NAN, 0., 0.], [1., 0., 0.]], false, 1., 1.).is_err());
}
