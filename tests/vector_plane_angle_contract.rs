//! Analytic contracts for the existing single-output 3D and planar angles.
use nodes::gh_vector;
use nodes::math_nodes;
use nodes::model::{NodeKind, Value};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

fn planar(a: [f64; 3], b: [f64; 3], n: [f64; 3]) -> Result<f64, String> {
    let values = [
        Value::Point(a),
        Value::Point(b),
        Value::Number(n[0]),
        Value::Number(n[1]),
        Value::Number(n[2]),
    ];
    let refs = [&values[0], &values[1], &values[2], &values[3], &values[4]];
    let out = gh_vector::run_item(NodeKind::VectorPlaneAngle, &refs, &|| false)?;
    assert_eq!(out.len(), 1);
    out[0].number()
}

fn unsigned(a: [f64; 3], b: [f64; 3]) -> f64 {
    let values = [Value::Point(a), Value::Point(b)];
    let out = math_nodes::run_item(NodeKind::VectorAngle, &[&values[0], &values[1]], &|| false)
        .unwrap();
    assert_eq!(out.len(), 1);
    out[0].number().unwrap()
}

fn close(actual: f64, expected: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= 8.0 * f64::EPSILON,
        "actual {actual:e}, expected {expected:e}"
    );
}

#[test]
fn planar_radians_parallel_antiparallel_and_right_handed_axes() {
    for axis in 0..3 {
        let mut a = [0.; 3];
        let mut b = [0.; 3];
        let mut n = [0.; 3];
        a[axis] = 1.;
        b[(axis + 1) % 3] = 1.;
        n[(axis + 2) % 3] = 1.;
        assert_eq!(planar(a, a, n).unwrap().to_bits(), 0);
        close(planar(a, a.map(|x| -2. * x), n).unwrap(), PI);
        close(planar(a, b, n).unwrap(), FRAC_PI_2);
        close(planar(b, a, n).unwrap(), 3. * FRAC_PI_2);
        close(planar(a, b, n.map(|x| -8. * x)).unwrap(), 3. * FRAC_PI_2);
        close(unsigned(a, b), FRAC_PI_2);
        close(unsigned(b, a), FRAC_PI_2);
    }
}

#[test]
fn projected_angle_ignores_normal_components_and_normal_magnitude() {
    // [1,-1,0] and [1,1,-2] are orthogonal; their cross is [2,2,2].
    // Add multiples of [1,1,1], without changing their planar directions.
    let a = [4., 2., 3.];
    let b = [3., 3., 0.];
    for n in [[1., 1., 1.], [8., 8., 8.]] {
        close(planar(a, b, n).unwrap(), FRAC_PI_2);
        close(planar(b, a, n).unwrap(), 3. * FRAC_PI_2);
    }
    let a = [1., 0., 1.];
    let b = [0., 1., 1.];
    close(unsigned(a, b), PI / 3.);
    close(planar(a, b, [0., 0., 1.]).unwrap(), FRAC_PI_2);
}

#[test]
fn exact_small_integer_determinant_retains_direction() {
    // Exact 2D determinant is +1; dot is 2(N-1)^2.
    // The analytic angle differs from 1/dot by less than an f64 ULP.
    let n = 1_000_000_000_i128;
    let a = [n - 1, n - 2, 0];
    let b = [n, n - 1, 0];
    assert_eq!(a[0] * b[1] - a[1] * b[0], 1);
    let expected = 1. / (2 * (n - 1) * (n - 1)) as f64;
    let a = a.map(|x| x as f64);
    let b = b.map(|x| x as f64);
    for (axis, normal) in [
        ([0, 1, 2], [0., 0., 1.]),
        ([2, 0, 1], [1., 0., 0.]),
        ([1, 2, 0], [0., 1., 0.]),
    ] {
        let a = axis.map(|i| a[i]);
        let b = axis.map(|i| b[i]);
        let actual = planar(a, b, normal).unwrap();
        assert!(actual > 0.);
        assert!((actual - expected).abs() <= expected * 8. * f64::EPSILON);
        assert_eq!(planar(b, a, normal).unwrap().to_bits(), TAU.to_bits() - 1);
    }
}

#[test]
fn negative_tiny_angle_stays_inside_half_open_range() {
    let a = [1., 0., 0.];
    let n = [0., 0., 1.];
    let t = 2.0_f64.powi(-60);
    let positive = planar(a, [1., t, 0.], n).unwrap();
    assert!(positive > 0.);
    assert!((positive - t).abs() <= t * 4. * f64::EPSILON);
    let negative = planar(a, [1., -t, 0.], n).unwrap();
    assert!((0.0..TAU).contains(&negative));
    assert_eq!(negative.to_bits(), TAU.to_bits() - 1);
}

#[test]
fn degeneracy_and_existing_projection_cutoff_remain_errors() {
    let x = [1., 0., 0.];
    let y = [0., 1., 0.];
    let z = [0., 0., 1.];
    for invalid in [[0.; 3], [f64::NAN, 0., 0.], [f64::INFINITY, 0., 0.]] {
        assert!(planar(invalid, y, z).is_err());
        assert!(planar(x, invalid, z).is_err());
        assert!(planar(x, y, invalid).is_err());
    }
    assert!(planar(z, y, z).is_err());
    assert!(planar([1e-10, 0., 1.], y, z).is_err());
    close(planar([2e-9, 0., 1.], y, z).unwrap(), FRAC_PI_2);
}
