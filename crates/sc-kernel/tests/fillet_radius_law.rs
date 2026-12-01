use solidcraft_geom::Vec3;
use solidcraft_kernel::{KernelError, RadiusSpline, box_solid, fillet_variable_spline};

fn sample_law(knots: Vec<f64>, radii: Vec<f64>) -> RadiusSpline {
    RadiusSpline { degree: 1, knots, radii }
}

/// No transition face is constructed for a jump in the radius.
#[test]
fn variable_fillet_rejects_discontinuous_radius_knots() {
    let body = box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.)).unwrap();
    let at = Vec3::new(10., 10., 30.);
    let start = Vec3::new(10., 0., 30.);
    let jump = sample_law(vec![0., 0., 0.5, 0.5, 1., 1.], vec![2., 2., 5., 5.]);
    assert_eq!(jump.eval(0.49), 2.);
    assert_eq!(jump.eval(0.51), 5.);
    assert!(matches!(fillet_variable_spline(&body, at, start, &jump), Err(KernelError::Invalid(_))));
}

#[test]
fn variable_fillet_rejects_extra_endpoint_knots_from_either_pick_direction() {
    let body = box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.)).unwrap();
    let at = Vec3::new(10., 10., 30.);
    for start in [Vec3::new(10., 0., 30.), Vec3::new(10., 20., 30.)] {
        for law in [sample_law(vec![0., 0., 0., 0.5, 1., 1.], vec![2., 2., 5., 5.]), sample_law(vec![0., 0., 0.5, 1., 1., 1.], vec![2., 2., 5., 5.])]
        {
            assert!(matches!(fillet_variable_spline(&body, at, start, &law), Err(KernelError::Invalid(_))));
        }
    }
}

#[test]
fn variable_fillet_accepts_degree_multiplicity_and_a_zero_endpoint() {
    let body = box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.)).unwrap();
    let at = Vec3::new(10., 10., 30.);
    let start = Vec3::new(10., 0., 30.);
    let linear = sample_law(vec![0., 0., 0.5, 1., 1.], vec![2., 3.5, 5.]);
    let cubic = RadiusSpline::through(&[(0., 0.), (0.5, 4.), (1., 2.)], true);
    for law in [linear, cubic] {
        let forward = fillet_variable_spline(&body, at, start, &law).unwrap();
        assert_eq!(forward.unmeshed_faces(), 0);
        let reverse = fillet_variable_spline(&body, at, Vec3::new(10., 20., 30.), &law.reversed()).unwrap();
        assert_eq!(reverse.unmeshed_faces(), 0);
    }
}
