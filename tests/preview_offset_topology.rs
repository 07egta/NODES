//! Regressions for the existing single-polyline XY preview offset only.
//! No exact NURBS offset or general intersection contract is asserted.

use nodes::curve_nodes;
use nodes::model::{Curve, NodeKind, Value};
use std::sync::Arc;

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
    let output = curve_nodes::run_item(NodeKind::CurveOffsetPreview, &[&input, &distance], cancel)?;
    let [Value::Curve(curve)] = output.as_slice() else {
        panic!("expected one preview curve");
    };
    assert_eq!(curve.closed, closed);
    assert!(curve.geometry.is_none());
    Ok(Arc::clone(curve))
}

fn check_points(actual: &[[f64; 3]], expected: &[[f64; 3]], tol: f64) {
    assert_eq!(actual.len(), expected.len());
    for (a, b) in actual.iter().zip(expected) {
        for k in 0..3 {
            assert!((a[k] - b[k]).abs() <= tol, "{a:?} != {b:?}");
        }
    }
}

const NECK: [[f64; 3]; 12] = [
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
fn concave_neck_contact_and_crossing_are_not_single_curve_results() {
    let valid = preview(&NECK, true, 0.25, &|| false).unwrap();
    check_points(
        &valid.points,
        &[
            [0.25, 0.25, 7.],
            [3.75, 0.25, 7.],
            [3.75, 1.75, 7.],
            [8.25, 1.75, 7.],
            [8.25, 0.25, 7.],
            [11.75, 0.25, 7.],
            [11.75, 3.75, 7.],
            [8.25, 3.75, 7.],
            [8.25, 2.25, 7.],
            [3.75, 2.25, 7.],
            [3.75, 3.75, 7.],
            [0.25, 3.75, 7.],
        ],
        1e-12,
    );
    // Width 1: exactly touching at 0.5, intersecting above 0.5.
    // All mitered edges still advance; the non-adjacent check is essential.
    for d in [0.5, 0.6, 1.] {
        let error = preview(&NECK, true, d, &|| false).unwrap_err();
        assert!(error.contains("自己"), "{error}");
    }
    // An open version of the same profile has no implicit closing segment,
    // but its non-adjacent interior edges still cross.
    assert!(preview(&NECK, false, 0.6, &|| false).is_err());
    let mut reversed = NECK;
    reversed.reverse();
    assert!(preview(&reversed, true, -0.6, &|| false).is_err());
    let out = preview(&reversed, true, -0.25, &|| false).unwrap();
    let mut expected = valid.points.clone();
    expected.reverse();
    check_points(&out.points, &expected, 1e-12);
}

#[test]
fn acute_miter_retains_valid_signed_result_and_refuses_overrun() {
    let p = [[0., 0., 0.], [5., 0., 0.], [3., 1., 0.]];
    let d = 0.1;
    let root = 5_f64.sqrt();
    let valid = preview(&p, false, d, &|| false).unwrap();
    check_points(
        &valid.points,
        &[
            [0., d, 0.],
            [5. - d * (2. + root), d, 0.],
            [3. - d / root, 1. - 2. * d / root, 0.],
        ],
        1e-12,
    );
    assert!(
        preview(&p, false, 2., &|| false)
            .unwrap_err()
            .contains("反転")
    );
    assert!(preview(&p, false, -2., &|| false).is_ok());
}

#[test]
fn short_edges_are_preserved_until_they_are_consumed() {
    let p = [
        [0., 0., 0.],
        [6., 0., 0.],
        [6., 2., 0.],
        [2., 2., 0.],
        [2., 6., 0.],
        [0., 6., 0.],
    ];
    let narrow = preview(&p, true, 0.99, &|| false).unwrap();
    check_points(
        &narrow.points,
        &[
            [0.99, 0.99, 0.],
            [5.01, 0.99, 0.],
            [5.01, 1.01, 0.],
            [1.01, 1.01, 0.],
            [1.01, 5.01, 0.],
            [0.99, 5.01, 0.],
        ],
        1e-12,
    );
    for d in [1., 1.1, 4.] {
        assert!(preview(&p, true, d, &|| false).is_err());
    }
    let tiny = [[0., 0., 0.], [1e-9, 0., 0.], [1., 0., 0.]];
    let out = preview(&tiny, false, 0.125, &|| false).unwrap();
    check_points(
        &out.points,
        &[[0., 0.125, 0.], [1e-9, 0.125, 0.], [1., 0.125, 0.]],
        1e-15,
    );
}

#[test]
fn translated_neck_keeps_contacts_and_valid_seam() {
    let translated = NECK.map(|p| [p[0] + 1e9, p[1] - 1e9, p[2]]);
    let out = preview(&translated, true, 0.25, &|| false).unwrap();
    let origin = preview(&NECK, true, 0.25, &|| false).unwrap();
    let expected: Vec<_> = origin
        .points
        .iter()
        .map(|p| [p[0] + 1e9, p[1] - 1e9, p[2]])
        .collect();
    check_points(&out.points, &expected, 1e-6);
    assert!(preview(&translated, true, 0.5, &|| false).is_err());
    assert!(preview(&translated, true, 0.6, &|| false).is_err());
}

#[test]
fn many_collinear_edges_and_ordinary_joint_contacts_are_valid() {
    for axis in 0..2 {
        let points: Vec<_> = (0..4096)
            .map(|i| {
                let mut p = [0.; 3];
                p[axis] = f64::from(i);
                p
            })
            .collect();
        let result = preview(&points, false, 0.5, &|| false).unwrap();
        assert_eq!(result.points.len(), points.len());
        for (a, b) in result.points.iter().zip(&points) {
            assert_eq!(a[axis], b[axis]);
            assert_eq!(a[1 - axis], if axis == 0 { 0.5 } else { -0.5 });
        }
    }
    assert!(preview(&NECK, true, 0.25, &|| true).is_err());
    let calls = std::cell::Cell::new(0_usize);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() > NECK.len() + 1
    };
    assert!(preview(&NECK, true, 0.25, &cancel).is_err());
}

/// Copy this test file into a worktree at the pinned base and run the same
/// command on both revisions, on the same machine and profile.
#[test]
#[ignore = "manual same-machine timing comparison; no wall-clock assertion"]
fn preview_offset_timings() {
    use std::hint::black_box;
    use std::time::Instant;

    for count in [128_usize, 1024, 4096, 16384] {
        for axis in 0..2 {
            let points: Vec<_> = (0..count)
                .map(|i| {
                    let mut p = [0.; 3];
                    p[axis] = i as f64;
                    p
                })
                .collect();
            for _ in 0..5 {
                black_box(preview(&points, false, 0.25, &|| false).unwrap());
            }
            let mut times = Vec::with_capacity(21);
            for _ in 0..21 {
                let start = Instant::now();
                black_box(preview(&points, false, 0.25, &|| false).unwrap());
                times.push(start.elapsed().as_nanos());
            }
            times.sort_unstable();
            eprintln!(
                "points={count} axis={axis} median_ns={} p90_ns={}",
                times[10], times[18]
            );
        }
    }
}
