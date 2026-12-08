//! Nonzero sampled XY offset validity, independent of exact NURBS offset.
use nodes::curve_nodes;
use nodes::model::{Curve, NodeKind, Value};
use std::{cell::Cell, f64::consts::TAU, hint::black_box, sync::Arc, time::Instant};

fn preview(
    points: &[[f64; 3]],
    closed: bool,
    distance: f64,
    cancel: &dyn Fn() -> bool,
) -> Result<Arc<Curve>, String> {
    let input = Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }));
    let distance = Value::Number(distance);
    let result = curve_nodes::run_item(
        NodeKind::CurveOffsetPreview,
        &[&input, &distance],
        cancel,
    )?;
    let [Value::Curve(curve)] = result.as_slice() else {
        panic!("expected one preview curve");
    };
    Ok(Arc::clone(curve))
}

const DUMBBELL: [[f64; 3]; 12] = [
    [0., 0., 7.],
    [4., 0., 7.],
    [4., 1.5, 7.],
    [8., 1.5, 7.],
    [8., 0., 7.],
    [12., 0., 7.],
    [12., 4., 7.],
    [8., 4., 7.],
    [8., 2.5, 7.],
    [4., 2.5, 7.],
    [4., 4., 7.],
    [0., 4., 7.],
];

#[test]
fn remote_neck_contact_crossing_and_valid_narrow_gap() {
    // Both long neck edges still run in their original directions at d=0.6.
    // They meet at d=0.5 and cross above it. A split into two loops is not
    // supported by the single-curve preview; fail rather than publish a loop.
    for closed in [false, true] {
        for d in [0.5, 0.6, 1.] {
            let error = preview(&DUMBBELL, closed, d, &|| false).unwrap_err();
            assert!(error.contains("自己"), "{error}");
        }
    }
    let d = 0.5 - 2_f64.powi(-20);
    let valid = preview(&DUMBBELL, true, d, &|| false).unwrap();
    assert!(valid.closed);
    assert!(valid.geometry.is_none());
    assert_eq!(valid.points.len(), 12);
    assert!(valid.points[2][1] < valid.points[8][1]);

    let mut reverse = DUMBBELL;
    reverse.reverse();
    assert!(preview(&reverse, true, -0.6, &|| false).is_err());
    let outer = preview(&DUMBBELL, true, -0.25, &|| false).unwrap();
    assert_eq!(outer.points[0], [-0.25, -0.25, 7.]);
}

#[test]
fn acute_corner_signed_support_and_short_edge_reversal() {
    let points = [[0., 0., 0.], [5., 0., 0.], [4., 0.3, 0.]];
    let result = preview(&points, false, -0.25, &|| false).unwrap();
    let q = &result.points;
    assert!((q[1][1] + 0.25).abs() < 1e-12);
    // The second support line has unit left normal (-0.3, -1) / hypot(1, 0.3).
    let residual = (-0.3 * (q[1][0] - 5.) - q[1][1]) / 1_f64.hypot(0.3);
    assert!((residual + 0.25).abs() < 1e-12);
    assert!(preview(&points, false, 0.25, &|| false).is_err());

    let tiny = [[0., 0., 0.], [1e-10, 0., 0.], [1., 0., 0.]];
    let valid = preview(&tiny, false, 100., &|| false).unwrap();
    assert_eq!(valid.points[1], [1e-10, 100., 0.]);

    // A Z difference within the unchanged plane tolerance must not shrink
    // the XY offset of a very short projected edge.
    let near_xy = [[0., 0., 0.], [1e-10, 0., 1e-9]];
    let projected = preview(&near_xy, false, 1., &|| false).unwrap();
    assert_eq!(projected.points, vec![[0., 1., 0.], [1e-10, 1., 1e-9]]);

    let u = [
        [0., 0., 0.],
        [10., 0., 0.],
        [10., 10., 0.],
        [7., 10., 0.],
        [7., 3., 0.],
        [3., 3., 0.],
        [3., 10., 0.],
        [0., 10., 0.],
    ];
    assert!(preview(&u, true, -1., &|| false).is_ok());
    assert!(preview(&u, true, -2., &|| false).is_err());
    assert!(preview(&u, true, -2.5, &|| false).is_err());
}

#[test]
fn collapse_even_when_the_inverted_polygon_is_simple() {
    let points = [[0., 0., 0.], [8., 0., 0.], [8., 8., 0.], [0., 8., 0.]];
    let valid = preview(&points, true, 3., &|| false).unwrap();
    assert_eq!(
        valid.points,
        vec![[3., 3., 0.], [5., 3., 0.], [5., 5., 0.], [3., 5., 0.]]
    );
    // d=5 gives another simple CCW square under naive miter construction,
    // but all four edges have reversed. Winding alone cannot detect this.
    assert!(preview(&points, true, 4., &|| false).is_err());
    assert!(preview(&points, true, 5., &|| false).is_err());

    let shift = 2_f64.powi(29);
    let translated = DUMBBELL.map(|p| [p[0] + shift, p[1] - shift, p[2]]);
    let result = preview(&translated, true, 0.25, &|| false).unwrap();
    assert_eq!(result.points[0], [shift + 0.25, -shift + 0.25, 7.]);
    assert!(preview(&translated, true, 0.5, &|| false).is_err());
}

#[test]
fn finite_output_and_cancellation_during_validation() {
    let points = [[0., 0., 0.], [2., 0., 0.], [2., 2., 0.]];
    assert!(preview(&points, false, f64::INFINITY, &|| false).is_err());
    let invalid = [[0., 0., 0.], [2., f64::NAN, 0.]];
    assert!(preview(&invalid, false, 1., &|| false).is_err());
    let overflow = [[1e308, 0., 0.], [1e308, -1., 0.]];
    assert!(preview(&overflow, false, f64::MAX, &|| false).is_err());

    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() > 2 * DUMBBELL.len() + 1
    };
    assert!(preview(&DUMBBELL, true, 0.25, &stop).is_err());
}

#[test]
#[ignore = "manual release timing; copy this fixture to the pinned base for comparison"]
fn preview_timing() {
    for (n, repeats) in [(64, 100), (512, 40), (4096, 10)] {
        let points: Vec<_> = (0..n)
            .map(|i| {
                let t = TAU * f64::from(i) / f64::from(n);
                [1000. * t.cos(), 1000. * t.sin(), 0.]
            })
            .collect();
        assert!(preview(&points, true, 0.1, &|| false).is_ok());
        let start = Instant::now();
        for _ in 0..repeats {
            assert!(black_box(preview(black_box(&points), true, 0.1, &|| false)).is_ok());
        }
        println!(
            "{n} vertices: {:.3} us/call ({repeats} repetitions)",
            start.elapsed().as_secs_f64() * 1e6 / f64::from(repeats)
        );
    }
}
