//! Analytic oracle tests for the node adapters; no Rhino executable required.
use nodes::gh_curve_surface;
use nodes::model::{DataType, NodeKind as K, Value};
use nodes::surface_kernel::{NurbsSurface, PlaneSurface, Surface, SurfaceValue};
use nodes::surface_nodes;
use std::{f64::consts::TAU, sync::Arc};

type P = [f64; 3];

fn val(s: Surface) -> Value {
    Value::Surface(Arc::new(SurfaceValue::new(s, &|| false).unwrap()))
}
fn n(x: f64) -> Value {
    Value::Number(x)
}
fn point(v: &Value) -> P {
    let Value::Point(p) = v else {
        panic!("expected point")
    };
    *p
}
fn run(k: K, a: &[Value]) -> Result<Vec<Value>, String> {
    surface_nodes::run(k, &a.iter().collect::<Vec<_>>(), &|| false)
}
fn nums(v: &[Value]) -> Vec<f64> {
    v.iter().map(|x| x.number().unwrap()).collect()
}
fn uv(s: &Value, p: P) -> Result<[f64; 2], String> {
    let target = Value::Point(p);
    let v = gh_curve_surface::run_item(K::SurfaceClosestUv, &[s, &target], &|| false)?;
    let v = nums(&v);
    Ok([v[0], v[1]])
}
fn near(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "{a} != {b}, tolerance {tol}");
}
fn near_p(a: P, b: P, tol: f64) {
    for i in 0..3 {
        near(a[i], b[i], tol);
    }
}
fn frame(s: &Value, u: f64, v: f64, mode: f64) -> Result<P, String> {
    Ok(point(
        &run(
            K::SurfaceFrameAt,
            &[s.clone(), Value::Point([u, v, 0.]), n(mode)],
        )?[0],
    ))
}
fn curvature(s: &Value, k: K, u: f64, v: f64) -> Vec<f64> {
    nums(&run(k, &[s.clone(), n(u), n(v)]).unwrap())
}
fn check_projection(s: &Value, target: P, expected_uv: [f64; 2], expected_p: P, distance: f64) {
    let actual_uv = uv(s, target).unwrap();
    for i in 0..2 {
        near(actual_uv[i], expected_uv[i], 2e-12);
    }
    let p = point(&run(K::SurfaceClosestPoint, &[s.clone(), Value::Point(target)]).unwrap()[0]);
    near_p(p, expected_p, 2e-10);
    near_p(
        frame(s, actual_uv[0], actual_uv[1], 0.).unwrap(),
        expected_p,
        2e-10,
    );
    near(
        nums(
            &run(
                K::SurfaceClosestDistance,
                &[s.clone(), Value::Point(target)],
            )
            .unwrap(),
        )[0],
        distance,
        2e-10,
    );
}

#[test]
fn projections_use_consistent_analytic_uv_and_distance() {
    let plane = val(Surface::plane(10., 8.).unwrap());
    check_projection(
        &plane,
        [7., -2., 3.],
        [1., 0.25],
        [5., -2., 0.],
        13_f64.sqrt(),
    );
    let cylinder = val(Surface::frustum(5., 5., 12.).unwrap());
    check_projection(&cylinder, [0., 9., 15.], [0.25, 1.], [0., 5., 12.], 5.);
    check_projection(&cylinder, [9., 0., 3.], [0., 0.25], [5., 0., 3.], 4.);
    // A point on the cylinder axis has nonunique longitude; use the kernel tie.
    check_projection(&cylinder, [0., 0., 3.], [0., 0.25], [5., 0., 3.], 5.);
    let sphere = val(Surface::sphere(5.).unwrap());
    check_projection(&sphere, [0., 0., 8.], [0., 1.], [0., 0., 5.], 3.);
    check_projection(&sphere, [0., 0., -8.], [0., 0.], [0., 0., -5.], 3.);
    check_projection(&sphere, [0., -8., 0.], [0.75, 0.5], [0., -5., 0.], 3.);
    check_projection(&sphere, [0., 0., 0.], [0., 0.5], [5., 0., 0.], 5.);
    let torus = val(Surface::torus(10., 3.).unwrap());
    check_projection(&torus, [0., 10., 8.], [0.25, 0.25], [0., 10., 3.], 5.);
    check_projection(&torus, [0., 0., 0.], [0., 0.5], [7., 0., 0.], 7.);
    check_projection(&torus, [10., 0., 0.], [0., 0.], [13., 0., 0.], 3.);
    for s in [&plane, &cylinder, &sphere, &torus] {
        assert!(uv(s, [f64::NAN, 0., 0.]).is_err());
        assert!(
            run(
                K::SurfaceClosestDistance,
                &[s.clone(), Value::Point([f64::INFINITY, 0., 0.])]
            )
            .is_err()
        );
    }
}

#[test]
fn analytic_curvatures_and_normal_orientation() {
    let plane = val(Surface::plane(10., 8.).unwrap());
    let sphere = val(Surface::sphere(5.).unwrap());
    let cylinder = val(Surface::frustum(5., 5., 12.).unwrap());
    let torus = val(Surface::torus(10., 3.).unwrap());
    for (s, u, v, k, h) in [
        (&plane, 0.3, 0.6, 0., 0.),
        (&sphere, 0.25, 0.5, 0.04, -0.2),
        (&cylinder, 0.25, 0.5, 0., -0.1),
        (&torus, 0., 0., 1. / 39., (-1. / 3. - 1. / 13.) / 2.),
        (&torus, 0., 0.5, -1. / 21., (-1. / 3. + 1. / 7.) / 2.),
    ] {
        near(curvature(s, K::SurfaceGaussianCurvature, u, v)[0], k, 1e-11);
        near(curvature(s, K::SurfaceMeanCurvature, u, v)[0], h, 1e-11);
    }
    near_p(frame(&sphere, 0.25, 0.5, 1.).unwrap(), [0., 1., 0.], 1e-12);
    near_p(frame(&sphere, 0.25, 1., 1.).unwrap(), [0., 0., 1.], 1e-12);
    assert!(frame(&sphere, 0.25, 1., 2.).is_err());
    assert!(frame(&sphere, 0.25, 1., 4.).is_err());
    assert!(
        run(
            K::SurfaceGaussianCurvature,
            &[sphere.clone(), n(0.25), n(1.)]
        )
        .is_err()
    );
    assert!(
        run(
            K::SurfacePrincipalDirection,
            &[sphere.clone(), n(0.25), n(0.5), n(1.)]
        )
        .is_err()
    );
    let legacy = curvature(&cylinder, K::SurfacePrincipalCurvatures, 0., 0.5);
    near(legacy[0], -0.2, 1e-12);
    near(legacy[1], 0., 1e-12);
    let directions = run(
        K::SurfacePrincipalDirection,
        &[cylinder.clone(), n(0.), n(0.5), n(1.)],
    )
    .unwrap();
    near(point(&directions[0])[1].abs(), 1., 1e-12);
    near(point(&directions[1])[2].abs(), 1., 1e-12);
    // Transpose a regular skew plane to reverse the surface orientation.
    let s =
        Surface::from_plane(PlaneSurface::new([1., 2., 3.], [4., 0., 0.], [2., 3., 0.]).unwrap());
    let flipped = val(s.transposed().unwrap());
    let s = val(s);
    near_p(frame(&s, 0.2, 0.7, 1.).unwrap(), [0., 0., 1.], 1e-12);
    near_p(frame(&flipped, 0.7, 0.2, 1.).unwrap(), [0., 0., -1.], 1e-12);
    near_p(frame(&s, 0.2, 0.7, 2.).unwrap(), [1., 0., 0.], 1e-12);
    near_p(frame(&s, 0.2, 0.7, 4.).unwrap(), [0., 1., 0.], 1e-12);
    let v = frame(&s, 0.2, 0.7, 3.).unwrap();
    near_p(v, [2. / 13_f64.sqrt(), 3. / 13_f64.sqrt(), 0.], 1e-12);
}

#[test]
fn domains_and_exact_isocurves_are_independent_of_preview() {
    let torus = val(Surface::torus(10., 3.).unwrap());
    assert_eq!(
        nums(&run(K::SurfaceDomainBounds, &[torus.clone(), n(0.)]).unwrap()),
        vec![0., 1., 0., 1.]
    );
    let plane = val(Surface::nurbs(
        NurbsSurface::new(
            2,
            2,
            1,
            1,
            vec![2., 2., 6., 6.],
            vec![-5., -5., -2., -2.],
            vec![[0., 0., 0.], [0., 8., 0.], [10., 0., 0.], [10., 8., 0.]],
            vec![1.; 4],
        )
        .unwrap(),
    ));
    assert_eq!(
        nums(&run(K::SurfaceDomainBounds, &[plane.clone(), n(1.)]).unwrap()),
        vec![2., 6., -5., -2.]
    );
    assert_eq!(
        nums(&run(K::SurfaceDomainBounds, &[plane.clone(), n(0.)]).unwrap()),
        vec![0., 1., 0., 1.]
    );
    near_p(frame(&plane, 0.25, 0.75, 0.).unwrap(), [2.5, 6., 0.], 1e-12);
    for u in [0., 0.125, 0.9, 1.] {
        near_p(
            frame(&torus, u, 0., 0.).unwrap(),
            frame(&torus, u, 1., 0.).unwrap(),
            1e-12,
        );
        near_p(
            frame(&torus, u, 0., 1.).unwrap(),
            frame(&torus, u, 1., 1.).unwrap(),
            1e-12,
        );
    }
    let a = run(K::SurfaceIsoCurve, &[torus.clone(), n(1.), n(0.), n(4.)]).unwrap();
    let b = run(K::SurfaceIsoCurve, &[torus.clone(), n(1.), n(0.), n(128.)]).unwrap();
    let (Value::Curve(a), Value::Curve(b)) = (&a[0], &b[0]) else {
        panic!("curve output")
    };
    assert!(a.closed && b.closed);
    assert!(a.geometry.is_some());
    assert_eq!(a.geometry, b.geometry);
    // The expected locus is the outer equator, radius 13.
    for p in &b.points {
        near(p[0].hypot(p[1]), 13., 1e-10);
        near(p[2], 0., 1e-10);
    }
    let sphere = val(Surface::sphere(5.).unwrap());
    assert!(run(K::SurfaceIsoCurve, &[sphere, n(1.), n(1.), n(48.)]).is_err());
    for bad in [-1., 0.5, 2., f64::NAN] {
        assert!(
            run(
                K::SurfaceIsoCurve,
                &[torus.clone(), n(bad), n(0.25), n(48.)]
            )
            .is_err()
        );
    }
    for bad in [3., 4.5, 513., f64::INFINITY] {
        assert!(run(K::SurfaceIsoCurve, &[torus.clone(), n(0.), n(0.25), n(bad)]).is_err());
    }
    assert!(frame(&torus, 0.25, 0.5, 0.5).is_err());
    assert!(frame(&torus, 1.1, 0.5, 0.).is_err());
    assert!(frame(&torus, f64::NAN, 0.5, 0.).is_err());
    assert!(run(K::SurfaceDomainBounds, &[torus.clone(), n(0.5)]).is_err());
    let args = [torus.clone(), n(0.), n(0.5), n(0.5)];
    assert!(run(K::SurfacePrincipalCurvatures, &args).is_err());
    assert!(run(K::SurfacePrincipalDirection, &args).is_err());
    let cancelled = surface_nodes::run(
        K::SurfaceClosestDistance,
        &[&torus, &Value::Point([1., 2., 3.])],
        &|| true,
    );
    assert!(cancelled.is_err());
    near(TAU, std::f64::consts::PI * 2., 1e-15);
}

#[test]
fn adapters_are_registered_with_legacy_value_types() {
    for (k, output) in [
        (K::SurfaceFrameAt, DataType::Point),
        (K::SurfaceClosestDistance, DataType::Number),
        (K::SurfaceDomainBounds, DataType::Number),
        (K::SurfacePrincipalDirection, DataType::Point),
    ] {
        assert!(K::all().contains(&k));
        assert!(surface_nodes::KINDS.contains(&k));
        assert_eq!(k.spec().output, output);
    }
}
