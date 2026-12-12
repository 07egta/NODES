//! Main-based tests of the existing separate point and normalized UV nodes.
//! Distance here is independently derived, not a third production output.

use nodes::gh_curve_surface::run_item;
use nodes::model::{NodeKind as K, Value};
use nodes::surface_kernel::{NurbsSurface, Surface, SurfaceValue};
use nodes::surface_nodes::run;
use std::sync::Arc;

fn value(surface: &Surface) -> Value {
    Value::Surface(Arc::new(
        SurfaceValue::new(surface.clone(), &|| false).unwrap(),
    ))
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

fn near(actual: f64, expected: f64, tol: f64) {
    assert!(
        (actual - expected).abs() <= tol,
        "{actual} != {expected} (tol {tol})"
    );
}

fn projection(s: &Value, q: [f64; 3]) -> ([f64; 3], [f64; 2]) {
    let query = Value::Point(q);
    let args = [s, &query];
    let point = run(K::SurfaceClosestPoint, &args, &|| false).unwrap();
    let uv = run_item(K::SurfaceClosestUv, &args, &|| false).unwrap();
    let [Value::Point(p)] = point.as_slice() else {
        panic!("expected one point: {point:?}");
    };
    let [Value::Number(u), Value::Number(v)] = uv.as_slice() else {
        panic!("expected two UV numbers: {uv:?}");
    };
    assert!((0.0..=1.0).contains(u) && (0.0..=1.0).contains(v));
    (*p, [*u, *v])
}

fn folded_surface() -> Surface {
    // S has two planar faces z = |x|, -2 <= x <= 2, 0 <= y <= 2.
    // Native U knot 6 maps to normalized 0.25, not 0.5.
    Surface::nurbs(
        NurbsSurface::new(
            3,
            2,
            1,
            1,
            vec![4., 4., 6., 12., 12.],
            vec![-3., -3., 7., 7.],
            vec![
                [-2., 0., 2.],
                [-2., 2., 2.],
                [0., 0., 0.],
                [0., 2., 0.],
                [2., 0., 2.],
                [2., 2., 2.],
            ],
            vec![1.; 6],
        )
        .unwrap(),
    )
}

#[test]
fn sloping_frustum_meridian_projection_and_rims() {
    // In the radius-height plane the meridian runs from (2,0) to (6,8).
    // For (8,3) its orthogonal foot is (4.4,4.8), not z = 3.
    // Also check both active rims and the reversed meridian.
    for (r0, r1, q, expected, v, d) in [
        (
            2.,
            6.,
            [4.8, 6.4, 3.],
            [2.64, 3.52, 4.8],
            0.6,
            16.2_f64.sqrt(),
        ),
        (2., 6., [0., 9., 12.], [0., 6., 8.], 1., 5.),
        (2., 6., [0., 1., -3.], [0., 2., 0.], 0., 10_f64.sqrt()),
        (2., 6., [0., 4., 4.], [0., 4., 4.], 0.5, 0.),
        (
            6.,
            2.,
            [4.8, 6.4, 5.],
            [2.64, 3.52, 3.2],
            0.4,
            16.2_f64.sqrt(),
        ),
    ] {
        let surface = Surface::frustum(r0, r1, 8.).unwrap();
        let (p, uv) = projection(&value(&surface), q);
        near(distance(p, expected), 0., 1e-12);
        near(distance(p, q), d, 1e-12);
        // The legacy nonplanar UV fallback is approximate.
        near(uv[1], v, 2e-6);
        let reconstructed = surface.evaluate(uv[0], uv[1]).unwrap().point;
        near(distance(reconstructed, expected), 0., 2e-6);
        near(distance(reconstructed, q), d, 2e-6);
    }
}

#[test]
fn folded_surface_competing_faces_and_active_boundary() {
    let surface = folded_surface();
    let s = value(&surface);
    // Query x > 0 favors the right face. Project onto z = x:
    // x = z = (0.5 + 2)/2 = 1.25. Clamp y only for the boundary case.
    for (q, expected, v, d) in [
        ([0.5, 1., 2.], [1.25, 1., 1.25], 0.5, 1.125_f64.sqrt()),
        ([0.5, 4., 2.], [1.25, 2., 1.25], 1., 5.125_f64.sqrt()),
        ([-0.5, 1., 2.], [-1.25, 1., 1.25], 0.5, 1.125_f64.sqrt()),
    ] {
        let (p, uv) = projection(&s, q);
        let u = if q[0] > 0. { 0.71875 } else { 0.09375 };
        near(uv[0], u, 1e-7);
        near(uv[1], v, 1e-7);
        near(distance(p, expected), 0., 1e-7);
        near(distance(p, q), d, 1e-7);
        near(
            distance(surface.evaluate(uv[0], uv[1]).unwrap().point, p),
            0.,
            1e-7,
        );
    }
}

#[test]
fn folded_surface_equal_distance_candidates_keep_point_and_uv_coherent() {
    let surface = folded_surface();
    let s = value(&surface);
    let q = [0., 1., 2.];
    let (p, uv) = projection(&s, q);
    // Two distinct minimizers. Do not prescribe a Grasshopper tie winner.
    let left = [-1., 1., 1.];
    let right = [1., 1., 1.];
    if distance(p, left) <= distance(p, right) {
        near(distance(p, left), 0., 1e-7);
        near(uv[0], 0.125, 1e-7);
    } else {
        near(distance(p, right), 0., 1e-7);
        near(uv[0], 0.625, 1e-7);
    }
    near(uv[1], 0.5, 1e-7);
    near(distance(p, q), 2_f64.sqrt(), 1e-7);
    near(
        distance(surface.evaluate(uv[0], uv[1]).unwrap().point, p),
        0.,
        1e-7,
    );
}

#[test]
fn plane_interior_edge_and_corner_have_consistent_derived_distance() {
    let surface = Surface::plane(8., 4.).unwrap();
    let s = value(&surface);
    for (q, expected, expected_uv, d) in [
        ([-2., 1., 5.], [-2., 1., 0.], [0.25, 0.75], 5.),
        ([-1., -6., 3.], [-1., -2., 0.], [0.375, 0.], 5.),
        ([7., 6., 12.], [4., 2., 0.], [1., 1.], 13.),
    ] {
        let (p, uv) = projection(&s, q);
        near(distance(p, expected), 0., 1e-12);
        near(uv[0], expected_uv[0], 1e-12);
        near(uv[1], expected_uv[1], 1e-12);
        near(distance(p, q), d, 1e-12);
        near(
            distance(surface.evaluate(uv[0], uv[1]).unwrap().point, p),
            0.,
            1e-12,
        );
    }
}

#[test]
fn invalid_coordinates_are_rejected_for_every_surface_representation() {
    for surface in [
        Surface::plane(8., 4.).unwrap(),
        Surface::frustum(2., 6., 8.).unwrap(),
        Surface::sphere(5.).unwrap(),
        Surface::torus(10., 2.).unwrap(),
        folded_surface(),
    ] {
        let s = value(&surface);
        for bad in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            1e9 + 1.,
            -1e9 - 1.,
        ] {
            for axis in 0..3 {
                let mut p = [1., 2., 3.];
                p[axis] = bad;
                let q = Value::Point(p);
                let args = [&s, &q];
                assert!(run(K::SurfaceClosestPoint, &args, &|| false).is_err());
                assert!(run_item(K::SurfaceClosestUv, &args, &|| false).is_err());
            }
        }
        let wrong = Value::Number(1.);
        for args in [&[&s][..], &[&s, &wrong][..], &[&wrong, &s][..]] {
            assert!(run(K::SurfaceClosestPoint, args, &|| false).is_err());
            assert!(run_item(K::SurfaceClosestUv, args, &|| false).is_err());
        }
        let q = Value::Point([1., 2., 3.]);
        assert!(run(K::SurfaceClosestPoint, &[&s, &q], &|| true).is_err());
        assert!(run_item(K::SurfaceClosestUv, &[&s, &q], &|| true).is_err());
    }
}
