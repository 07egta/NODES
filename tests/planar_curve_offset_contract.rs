//! Independent planar Offset contract fixtures for #892, #988, #993 and #1140.
//! Expectations use analytic geometry, not another NODES offset implementation.
//! Preview has a left-positive XY contract; ExactOffsetCurve is right-positive
//! relative to +Z (positive outward for CCW). Do not silently equate the signs.
//! Ignored tests are outstanding contracts, not passing regressions. Run them
//! explicitly after the corresponding owner changes:
//! cargo test --locked --test planar_curve_offset_contract -- --include-ignored
//! No Rhino/Grasshopper runtime or general offset/corner-style parity is claimed.

use nodes::curve_geometry::{CurveGeometry, MAX_CONTROLS, NurbsCurve};
use nodes::curve_nodes;
use nodes::kernel_bridge as kb;
use nodes::kernel_ops;
use nodes::model::{Curve, NodeKind, Value};
use std::{
    f64::consts::{PI, TAU},
    sync::Arc,
};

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

fn offset_2d_geometry(
    geometry: CurveGeometry,
    distance: f64,
    count: f64,
) -> Result<Vec<Value>, String> {
    let closed = geometry.closed().unwrap();
    let points = geometry.preview(32, &|| false).unwrap();
    let input = Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(geometry),
    }));
    let distance = Value::Number(distance);
    let count = Value::Number(count);
    curve_nodes::run_item(
        NodeKind::CurveOffset2d,
        &[&input, &distance, &count],
        &|| false,
    )
}

fn assert_circle_radius(geometry: &CurveGeometry, center: [f64; 3], radius: f64) {
    for i in 0..=64 {
        let p = geometry.point(f64::from(i) / 64.).unwrap();
        let r = (p[0] - center[0]).hypot(p[1] - center[1]);
        assert!(
            (r - radius).abs() <= 1e-8,
            "sample {i}: radius {r} != {radius} at {p:?}"
        );
        assert!(
            (p[2] - center[2]).abs() <= 1e-10,
            "sample {i}: z {} != {}",
            p[2],
            center[2]
        );
    }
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

#[test]
fn offset_2d_exact_circle_geometry_is_analytic_and_preserves_seam() {
    let center = [1.5, -2.5, 7.];
    let circle = CurveGeometry::circle(center, [0., 0., 1.], 5.).unwrap();
    for (source, distance, radius, quarter) in [
        (circle.clone(), 1., 4., [0., 1., 0.]),
        (circle.clone(), -1.5, 6.5, [0., 1., 0.]),
        (circle.reversed(), 1., 6., [0., -1., 0.]),
    ] {
        let out = offset_2d_geometry(source, distance, 1.).unwrap();
        let [only] = out.as_slice() else {
            panic!("expected one circle");
        };
        let curve = as_curve(only);
        assert!(curve.closed);
        let geometry = curve.geometry.as_ref().expect("exact circle geometry");
        let nurbs = geometry
            .as_nurbs()
            .expect("exact offset circle must be a rational NURBS");
        assert_eq!(
            nurbs.degree(),
            2,
            "circle offset must not degrade to a polyline"
        );
        assert!(
            nurbs.weights().iter().any(|w| (*w - 1.).abs() > 1e-6),
            "circle must stay a rational quadratic arc"
        );
        assert_eq!(curve.points.len(), 360);
        assert!(
            curve
                .points
                .iter()
                .all(|p| (p[2] - center[2]).abs() <= 1e-12)
        );
        assert_circle_radius(geometry, center, radius);
        near(
            geometry.point(0.).unwrap(),
            [center[0] + radius, center[1], center[2]],
            1e-9,
        );
        near(
            geometry.point(0.25).unwrap(),
            [
                center[0] + radius * quarter[0],
                center[1] + radius * quarter[1],
                center[2],
            ],
            1e-9,
        );
        near(
            geometry.point(0.).unwrap(),
            geometry.point(1.).unwrap(),
            1e-10,
        );
    }

    // A clockwise circle basis (negative normal) must also stay analytic, not polyline.
    let clockwise = CurveGeometry::circle(center, [0., 0., -1.], 5.).unwrap();
    let out = offset_2d_geometry(clockwise, 1., 1.).unwrap();
    let [only] = out.as_slice() else {
        panic!("expected one clockwise circle");
    };
    let curve = as_curve(only);
    assert!(curve.closed);
    assert_eq!(curve.points.len(), 360);
    let geometry = curve
        .geometry
        .as_ref()
        .expect("exact clockwise circle geometry");
    let nurbs = geometry.as_nurbs().expect("exact rational circle");
    assert_eq!(nurbs.degree(), 2);
    assert!(nurbs.weights().iter().any(|w| (*w - 1.).abs() > 1e-6));
    assert_circle_radius(geometry, center, 6.);
    near(
        geometry.point(0.).unwrap(),
        [center[0] + 6., center[1], center[2]],
        1e-9,
    );
    near(
        geometry.point(0.25).unwrap(),
        [center[0], center[1] - 6., center[2]],
        1e-9,
    );

    let chain = offset_2d_geometry(circle, 1., 2.).unwrap();
    assert_eq!(chain.len(), 2);
    for (value, radius) in chain.iter().zip([4., 3.]) {
        let geometry = as_curve(value).geometry.as_ref().unwrap();
        assert_circle_radius(geometry, center, radius);
    }
}

#[test]
fn offset_2d_exact_circle_collapse_and_micro_radius_are_explicit() {
    let center = [0., 0., 0.];
    let circle = CurveGeometry::circle(center, [0., 0., 1.], 5.).unwrap();
    for distance in [5., 6.] {
        let out = offset_2d_geometry(circle.clone(), distance, 1.).unwrap();
        assert!(out.is_empty(), "radius 5 must collapse at {distance}");
    }
    let err = offset_2d_geometry(circle.clone(), 5. - 5e-6, 1.).unwrap_err();
    assert!(err.contains("半径が小さすぎます"), "{err}");

    let out = offset_2d_geometry(circle, 3., 2.).unwrap();
    let [only] = out.as_slice() else {
        panic!("expected only the surviving radius-2 circle");
    };
    let geometry = as_curve(only).geometry.as_ref().unwrap();
    assert_circle_radius(geometry, center, 2.);
}

#[test]
fn offset_2d_exact_open_arc_preserves_radius_angles_and_geometry() {
    let center = [2., 3., 4.];
    let arc = CurveGeometry::arc(center, [5., 0., 0.], [0., 5., 0.], 0., PI / 2.).unwrap();
    let q = (PI / 4.).cos();
    for (source, distance, radius, start, end) in [
        (arc.clone(), 1., 4., [6., 3., 4.], [2., 7., 4.]),
        (arc.clone(), -2., 7., [9., 3., 4.], [2., 10., 4.]),
        (arc.clone().reversed(), 1., 6., [2., 9., 4.], [8., 3., 4.]),
    ] {
        let out = offset_2d_geometry(source, distance, 1.).unwrap();
        let [only] = out.as_slice() else {
            panic!("expected one arc");
        };
        let curve = as_curve(only);
        assert!(!curve.closed);
        let geometry = curve.geometry.as_ref().expect("exact arc geometry");
        let nurbs = geometry.as_nurbs().expect("exact rational arc");
        assert_eq!(nurbs.degree(), 2);
        assert!(nurbs.weights().iter().any(|w| (*w - 1.).abs() > 1e-6));
        assert_circle_radius(geometry, center, radius);
        near(geometry.point(0.).unwrap(), start, 1e-9);
        near(geometry.point(1.).unwrap(), end, 1e-9);
        near(
            geometry.point(0.5).unwrap(),
            [center[0] + radius * q, center[1] + radius * q, center[2]],
            1e-9,
        );
    }

    // A trimmed reversed quarter arc keeps the active traversal interval.
    let trimmed = CurveGeometry::circle(center, [0., 0., 1.], 5.)
        .unwrap()
        .subcurve(0., 0.25)
        .unwrap()
        .reversed();
    let out = offset_2d_geometry(trimmed, 1., 1.).unwrap();
    let [only] = out.as_slice() else {
        panic!("expected one trimmed arc");
    };
    let geometry = as_curve(only).geometry.as_ref().unwrap();
    assert_circle_radius(geometry, center, 6.);
    near(geometry.point(0.).unwrap(), [2., 9., 4.], 1e-9);
    near(
        geometry.point(0.5).unwrap(),
        [2. + 6. * q, 3. + 6. * q, 4.],
        1e-9,
    );
    near(geometry.point(1.).unwrap(), [8., 3., 4.], 1e-9);

    // A clockwise basis arc (negative sweep about +Z) keeps its analytic offset.
    let clockwise = CurveGeometry::arc(center, [5., 0., 0.], [0., 5., 0.], 0., -PI / 2.).unwrap();
    let out = offset_2d_geometry(clockwise, 1., 1.).unwrap();
    let [only] = out.as_slice() else {
        panic!("expected one clockwise arc");
    };
    let curve = as_curve(only);
    assert!(!curve.closed);
    let geometry = curve
        .geometry
        .as_ref()
        .expect("exact clockwise arc geometry");
    assert_eq!(geometry.as_nurbs().unwrap().degree(), 2);
    assert_circle_radius(geometry, center, 6.);
    near(geometry.point(0.).unwrap(), [8., 3., 4.], 1e-9);
    near(
        geometry.point(0.5).unwrap(),
        [2. + 6. * q, 3. - 6. * q, 4.],
        1e-9,
    );
    near(geometry.point(1.).unwrap(), [2., -3., 4.], 1e-9);

    let exact_zero = offset_2d_geometry(arc.clone(), 5., 1.).unwrap();
    assert!(exact_zero.is_empty());

    let past = offset_2d_geometry(arc, 6., 1.).unwrap();
    let [only] = past.as_slice() else {
        panic!("expected one flipped arc past the centre");
    };
    let geometry = as_curve(only).geometry.as_ref().unwrap();
    assert_circle_radius(geometry, center, 1.);
    near(geometry.point(0.).unwrap(), [1., 3., 4.], 1e-9);
    near(geometry.point(0.5).unwrap(), [2. - q, 3. - q, 4.], 1e-9);
    near(geometry.point(1.).unwrap(), [2., 2., 4.], 1e-9);
}

#[test]
fn offset_2d_tiny_offsets_below_margin_error_and_boundary_is_accepted() {
    let line = [[0., 0., 0.], [10., 0., 0.]];
    for distance in [4e-5, 5e-5, -4e-5, -5e-5] {
        let err = offset_2d(&line, false, distance, 1.).unwrap_err();
        assert!(err.contains("距離が小さすぎます"), "{distance}: {err}");
    }
    for distance in [1e-4, -1e-4] {
        let out = offset_2d(&line, false, distance, 1.).unwrap();
        let [only] = out.as_slice() else {
            panic!("expected one line");
        };
        let curve = as_curve(only);
        assert!(!curve.closed);
        assert_eq!(curve.points.len(), 2);
        near(curve.points[0], [0., distance, 0.], 1e-8);
        near(*curve.points.last().unwrap(), [10., distance, 0.], 1e-8);
    }
    let circle = CurveGeometry::circle([0., 0., 0.], [0., 0., 1.], 5.).unwrap();
    let err = offset_2d_geometry(circle, 5e-5, 1.).unwrap_err();
    assert!(err.contains("距離が小さすぎます"), "{err}");
}

#[test]
fn offset_2d_tiny_geometry_and_short_edges_are_rejected_explicitly() {
    let tiny_circle = CurveGeometry::circle([0., 0., 0.], [0., 0., 1.], 5e-6).unwrap();
    let err = offset_2d_geometry(tiny_circle, 1., 1.).unwrap_err();
    assert!(err.contains("半径が小さすぎます"), "{err}");

    let tiny_arc =
        CurveGeometry::arc([0., 0., 0.], [5e-6, 0., 0.], [0., 5e-6, 0.], 0., PI / 2.).unwrap();
    let err = offset_2d_geometry(tiny_arc, 1., 1.).unwrap_err();
    assert!(err.contains("半径が小さすぎます"), "{err}");

    let err = offset_2d(&[[0., 0., 0.], [5e-6, 0., 0.]], false, 1., 1.).unwrap_err();
    assert!(err.contains("小さすぎます"), "{err}");
    let tiny_square = [
        [0., 0., 0.],
        [5e-6, 0., 0.],
        [5e-6, 5e-6, 0.],
        [0., 5e-6, 0.],
    ];
    let err = offset_2d(&tiny_square, true, 1., 1.).unwrap_err();
    assert!(err.contains("小さすぎます"), "{err}");

    let err = offset_2d_geometry(
        CurveGeometry::arc([0., 0., 0.], [5., 0., 0.], [0., 5., 0.], 0., PI / 2.).unwrap(),
        5. - 5e-6,
        1.,
    )
    .unwrap_err();
    assert!(err.contains("半径が小さすぎます"), "{err}");
}

#[test]
fn offset_2d_exact_nurbs_uses_geometry_and_returns_matching_polyline_geometry() {
    let geometry = CurveGeometry::nurbs(
        NurbsCurve::uniform(vec![[0., 0., 5.], [5., 10., 5.], [10., 0., 5.]], 2, false).unwrap(),
    );
    let input = Value::Curve(Arc::new(Curve {
        points: vec![[999., -999., -999.]],
        closed: false,
        geometry: Some(geometry),
    }));
    let distance = Value::Number(1.);
    let count = Value::Number(1.);
    let out = curve_nodes::run_item(
        NodeKind::CurveOffset2d,
        &[&input, &distance, &count],
        &|| false,
    )
    .unwrap();
    let [only] = out.as_slice() else {
        panic!("expected one offset curve");
    };
    let curve = as_curve(only);
    assert!(!curve.closed);
    let geometry = curve
        .geometry
        .as_ref()
        .expect("offset must carry matching polyline geometry");
    let nurbs = geometry.as_nurbs().expect("polyline NURBS");
    assert_eq!(nurbs.degree(), 1);
    let controls = nurbs.control_points();
    assert_eq!(controls.len(), curve.points.len());
    for (control, point) in controls.iter().zip(&curve.points) {
        near(*control, *point, 1e-12);
    }
    assert!(curve.points.len() >= 3);
    for p in &curve.points {
        assert!((p[2] - 5.).abs() < 1e-12, "{p:?}");
        assert!(
            (-2.0..=12.0).contains(&p[0]) && (-2.0..=20.0).contains(&p[1]),
            "{p:?}"
        );
    }
}

#[test]
fn offset_2d_exact_ellipse_is_not_misclassified_as_circle() {
    let ellipse = CurveGeometry::arc([0., 0., 3.], [5., 0., 0.], [0., 2., 0.], 0., TAU).unwrap();
    let out = offset_2d_geometry(ellipse, -0.5, 1.).unwrap();
    let [only] = out.as_slice() else {
        panic!("expected one offset ellipse loop");
    };
    let curve = as_curve(only);
    assert!(curve.closed);
    let geometry = curve
        .geometry
        .as_ref()
        .expect("non-circular exact geometry must yield sampled polyline geometry");
    let nurbs = geometry.as_nurbs().expect("polyline NURBS");
    assert_eq!(nurbs.degree(), 1);
    assert_eq!(nurbs.control_points().len(), curve.points.len() + 1);
    assert!(nurbs.weights().iter().all(|w| (*w - 1.).abs() < 1e-12));
    assert!(curve.points.len() > 16);
}

#[test]
fn offset_2d_hundred_vertex_zigzag_reports_control_cap_not_degree_error() {
    let zigzag: Vec<[f64; 3]> = (0..100usize)
        .map(|i| {
            [
                i as f64 * 0.1,
                if i.is_multiple_of(2) { 0. } else { 10. },
                0.,
            ]
        })
        .collect();

    // The 98 interior joins alternate convex/concave. On either offset side, 49 joins are outer
    // round arcs of ~178.9 degrees sampled at <= 1 degree (~178 interior points each), so the
    // result exceeds the per-curve control point cap of 8193. The error must name that cap rather
    // than claiming there are too few control points for the degree.
    for distance in [0.01, -0.01] {
        let err = offset_2d(&zigzag, false, distance, 1.).unwrap_err();
        assert!(err.contains("制御点が多すぎます"), "{distance}: {err}");
        assert!(
            err.contains(&format!("最大 {MAX_CONTROLS} 点")),
            "{distance}: {err}"
        );
        assert!(!err.contains("次数より多く"), "{distance}: {err}");
    }
}
