use solidcraft_geom::Vec3;
use solidcraft_kernel::{Body, BoolOp, boolean, box_solid, measure_mass, sphere, transform};
use std::f64::consts::PI;

#[test]
fn diagnose_rigid_cut() {
    let side = 100_000_f64;
    let r = 40_000_f64;
    let expected = (
        side.powi(3) - 2. / 3. * PI * r.powi(3),
        6. * side * side + PI * r * r,
    );
    let run = |shift, angle| {
        let place = |b: Body| {
            if shift == Vec3::ZERO && angle == 0. {
                b
            } else {
                transform(
                    &b,
                    shift,
                    Vec3::new(0., 0., side / 2.),
                    Vec3::new(1., 2., 3.),
                    angle,
                )
                .expect("placement")
            }
        };
        eprintln!("shift={shift:?} angle={angle} expected={expected:?}");
        let block = place(
            box_solid(
                Vec3::new(-0.5, -0.5, 0.) * side,
                Vec3::new(0.5, 0.5, 1.) * side,
            )
            .unwrap(),
        );
        let ball = place(sphere(Vec3::new(0., 0., side), r).unwrap());
        let result = boolean(&block, &ball, BoolOp::Cut)
            .expect("boolean")
            .expect("empty cut");
        let closed = solidcraft_kernel::boolean_checked::has_closed_native_shells(&result);
        let issues = result.validity();
        eprintln!("closed={closed} issues={issues:?}");
        let mass = measure_mass(&result).expect("mass");
        eprintln!("volume={} area={}", mass.volume, mass.area);
        assert!(closed && issues.is_empty());
        (mass.volume, mass.area)
    };
    let base = run(Vec3::ZERO, 0.);
    let shift = Vec3::new(12_345., -23_456., 34_567.);
    let moved = run(shift, 0.37);
    for (v, a) in [base, moved, run(shift, 0.), run(Vec3::ZERO, 0.37)] {
        assert!(((v - expected.0) / expected.0).abs() < 5e-4);
        assert!(((a - expected.1) / expected.1).abs() < 5e-4);
        assert!(((v - base.0) / base.0).abs() < 1e-6);
        assert!(((a - base.1) / base.1).abs() < 1e-4);
    }
}
