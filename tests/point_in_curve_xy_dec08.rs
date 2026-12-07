//! Analytic XY PointInCurve fixtures, independent of the proposed plane modes.
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, NodeKind, Value};
use std::sync::Arc;

fn closed_curve(points: Vec<[f64; 3]>) -> Value {
    Value::Curve(Arc::new(Curve {
        points,
        closed: true,
        geometry: None,
    }))
}

fn locate(curve: &Value, point: [f64; 3]) -> f64 {
    let result = run_item(
        NodeKind::PointInCurve,
        &[curve, &Value::Point(point)],
        &|| false,
    )
    .unwrap();
    assert_eq!(result.len(), 1);
    result[0].number().unwrap()
}

// Changing the seam, direction, or explicit closing vertex must not change
// the classification of the same traced contour.
fn assert_variants(vertices: &[[f64; 3]], probes: &[([f64; 3], f64)]) {
    for reverse in [false, true] {
        let mut ring = vertices.to_vec();
        if reverse {
            ring.reverse();
        }
        for seam in 0..vertices.len() {
            for explicit_close in [false, true] {
                let mut points = ring.clone();
                if explicit_close {
                    points.push(ring[0]);
                }
                let curve = closed_curve(points);
                for &(point, expected) in probes {
                    assert_eq!(
                        locate(&curve, point),
                        expected,
                        "point={point:?}, reverse={reverse}, seam={seam}, explicit={explicit_close}"
                    );
                }
            }
            ring.rotate_left(1);
        }
    }
}

#[test]
fn concave_l_shape_and_reflex_vertex() {
    // [0,6] x [0,2] union [0,2] x [0,6].
    let ring = [
        [0., 0., 0.],
        [6., 0., 0.],
        [6., 2., 0.],
        [2., 2., 0.],
        [2., 6., 0.],
        [0., 6., 0.],
    ];
    assert_variants(
        &ring,
        &[
            ([1., 1., 0.], 2.),
            ([5., 1., 0.], 2.),
            ([1., 5., 0.], 2.),
            ([3., 3., 0.], 0.),
            ([3., 2., 0.], 1.),
            ([2., 2., 0.], 1.),
            ([1., 2., 0.], 2.),
            ([7., 2., 0.], 0.),
            ([2. + 1e-6, 2. + 1e-6, 0.], 0.),
            ([2. - 1e-6, 2. + 1e-6, 0.], 2.),
            ([2., 2. + 1e-6, 0.], 1.),
            ([0., 0., 0.], 1.),
            ([-1e-6, -1e-6, 0.], 0.),
            ([2. + 1e-10, 2. + 1e-10, 0.], 1.),
        ],
    );
}

#[test]
fn retraced_bridge_hole_is_a_single_contour_not_a_region_api() {
    // Outer square [0,10]^2; clockwise inner square [3,7]^2.
    // The bridge is traversed twice, so it contributes no interior parity,
    // but the node reports points on the traced bridge as boundary.
    let ring = [
        [0., 0., 0.],
        [10., 0., 0.],
        [10., 10., 0.],
        [0., 10., 0.],
        [0., 0., 0.],
        [3., 3., 0.],
        [3., 7., 0.],
        [7., 7., 0.],
        [7., 3., 0.],
        [3., 3., 0.],
    ];
    assert_variants(
        &ring,
        &[
            ([1., 2., 0.], 2.),
            ([5., 5., 0.], 0.),
            ([3., 5., 0.], 1.),
            ([3., 3., 0.], 1.),
            ([2., 2., 0.], 1.),
            ([2., 2.001, 0.], 2.),
            ([8., 8., 0.], 2.),
            ([11., 5., 0.], 0.),
            ([0., 5., 0.], 1.),
        ],
    );
}

#[test]
fn short_nonzero_edges_are_not_points() {
    // The side length exceeds path deduplication tolerance, but its square
    // is less than the old 1e-12 cutoff. Each edge midpoint is on the curve.
    let s = 5e-7;
    let ring = [[0., 0., 0.], [s, 0., 0.], [s, s, 0.], [0., s, 0.]];
    assert_variants(
        &ring,
        &[
            ([s / 2., 0., 0.], 1.),
            ([s, s / 2., 0.], 1.),
            ([s / 2., s, 0.], 1.),
            ([0., s / 2., 0.], 1.),
            ([s / 2., s / 2., 0.], 2.),
            ([s / 2., 1e-10, 0.], 1.),
            ([s / 2., -1e-10, 0.], 1.),
            ([s / 2., 5e-9, 0.], 2.),
            ([s / 2., -5e-9, 0.], 0.),
            ([0., 0., 0.], 1.),
        ],
    );
}

#[test]
fn separate_outer_and_inner_contours_have_individual_relations() {
    // Independent contours are accepted one at a time. The relationship pair
    // is evidence for a future region API, not a claim of native hole support.
    let outer = closed_curve(vec![
        [0., 0., 0.],
        [10., 0., 0.],
        [10., 10., 0.],
        [0., 10., 0.],
    ]);
    let inner = closed_curve(vec![
        [3., 3., 0.],
        [3., 7., 0.],
        [7., 7., 0.],
        [7., 3., 0.],
    ]);
    for (point, expected) in [
        ([11., 5., 0.], [0., 0.]),
        ([0., 5., 0.], [1., 0.]),
        ([1., 2., 0.], [2., 0.]),
        ([3., 5., 0.], [2., 1.]),
        ([5., 5., 0.], [2., 2.]),
    ] {
        assert_eq!([locate(&outer, point), locate(&inner, point)], expected);
    }
}
