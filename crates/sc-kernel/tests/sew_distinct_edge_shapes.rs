use solidcraft_geom::Vec3;
use solidcraft_kernel::{EdgeSpec, FaceSpec, SurfSpec, measure, sew, sew_touching};

fn lens() -> Vec<FaceSpec> {
    let chain = |a: &[(f64, f64)], z: f64| EdgeSpec::Chain { degree: 4, ctrl: a.iter().map(|&(x, y)| Vec3::new(x, y, z)).collect() };
    let a = [(0., 0.), (2.5, 2.), (5., 8. / 3.), (7.5, 2.), (10., 0.)];
    let b = [(0., 0.), (4.5, 2.5), (5., 8. / 3. - 1.), (5.5, 2.5), (10., 0.)];
    let (a0, a1, b0, b1) = (chain(&a, 0.), chain(&a, 3.), chain(&b, 0.), chain(&b, 3.));
    let flat = |edges| FaceSpec { loops: vec![edges], surface: SurfSpec::Plane, probe: None };
    let wall = |bot: EdgeSpec, top: EdgeSpec, w_y, normal: Vec3| {
        let ends = |e: &EdgeSpec| if let EdgeSpec::Chain { ctrl, .. } = e { (ctrl[0], ctrl[ctrl.len() - 1]) } else { unreachable!() };
        let (p0, p1) = ends(&bot);
        let (q0, q1) = ends(&top);
        let l1 = EdgeSpec::Line { a: p1, b: q1 };
        let l2 = EdgeSpec::Line { a: q0, b: p0 };
        FaceSpec {
            loops: vec![vec![bot.clone(), l1, top.reversed(), l2]],
            surface: SurfSpec::Ruled { a: bot, b: top },
            probe: Some((Vec3::new(5., w_y, 1.5), normal)),
        }
    };
    vec![
        flat(vec![a0.clone(), b0.reversed()]),
        flat(vec![b1.clone(), a1.reversed()]),
        wall(a0.reversed(), a1.reversed(), 2., Vec3::Y),
        wall(b0, b1, 1.875, -Vec3::Y),
    ]
}
#[test]
fn sewing_does_not_alias_distinct_quartics_that_share_endpoints_and_mean() {
    // The nonintersecting arcs meet only at the ends. With p=t(1-t),
    // y_upper(x_lower(t)) - y_lower(t) = p*(4.4 - 20.72*p + 20.48*p*p) > 0.
    // Integrating against x_lower'(t)=18-48*p gives a section of 40/21 mm².
    for build in [sew, sew_touching] {
        let solid = build(&lens()).unwrap();
        assert_eq!(solid.face_count(), 4);
        assert!(solid.validity().is_empty(), "{:?}", solid.validity());
        let volume = measure(&solid).unwrap().volume;
        assert!((volume - 40.0 / 7.0).abs() < 0.01, "{volume}");
    }
}
