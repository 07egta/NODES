use nodes::implicit::{box_sdf, capsule_sdf, cylinder_sdf, sphere_sdf, torus_sdf};

fn assert_distance(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-12,
        "distance {actual}, expected {expected}"
    );
}

#[test]
fn existing_sphere_and_box_sign_and_distance_contracts() {
    for (p, expected) in [
        ([0., 0., 0.], -2.),
        ([0., -1., 0.], -1.),
        ([2., 0., 0.], 0.),
        ([3., 4., 12.], 11.),
    ] {
        assert_distance(sphere_sdf(p, 2.), expected);
    }
    for (p, expected) in [
        ([0., 0., 0.], -2.),
        ([0., 0., -3.], -1.),
        ([0., 3., 0.], 0.),
        ([2., 3., 4.], 0.),
        ([5., 0., 0.], 3.),
        ([5., 7., 0.], 5.),
        ([5., 7., 16.], 13.),
    ] {
        assert_distance(box_sdf(p, [2., 3., 4.]), expected);
    }
}

#[test]
fn capped_cylinder_side_cap_and_rim_have_euclidean_distances() {
    for (p, expected) in [
        ([0., 0., 0.], -2.),
        ([0., 0., 2.], -1.),
        ([1., 0., 0.], -1.),
        ([2., 0., 0.], 0.),
        ([0., 0., -3.], 0.),
        ([2., 0., 3.], 0.),
        ([3., 4., 0.], 3.),
        ([0., 0., -5.], 2.),
        // Closest point lies on the rim at (2, 0, 3): 3-4-5 triangle.
        ([5., 0., 7.], 5.),
        ([0., -5., -7.], 5.),
    ] {
        assert_distance(cylinder_sdf(p, 2., 3.), expected);
    }
}

#[test]
fn ring_torus_has_a_hole_and_a_circular_tube() {
    for (p, expected) in [
        ([5., 0., 0.], -2.),
        ([0., 5., 1.], -1.),
        ([0., 0., 0.], 3.),
        ([2., 0., 0.], 1.),
        ([3., 0., 0.], 0.),
        ([7., 0., 0.], 0.),
        ([0., -5., -2.], 0.),
        // Nearest tube centre is (5, 0, 0); centreline distance is 5.
        ([8., 0., 4.], 3.),
        ([0., -8., -4.], 3.),
    ] {
        assert_distance(torus_sdf(p, 5., 2.), expected);
    }
}

#[test]
fn capsule_has_a_cylindrical_body_and_hemispherical_ends() {
    for (p, expected) in [
        ([0., 0., 0.], -2.),
        ([0., 0., 3.], -2.),
        ([0., 0., 4.], -1.),
        ([2., 0., -2.], 0.),
        ([0., 0., 5.], 0.),
        ([0., 0., -6.], 1.),
        ([3., 4., 0.], 3.),
        // Closest segment endpoint (0, 0, 3) is five units away.
        ([3., 0., 7.], 3.),
        ([0., -3., -7.], 3.),
    ] {
        assert_distance(capsule_sdf(p, 2., 3.), expected);
    }
    assert_distance(capsule_sdf([0.; 3], 2., 0.), -2.);
    assert_distance(capsule_sdf([3., 4., 0.], 2., 0.), 3.);
    assert_distance(capsule_sdf([0., 0., -2.], 2., 0.), 0.);
}

#[test]
fn primitive_distances_scale_without_squaring_overflow_or_underflow() {
    for scale in [1e-200, 1e200] {
        let point = |p: [f64; 3]| p.map(|v| v * scale);
        assert_distance(sphere_sdf(point([3., 4., 0.]), 2. * scale) / scale, 3.);
        assert_distance(
            box_sdf(point([5., 7., 0.]), point([2., 3., 4.])) / scale,
            5.,
        );
        assert_distance(
            cylinder_sdf(point([5., 0., 7.]), 2. * scale, 3. * scale) / scale,
            5.,
        );
        assert_distance(
            torus_sdf(point([8., 0., 4.]), 5. * scale, 2. * scale) / scale,
            3.,
        );
        assert_distance(
            capsule_sdf(point([3., 0., 7.]), 2. * scale, 3. * scale) / scale,
            3.,
        );
    }
}

#[test]
fn new_primitives_do_not_mask_invalid_parameters_or_coordinates() {
    let p = [0.; 3];
    for bad in [0., -1., f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(cylinder_sdf(p, bad, 3.).is_nan());
        assert!(cylinder_sdf(p, 2., bad).is_nan());
        assert!(torus_sdf(p, bad, 2.).is_nan());
        assert!(torus_sdf(p, 5., bad).is_nan());
        assert!(capsule_sdf(p, bad, 3.).is_nan());
    }
    for bad in [-1., f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(capsule_sdf(p, 2., bad).is_nan());
    }
    assert!(torus_sdf(p, 2., 2.).is_nan());
    assert!(torus_sdf(p, 1., 2.).is_nan());
    for bad_point in [
        [f64::NAN, 0., 0.],
        [0., f64::INFINITY, 0.],
        [0., 0., f64::NEG_INFINITY],
    ] {
        assert!(cylinder_sdf(bad_point, 2., 3.).is_nan());
        assert!(torus_sdf(bad_point, 5., 2.).is_nan());
        assert!(capsule_sdf(bad_point, 2., 3.).is_nan());
    }
}
