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
