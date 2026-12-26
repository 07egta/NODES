use nodes::{
    engine::Evaluator,
    model::Value,
    persistence,
    surface_kernel::{NurbsSurface, Surface},
};
use std::{
    cell::Cell,
    f64::consts::{PI, TAU},
};

fn close(x: f64, y: f64, tol: f64) {
    assert!((x - y).abs() <= tol, "{x} != {y}, tol {tol}");
}
fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

#[test]
fn cylinder_unrolls_to_a_line_after_multiple_turns_in_either_direction() {
    let s = Surface::frustum(5., 5., 200.).unwrap();
    for angle in [0_f64, 23., -15., 160., 180., 205.] {
        let (sn, cs) = angle.to_radians().sin_cos();
        let line = s
            .geodesic([0.98, 0.5], angle, 120., 0.0001, &|| false)
            .unwrap();
        assert!(!line.closed && line.geometry.is_none());
        let mut arc = 0.;
        for pair in line.points.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let theta = (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1]);
            arc += 5. * theta;
            assert!(theta * cs > 0.);
            close(b[0].hypot(b[1]), 5., 1e-11);
            close(b[2], 100. + arc * sn / cs, 2e-7);
            assert!(5. - 0.5 * (a[0] + b[0]).hypot(a[1] + b[1]) < 0.00010001);
        }
        close(arc, 120. * cs, 2e-7);
    }
}

#[test]
fn sphere_passes_a_pole_without_restarting_the_parameterization() {
    let s = Surface::sphere(11.).unwrap();
    for angle in [0_f64, 30., 90., -90., 172.] {
        let path = s
            .geodesic([0., 0.5], angle, 11. * PI, 0.001, &|| false)
            .unwrap();
        let (sn, cs) = angle.to_radians().sin_cos();
        for p in &path.points {
            close(dist(*p, [0.; 3]), 11., 1e-12);
            close(sn * p[1] - cs * p[2], 0., 1e-12);
        }
        assert!(dist(*path.points.last().unwrap(), [-11., 0., 0.]) < 1e-12);
        for pair in path.points.windows(2) {
            let mid = std::array::from_fn(|i| (pair[0][i] + pair[1][i]) * 0.5);
            assert!(11. - dist(mid, [0.; 3]) <= 0.001000001);
        }
    }
    assert!(s.geodesic([0.8, 1.], 23., 10., 0.1, &|| false).is_err());
}

#[test]
fn geodesics_respect_a_skew_rational_parameterization_and_the_edge() {
    // Non-uniform rational coordinates on a flat parallelogram.
    let s = Surface::nurbs(
        NurbsSurface::new(
            2,
            2,
            1,
            1,
            vec![0., 0., 1., 1.],
            vec![0., 0., 1., 1.],
            vec![[0., 0., 0.], [10., 30., 0.], [40., 0., 0.], [50., 30., 0.]],
            vec![1., 0.5, 2., 1.],
        )
        .unwrap(),
    );
    let start = s.evaluate(0.2, 0.4).unwrap().point;
    for angle in [-28_f64, 0., 30., 90., 175.] {
        let (sn, cs) = angle.to_radians().sin_cos();
        let line = s
            .geodesic([0.2, 0.4], angle, 5., 0.0001, &|| false)
            .unwrap();
        for p in &line.points {
            close((p[0] - start[0]) * sn - (p[1] - start[1]) * cs, 0., 1e-7);
        }
        close(dist(*line.points.last().unwrap(), start), 5., 1e-7);
    }
    let clipped = Surface::plane(20., 30.)
        .unwrap()
        .geodesic([0.25, 0.8], 180., 200., 0.001, &|| false)
        .unwrap();
    assert!(dist(*clipped.points.last().unwrap(), [-10., 9., 0.]) < 1e-11);
}

#[test]
fn example_preserves_clairaut_integral_across_the_torus_seam() {
    let p = persistence::decode_project(include_bytes!(
        "../examples/curves/22-surface-geodesic.morph"
    ))
    .unwrap();
    let result = Evaluator::default().evaluate(&p.graph, &|| false);
    for (id, angle) in [(1, 28_f64), (2, 45.), (3, 65.)] {
        let tree = result.outputs[&id].as_ref().unwrap();
        let Value::Curve(c) = &tree.branches[&vec![0]][0] else {
            panic!()
        };
        let mut length = 0.;
        // For a unit-speed geodesic on a surface of revolution,
        // (x dy/ds - y dx/ds) is conserved. Check using adjacent chords.
        for w in c.points.windows(2) {
            let (a, b) = (w[0], w[1]);
            let ds = dist(a, b);
            length += ds;
            close((a[0].hypot(a[1]) - 35.).hypot(a[2]), 8., 1e-10);
            close(
                (a[0] * b[1] - a[1] * b[0]) / ds,
                43. * angle.to_radians().cos(),
                0.04,
            );
        }
        close(length, 225., 0.13);
    }
}

#[test]
fn invalid_inputs_knot_barriers_point_budget_and_cancellation_are_reported() {
    let s = Surface::plane(10., 20.).unwrap();
    for (angle, l, t) in [(f64::NAN, 1., 0.1), (0., -10., 0.1), (0., 1., 0.)] {
        assert!(s.geodesic([0.4, 0.4], angle, l, t, &|| false).is_err());
    }
    assert!(s.geodesic([1., 0.], 0., 3., 0.01, &|| false).is_err());
    let s = Surface::nurbs(
        NurbsSurface::new(
            3,
            2,
            1,
            1,
            vec![0., 0., 0.5, 1., 1.],
            vec![0., 0., 1., 1.],
            vec![
                [0., 0., 0.],
                [0., 5., 0.],
                [5., 0., 0.],
                [5., 5., 0.],
                [10., 0., 3.],
                [10., 5., 3.],
            ],
            vec![1.; 6],
        )
        .unwrap(),
    );
    assert!(s.geodesic([0.49, 0.4], 0., 4., 0.001, &|| false).is_err());
    let s = Surface::sphere(5.).unwrap();
    assert!(
        s.geodesic([0.3, 0.6], 0., 100. * TAU, 1e-9, &|| false)
            .is_err()
    );
    let calls = Cell::new(0);
    assert!(
        Surface::torus(10., 3.)
            .unwrap()
            .geodesic([0., 0.], 0., 100., 0.01, &|| {
                calls.set(calls.get() + 1);
                calls.get() > 35
            })
            .is_err()
    );
    assert!(calls.get() > 35);
}
#[test]
fn unrolled_cone_sector_matches_the_geodesic_endpoint() {
    let mut worst: f64 = 0.;
    for (r0, r1, height) in [(10_f64, 20_f64, 80_f64), (4., 40., 50.), (15., 15.01, 35.)] {
        let s = Surface::frustum(r0, r1, height).unwrap();
        let k = (r1 - r0) / (r1 - r0).hypot(height);
        let start = (r0 + r1) * 0.5;
        for i in 0..24 {
            let angle = 15. * i as f64;
            let (sn, cs) = angle.to_radians().sin_cos();
            let line = s
                .geodesic([0.98, 0.5], angle, 12., 1e-4, &|| false)
                .unwrap();
            let (x, y) = (start / k + 12. * sn, 12. * cs);
            let theta = 0.98 * TAU + y.atan2(x) / k;
            let r = k * x.hypot(y);
            let z = height * (r - r0) / (r1 - r0);
            let end = *line.points.last().unwrap();
            for (a, b) in end.into_iter().zip([r * theta.cos(), r * theta.sin(), z]) {
                worst = worst.max((a - b).abs());
                close(a, b, 1e-6);
            }
        }
    }
    println!("cone maximum coordinate error: {worst:e}");
}
#[test]
fn parabolic_nurbs_unrolls_by_the_analytic_arc_primitive() {
    // S(u,v) = (20u,40v,20u²), developable by X=20 integral sqrt(1+4u²) du.
    let arc = |u: f64| 10. * u * (1. + 4. * u * u).sqrt() + 5. * (2. * u).asinh();
    let p = (0..3)
        .flat_map(|i| {
            (0..2).map(move |j| {
                [
                    10. * i as f64,
                    40. * j as f64,
                    if i == 2 { 20. } else { 0. },
                ]
            })
        })
        .collect();
    let s = Surface::nurbs(
        NurbsSurface::new(
            3,
            2,
            2,
            1,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
            p,
            vec![1.; 6],
        )
        .unwrap(),
    );
    let mut worst: f64 = 0.;
    for i in 0..24 {
        let angle = 15. * i as f64;
        let (sn, cs) = angle.to_radians().sin_cos();
        let line = s.geodesic([0.5, 0.5], angle, 8., 1e-4, &|| false).unwrap();
        let [x, y, z] = *line.points.last().unwrap();
        let delta = arc(x / 20.) - arc(0.5);
        worst = worst
            .max((delta - 8. * cs).abs())
            .max((y - 20. - 8. * sn).abs());
        close(z, x * x / 20., 1e-12);
        close(delta, 8. * cs, 1e-6);
        close(y, 20. + 8. * sn, 1e-6);
    }
    println!("parabola maximum developed error: {worst:e}");
}
