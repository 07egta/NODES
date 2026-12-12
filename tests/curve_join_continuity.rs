//! Independent endpoint geometry oracles, not display polylines or sampled curvature.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::kernel_ops::continuity;
use nodes::model::Curve;

fn exact(g: CurveGeometry) -> Curve {
    Curve {
        geometry: Some(g),
        ..Curve::default()
    }
}

fn bezier(points: Vec<[f64; 3]>) -> Curve {
    exact(CurveGeometry::nurbs(NurbsCurve::bezier(points).unwrap()))
}

fn incoming() -> Curve {
    bezier(vec![[-2., 0., 0.], [0., 0., 0.]])
}

#[test]
fn polynomial_joins_distinguish_every_grade() {
    let a = incoming();
    // x=t, y=t^n. At t=0 all y derivatives through n-1 vanish.
    // For n>=2 the speed is one and the first differing geometric jet
    // is order n. For n=1 the tangent makes a 45-degree angle.
    for n in 1..=5 {
        let b = bezier(
            (0..=n)
                .map(|i| [i as f64 / n as f64, if i == n { 1. } else { 0. }, 0.])
                .collect(),
        );
        let report = continuity(&a, &b).unwrap();
        assert_eq!(report[0], (n - 1) as f64, "degree {n}: {report:?}");
        assert!(report[1] < 1e-12);
        if n == 1 {
            assert!((report[2] - 45.).abs() < 1e-10);
        } else {
            assert!(report[2] < 1e-10);
        }
        let expected_curvature = if n == 2 { 2. } else { 0. };
        assert!((report[3] - expected_curvature).abs() < 1e-10);
    }
}

#[test]
fn disconnected_and_opposed_tangents_are_not_smooth() {
    let a = incoming();
    let b = bezier(vec![[0.01, 0., 0.], [1.01, 0., 0.]]);
    let gap = continuity(&a, &b).unwrap();
    assert_eq!(gap[0], -1.);
    assert!((gap[1] - 0.01).abs() < 1e-12);
    let b = bezier(vec![[0., 0., 0.], [-1., 0., 0.]]);
    let opposed = continuity(&a, &b).unwrap();
    assert_eq!(opposed[0], 0.);
    assert!((opposed[2] - 180.).abs() < 1e-10);
}

#[test]
fn nonlinear_rational_parameterization_of_line_is_g4() {
    // x(t)=6t/(1+t); its native derivatives through order four
    // are nonzero, but its arc-length derivatives above order one vanish.
    let b = exact(CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0., 0., 0.], [3., 0., 0.]],
            vec![1., 2.],
            vec![0., 0., 1., 1.],
        )
        .unwrap(),
    ));
    let result = continuity(&incoming(), &b).unwrap();
    assert_eq!(result[0], 4., "{result:?}");
    assert!(result[3] < 1e-10);
}

#[test]
fn split_circle_with_unequal_intervals_and_reversal_is_g4() {
    let circle = CurveGeometry::circle([0.; 3], [0., 0., 1.], 2.).unwrap();
    let a = circle.subcurve(0., 0.125).unwrap();
    let b = circle.subcurve(0.125, 0.75).unwrap();
    for (a, b) in [(a.clone(), b.clone()), (b.reversed(), a.reversed())] {
        let result = continuity(&exact(a), &exact(b)).unwrap();
        assert_eq!(result[0], 4., "{result:?}");
        assert!(result[1] < 1e-10);
        assert!(result[2] < 1e-8);
        assert!(result[3] < 1e-10);
    }
}

#[test]
fn trim_at_kink_uses_inward_one_sided_tangents() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::polyline(vec![[0., 0., 0.], [1., 0., 0.], [1., 2., 0.]], false).unwrap(),
    );
    let a = g.subcurve(0., 0.5).unwrap();
    let b = g.subcurve(0.5, 1.).unwrap();
    let result = continuity(&exact(a), &exact(b)).unwrap();
    assert_eq!(result[0], 0.);
    assert!((result[2] - 90.).abs() < 1e-10);
}

#[test]
fn zero_speed_is_not_a_fabricated_g4() {
    let b = bezier(vec![[0., 0., 0.], [0., 0., 0.], [1., 1., 0.]]);
    assert!(continuity(&incoming(), &b).is_err());
}

#[test]
fn fourth_derivative_detects_out_of_plane_break() {
    // x=t, z=t^4: G3 but not G4, even though both curvatures
    // and their first arc-length derivatives vanish at the join.
    let b = bezier(
        (0..=4)
            .map(|i| [i as f64 / 4., 0., if i == 4 { 1. } else { 0. }])
            .collect(),
    );
    assert_eq!(continuity(&incoming(), &b).unwrap()[0], 3.);
}
#[test]
fn repeated_knot_certifies_only_the_active_inward_line() {
    let epsilon = 2.0_f64.powi(-31);
    let curve = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![
                [-6., -8., 0.],
                [-3., -4., 0.],
                [0., 0., 0.],
                [3., 4., 0.],
                [6. - 4. * epsilon, 8. + 3. * epsilon, 0.],
            ],
            vec![1., 2.0_f64.powi(-10), 1., 2.0_f64.powi(-11), 1.],
            vec![0., 0., 0., 0.5, 0.5, 1., 1., 1.],
        )
        .unwrap(),
    );
    let a = curve.subcurve(0., 0.5).unwrap();
    let b = curve.subcurve(0.5, 1.).unwrap();
    // Matching tangents, but the right-hand span has curvature 1/5120 mm^-1.
    for (first, second) in [(a.clone(), b.clone()), (b.reversed(), a.reversed())] {
        let r = continuity(&exact(first), &exact(second)).unwrap();
        assert_eq!(r[0], 1., "{r:?}");
        assert!((r[3] - 1. / 5120.).abs() < 1e-9, "{r:?}");
    }
    let line = CurveGeometry::nurbs(NurbsCurve::bezier(vec![[0.; 3], [3., 4., 0.]]).unwrap());
    for (first, second) in [(a.clone(), line.clone()), (line.reversed(), a.reversed())] {
        let r = continuity(&exact(first), &exact(second)).unwrap();
        assert_eq!(r[0], 4., "{r:?}");
        assert!(r[3] < 1e-12, "{r:?}");
    }
}

#[test]
fn rational_line_keeps_geometric_grade_under_exact_rotation() {
    for d in [[5., 0., 0.], [3., 4., 0.]] {
        let a = CurveGeometry::nurbs(NurbsCurve::bezier(vec![d.map(|x| -x), [0.; 3]]).unwrap());
        let b = CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[0.; 3], d, d.map(|x| 2. * x)],
                vec![1., 2.0_f64.powi(-11), 1.],
                vec![0., 0., 0., 1., 1., 1.],
            )
            .unwrap(),
        );
        for (first, second) in [(a.clone(), b.clone()), (b.reversed(), a.reversed())] {
            let r = continuity(&exact(first), &exact(second)).unwrap();
            assert_eq!(r[0], 4., "{r:?}");
            assert_eq!(r[3], 0.);
        }
    }
}

#[test]
fn straight_span_certificate_does_not_make_zero_speed_regular() {
    let b = bezier(vec![[0.; 3], [0.; 3], [3., 0., 0.]]);
    assert!(continuity(&incoming(), &b).is_err());
}

#[test]
fn translated_homogeneous_rounding_does_not_make_stationary_line_regular() {
    // These first two homogeneous controls differ by an exact power of two
    // yet project to one point. Anchoring by rounded Cartesian coordinates
    // can leave a small nonzero derivative with the wrong sign.
    let outgoing = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[0.1, 0., 0.], [0.1, 0., 0.], [-1., 0., 0.]],
            vec![0.1, 0.2, 1.],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .unwrap(),
    );
    let incoming = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[-2., 0., 0.], [0.1, 0., 0.]],
            vec![1., 0.1],
            vec![0., 0., 1., 1.],
        )
        .unwrap(),
    );
    for (a, b) in [
        (incoming.clone(), outgoing.clone()),
        (outgoing.reversed(), incoming.reversed()),
    ] {
        assert!(continuity(&exact(a), &exact(b)).is_err());
    }
}

#[test]
fn tiny_regular_direction_is_not_mistaken_for_stationary() {
    let tiny = f64::from_bits(1);
    let outgoing = bezier(vec![[0.; 3], [tiny, 0., 0.], [1., 0., 0.]]);
    let incoming = incoming();
    for (a, b) in [
        (incoming.clone(), outgoing.clone()),
        (
            exact(outgoing.geometry.as_ref().unwrap().reversed()),
            exact(incoming.geometry.as_ref().unwrap().reversed()),
        ),
    ] {
        let r = continuity(&a, &b).unwrap();
        assert_eq!(r[0], 4., "{r:?}");
    }
}

#[test]
fn saturated_interior_knot_keeps_stationarity_local_to_inward_span() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            [-1., 0.1, 0.1, -1., -2.].map(|x| [x, 0., 0.]).to_vec(),
            vec![1., 0.1, 0.2, 1., 1.],
            vec![0., 0., 0., 0.5, 0.5, 1., 1., 1.],
        )
        .unwrap(),
    );
    let left = g.subcurve(0., 0.5).unwrap();
    let right = g.subcurve(0.5, 1.).unwrap();
    let to_knot =
        CurveGeometry::nurbs(NurbsCurve::bezier(vec![[1.1, 0., 0.], [0.1, 0., 0.]]).unwrap());
    let leave_knot = to_knot.reversed();
    for (a, b) in [
        (left.clone(), leave_knot.clone()),
        (leave_knot.reversed(), left.reversed()),
    ] {
        assert!(continuity(&exact(a), &exact(b)).is_err());
    }
    for (a, b) in [
        (to_knot.clone(), right.clone()),
        (right.reversed(), to_knot.reversed()),
    ] {
        let r = continuity(&exact(a), &exact(b)).unwrap();
        assert_eq!(r[0], 4., "{r:?}");
    }
}

#[test]
fn saturated_interior_knot_preserves_subnormal_inward_direction() {
    let tiny = f64::from_bits(1);
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            [-1., -tiny, 0., tiny, 1.].map(|x| [x, 0., 0.]).to_vec(),
            vec![1.; 5],
            vec![0., 0., 0., 0.5, 0.5, 1., 1., 1.],
        )
        .unwrap(),
    );
    let a = g.subcurve(0., 0.5).unwrap();
    let b = g.subcurve(0.5, 1.).unwrap();
    for (a, b) in [(a.clone(), b.clone()), (b.reversed(), a.reversed())] {
        assert_eq!(continuity(&exact(a), &exact(b)).unwrap()[0], 4.);
    }
}

#[test]
fn interior_rational_stationarity_never_invents_a_positive_tangent() {
    let d = f64::from_bits(0x3ff0_0000_0000_0007);
    let support = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[0.; 3], [4. * d, 0., 0.], [d, 0., 0.]],
            vec![0.5, 0.5, 1.],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .unwrap(),
    );
    let u = 0.5_f64;
    for (trim, expected) in [
        (u, None),
        (f64::from_bits(u.to_bits() - 1), Some(4.)),
        (f64::from_bits(u.to_bits() + 1), Some(0.)),
    ] {
        let raw = support.subcurve(trim, 1.).unwrap();
        let end = raw.point(0.).unwrap();
        let approach =
            CurveGeometry::nurbs(NurbsCurve::bezier(vec![[end[0] - 1., 0., 0.], end]).unwrap());
        for (a, b) in [
            (approach.clone(), raw.clone()),
            (raw.reversed(), approach.reversed()),
        ] {
            let result = continuity(&exact(a), &exact(b));
            if let Some(grade) = expected {
                assert_eq!(result.unwrap()[0], grade, "{trim:?}");
            } else {
                assert!(result.is_err(), "{trim:?}");
            }
        }
    }
}

#[test]
fn nonuniform_unsaturated_rational_line_certifies_both_sides_of_stationary() {
    let knot_window = vec![-7., -7., -2., 4., 11., 11.];
    let n = NurbsCurve::new(
        2,
        vec![[0., 0., 0.], [14., 0., 0.], [-2., 0., 0.]],
        vec![1., 0.5, 1.],
        knot_window,
    )
    .unwrap();
    let u = 1.0_f64;
    for (trim, grade) in [
        (f64::from_bits(u.to_bits() - 1), Some(4.0)),
        (u, None),
        (f64::from_bits(u.to_bits() + 1), Some(0.0)),
    ] {
        let leaving = CurveGeometry::nurbs_on_interval(n.clone(), [trim, 4.]).unwrap();
        let p0 = leaving.point(0.).unwrap();
        let entering =
            CurveGeometry::nurbs(NurbsCurve::bezier(vec![[p0[0] - 1., p0[1], p0[2]], p0]).unwrap());
        for (a, b) in [
            (entering.clone(), leaving.clone()),
            (leaving.reversed(), entering.reversed()),
        ] {
            let v = continuity(&exact(a), &exact(b));
            if let Some(expected) = grade {
                assert_eq!(v.unwrap()[0], expected, "{trim:?}");
            } else {
                assert!(v.is_err(), "{trim:?}");
            }
        }
    }
}

#[test]
fn linear_projective_direction_is_not_the_difference_of_weighted_x() {
    let n = NurbsCurve::new(
        1,
        vec![[4., 0., 0.], [2., 0., 0.]],
        vec![0.25, 1.],
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let leaving = CurveGeometry::nurbs_on_interval(n, [0.5, 1.]).unwrap();
    let p0 = leaving.point(0.).unwrap();
    let entering =
        CurveGeometry::nurbs(NurbsCurve::bezier(vec![[p0[0] - 1., 0., 0.], p0]).unwrap());
    assert_eq!(
        continuity(&exact(entering), &exact(leaving)).unwrap()[0],
        0.
    );
}

#[test]
fn clamped_cubic_interior_stationarity_survives_homogeneous_rounding() {
    // These are Euclidean poles. The stored X numerators are [0, 3d, 2d, 3d].
    let d = f64::from_bits(0x3ff0_0000_0000_0006);
    let n = NurbsCurve::new(
        3,
        [0., 6. * d, 4. * d, 3. * d].map(|x| [x, 0., 0.]).to_vec(),
        vec![0.5, 0.5, 0.5, 1.],
        vec![0., 0., 0., 0., 1., 1., 1., 1.],
    )
    .unwrap();
    for (trim, grade) in [
        (0.5_f64.next_down(), Some(4.)),
        (0.5, None),
        (0.5_f64.next_up(), Some(0.)),
    ] {
        let leaving = CurveGeometry::nurbs_on_interval(n.clone(), [trim, 1.]).unwrap();
        let p0 = leaving.point(0.).unwrap();
        let entering =
            CurveGeometry::nurbs(NurbsCurve::bezier(vec![[p0[0] - 1., p0[1], p0[2]], p0]).unwrap());
        for (a, b) in [
            (entering.clone(), leaving.clone()),
            (leaving.reversed(), entering.reversed()),
        ] {
            let result = continuity(&exact(a), &exact(b));
            if let Some(expected) = grade {
                assert_eq!(result.unwrap()[0], expected, "{trim:?}");
            } else {
                assert!(result.is_err(), "{trim:?}");
            }
        }
    }
}

#[test]
fn piecewise_cubic_picks_the_inward_span_in_both_traversals() {
    let curve = NurbsCurve::new(
        3,
        [0., 1., 2., 3., 2., 1., 0.].map(|x| [x, 0., 0.]).to_vec(),
        vec![1.; 7],
        vec![0., 0., 0., 0., 1., 1., 1., 2., 2., 2., 2.],
    )
    .unwrap();
    let left = CurveGeometry::nurbs_on_interval(curve.clone(), [0., 1.]).unwrap();
    let right = CurveGeometry::nurbs_on_interval(curve, [1., 2.]).unwrap();
    for (a, b) in [
        (left.clone(), right.clone()),
        (right.reversed(), left.reversed()),
    ] {
        let value = continuity(&exact(a), &exact(b)).unwrap();
        assert_eq!(value[0], 0., "{value:?}");
        assert_eq!(value[1], 0., "{value:?}");
    }
}

#[test]
fn separate_copies_of_the_same_quadratic_share_the_exact_seam_position() {
    let anchor = 2_f64.powi(29);
    let seam = f64::from_bits(anchor.to_bits() + 3);
    let end = f64::from_bits(anchor.to_bits() + 8);
    let z = 2_f64.powi(40);
    let curve = || {
        NurbsCurve::new(
            2,
            [-z, z - 208., z - 198., z - 100.]
                .map(|x| [x, 0., 0.])
                .to_vec(),
            vec![1., 0.5, 0.0625, 0.3125],
            vec![anchor, anchor, anchor, seam, end, end, end],
        )
        .unwrap()
    };
    let left = CurveGeometry::nurbs_on_interval(curve(), [anchor, seam]).unwrap();
    let right = CurveGeometry::nurbs_on_interval(curve(), [seam, end]).unwrap();
    for (a, b) in [
        (left.clone(), right.clone()),
        (right.reversed(), left.reversed()),
    ] {
        assert_eq!(continuity(&exact(a), &exact(b)).unwrap(), [4., 0., 0., 0.]);
    }
}

#[test]
fn unrelated_quadratics_at_the_same_native_parameter_keep_their_geometric_gap() {
    let a = 2_f64.powi(29);
    let seam = f64::from_bits(a.to_bits() + 3);
    let b = f64::from_bits(a.to_bits() + 8);
    let scale = 2_f64.powi(-22);
    let z = 2_f64.powi(18);
    let gap = 2_f64.powi(-19);
    let support = |dx| {
        NurbsCurve::new(
            2,
            [-z, z - 208. * scale, z - 198. * scale, z - 100. * scale]
                .map(|x| [x + dx, 0., 0.])
                .to_vec(),
            vec![1., 0.5, 0.0625, 0.3125],
            vec![a, a, a, seam, b, b, b],
        )
        .unwrap()
    };
    let left = CurveGeometry::nurbs_on_interval(support(0.), [a, seam]).unwrap();
    for shift in [0., gap] {
        let right = CurveGeometry::nurbs_on_interval(support(shift), [seam, b]).unwrap();
        for (u, v) in [
            (left.clone(), right.clone()),
            (right.reversed(), left.reversed()),
        ] {
            let result = continuity(&exact(u), &exact(v)).unwrap();
            assert_eq!(result[2], 0., "{result:?}");
            if shift == 0. {
                assert_eq!(result, [4., 0., 0., 0.]);
            } else {
                assert_eq!(result[0], -1., "{result:?}");
                assert!((result[1] - gap).abs() <= 2_f64.powi(-33), "{result:?}");
            }
        }
    }

    // The same backing spline is not enough: the two trims must meet
    // at the same represented parameter.
    let half = f64::from_bits(a.to_bits() + 4);
    let other_trim = CurveGeometry::nurbs_on_interval(support(0.), [half, b]).unwrap();
    let different = continuity(&exact(left), &exact(other_trim)).unwrap();
    assert_eq!(different[0], -1., "{different:?}");
    assert!(different[1] > 1e-6, "{different:?}");
}
