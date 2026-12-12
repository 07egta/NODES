//! Independent analytic contracts for the two existing plane-fitting paths.
use nodes::gh_vector::run_list;
use nodes::model::{NodeKind, Value};
use nodes::point_cloud::{Point, deviation_stats, fit_plane, plane_deviations};

fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn norm(v: Point) -> f64 {
    dot(v, v).sqrt()
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn near(actual: f64, expected: f64, tol: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tol,
        "actual={actual:?}, expected={expected:?}, tolerance={tol:?}"
    );
}

fn parallel(actual: Point, expected: Point) {
    near(norm(actual), 1., 1e-12);
    // A geometric plane does not distinguish the two normal signs.
    let sign = dot(actual, expected).signum();
    near(norm(sub(actual, expected.map(|x| x * sign))), 0., 1e-10);
}

fn node_part(points: &[Point], part: f64) -> Result<Point, String> {
    let values: Vec<_> = points.iter().copied().map(Value::Point).collect();
    let setting = [Value::Number(part)];
    match run_list(NodeKind::PlaneFit, &[&values, &setting], &|| false)?.as_slice() {
        [Value::Point(p)] => Ok(*p),
        other => panic!("unexpected PlaneFit output: {other:?}"),
    }
}

fn tilted_normal() -> Point {
    [-1. / 5_f64.sqrt(), 0., 2. / 5_f64.sqrt()]
}

// Cartesian product of two tangent directions and independent normal noise.
// Its covariance is diagonal in the analytic orthonormal frame; no fit solver
// is used to construct the expected normal or residuals.
fn sheet(centre: Point, offsets: &[f64]) -> Vec<Point> {
    let n = tilted_normal();
    let mut points = Vec::new();
    for u in [-2., 2.] {
        for v in [-1., 1.] {
            for &d in offsets {
                points.push([
                    centre[0] + 2. * u + n[0] * d,
                    centre[1] + v,
                    centre[2] + u + n[2] * d,
                ]);
            }
        }
    }
    points
}

fn check_plane(
    points: &[Point],
    origin: Point,
    normal: Point,
    expected_distances: &[f64],
    tol: f64,
) {
    let fit = fit_plane(points, &|| false).unwrap();
    parallel(fit.normal, normal);
    near(norm(sub(fit.origin, origin)), 0., tol);

    let node_origin = node_part(points, 0.).unwrap();
    let x = node_part(points, 1.).unwrap();
    let y = node_part(points, 2.).unwrap();
    let z = node_part(points, 3.).unwrap();
    near(norm(sub(node_origin, origin)), 0., tol);
    parallel(z, normal);
    near(norm(x), 1., 1e-12);
    near(norm(y), 1., 1e-12);
    near(dot(x, y), 0., 1e-12);
    near(norm(sub(cross(x, y), z)), 0., 1e-12);

    let distances = plane_deviations(points, &|| false).unwrap();
    assert_eq!(distances.len(), points.len());
    assert_eq!(expected_distances.len(), points.len());
    for ((p, &actual), &expected) in points.iter().zip(&distances).zip(expected_distances) {
        near(actual, expected, tol);
        near(dot(sub(*p, node_origin), z).abs(), expected, tol);
    }
    let rms = (expected_distances.iter().map(|d| d * d).sum::<f64>() / points.len() as f64).sqrt();
    let max = expected_distances.iter().copied().fold(0., f64::max);
    let stats = deviation_stats(&distances).unwrap();
    near(fit.rms, rms, tol);
    near(stats.rms, rms, tol);
    near(stats.max, max, tol);
}

#[test]
fn exact_tilted_plane_and_translated_plane() {
    for origin in [[3., -4., 7.], [1e8, -2e8, 3e8]] {
        let points = sheet(origin, &[0.]);
        check_plane(&points, origin, tilted_normal(), &[0.; 4], 1e-10);
    }
}

#[test]
fn symmetric_micro_noise_has_distinct_rms_and_max() {
    let origin = [3., -4., 7.];
    for eps in [1e-4, 1e-7] {
        let points = sheet(origin, &[-eps, 0., eps]);
        let expected = [eps, 0., eps].repeat(4);
        check_plane(&points, origin, tilted_normal(), &expected, 1e-12);
        let fit = fit_plane(&points, &|| false).unwrap();
        near(fit.rms, eps * (2_f64 / 3.).sqrt(), 1e-12);
        assert!(fit.rms < eps);
        let reversed: Vec<_> = points.iter().rev().copied().collect();
        check_plane(&reversed, origin, tilted_normal(), &expected, 1e-12);
    }
}

#[test]
fn duplicate_points_preserve_multiplicity_but_not_degeneracy() {
    let points = [[0., 0., 2.], [6., 0., 2.], [0., 3., 2.], [0., 0., 2.]];
    check_plane(&points, [1.5, 0.75, 2.], [0., 0., 1.], &[0.; 4], 1e-10);
}

#[test]
fn repeated_largest_eigenvalues_still_define_a_plane() {
    let points = [[-1., -1., 2.], [-1., 1., 2.], [1., -1., 2.], [1., 1., 2.]];
    check_plane(&points, [0., 0., 2.], [0., 0., 1.], &[0.; 4], 1e-10);
}

fn reject(points: &[Point]) {
    for part in 0..4 {
        assert!(node_part(points, f64::from(part)).is_err(), "{points:?}");
    }
    assert!(fit_plane(points, &|| false).is_err(), "{points:?}");
    assert!(plane_deviations(points, &|| false).is_err(), "{points:?}");
}

#[test]
fn rank_deficiency_and_invalid_input_are_explicit_errors() {
    reject(&[]);
    reject(&[[0.; 3], [1., 0., 0.]]);
    reject(&[[2.; 3]; 4]);
    reject(&[[0.; 3], [1., 2., 3.], [2., 4., 6.], [1., 2., 3.]]);
    reject(&[[0.; 3], [1., 0., 0.], [1., 0., 0.]]);
    reject(&[[0.; 3], [1., 0., 0.], [0., f64::NAN, 0.]]);
    reject(&[[0.; 3], [1., 0., 0.], [0., f64::INFINITY, 0.]]);
}

fn axis_cloud(x: f64, y: f64, z: f64) -> [Point; 6] {
    [
        [-x, 0., 0.],
        [x, 0., 0.],
        [0., -y, 0.],
        [0., y, 0.],
        [0., 0., -z],
        [0., 0., z],
    ]
}

#[test]
fn smallest_eigenvalue_must_be_numerically_distinguishable() {
    // Eigenvalues are x^2/3, y^2/3, z^2/3; rank alone is insufficient.
    reject(&axis_cloud(1., 1., 1.));
    reject(&axis_cloud(4., 1., 1.));
    reject(&axis_cloud(4., 1. + 1e-14, 1.));
    // Control: a separated smallest eigenvalue, despite nonzero thickness.
    let points = axis_cloud(4., 1. + 1e-5, 1.);
    check_plane(
        &points,
        [0.; 3],
        [0., 0., 1.],
        &[0., 0., 0., 0., 1., 1.],
        1e-10,
    );
}

#[test]
fn cancellation_propagates() {
    let points = sheet([0.; 3], &[0.]);
    let values: Vec<_> = points.iter().copied().map(Value::Point).collect();
    let part = [Value::Number(3.)];
    assert!(run_list(NodeKind::PlaneFit, &[&values, &part], &|| true).is_err());
    assert!(fit_plane(&points, &|| true).is_err());
    assert!(plane_deviations(&points, &|| true).is_err());
}
