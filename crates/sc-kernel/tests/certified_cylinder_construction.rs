use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
use solidcraft_kernel::{
    Body, BoolOp, boolean, cylinder, decode_native_body, encode_native_body, extrude, measure_mass,
    nodes_topology::topology_closed, step_export, step_import,
};

fn prior(base: Vec3, axis: Vec3, radius: f64, h: f64) -> Body {
    let region = Region2 {
        outer: Loop2::circle_from(Vec2::ZERO, radius, 0.6131),
        holes: vec![],
    };
    extrude(&Plane::from_normal(base, axis).unwrap(), &[region], 0., h)
        .unwrap()
        .pop()
        .unwrap()
}
fn reopen(body: &Body) -> Body {
    decode_native_body(&encode_native_body(body).unwrap()).unwrap()
}

#[test]
fn cylinder_exact_caps_preserve_extrusion_provenance_and_reopen() {
    for (base, h) in [
        (Vec3::ZERO, 10.),
        (Vec3::ZERO, 0.7),
        (Vec3::new(13., 16., 2.125), 13.125),
        (Vec3::new(99993., -100000., 4.), 10.),
    ] {
        let old = prior(base, Vec3::Z, 5., h);
        let current = cylinder(base, Vec3::Z, 5., h).unwrap();
        assert!(topology_closed(&current).unwrap());
        assert_eq!(old.face_sources(), current.face_sources());
        let history = current.history().unwrap();
        assert_eq!(old.history(), Some(history));
        history.check(&current, &[]).unwrap();
        let volume = 25. * std::f64::consts::PI * h;
        let measured = measure_mass(&current).unwrap().volume;
        assert!((measured - volume).abs() < 1e-7);
        let baseline = measure_mass(&old).unwrap().volume;
        if base == Vec3::ZERO && h == 10. {
            assert!(
                (baseline - volume).abs() > 0.08,
                "baseline must expose the rough result"
            );
        }
        eprintln!(
            "raw axial cylinder {base:?} H={h}: old {baseline:.12}, exact {measured:.12}, oracle {volume:.12}"
        );

        let opened = reopen(&current);
        assert_eq!(
            current.inspection_topology().unwrap(),
            opened.inspection_topology().unwrap()
        );
        assert_eq!(current.face_sources(), opened.face_sources());
        assert_eq!(current.history(), opened.history());
        assert_eq!(
            measured.to_bits(),
            measure_mass(&opened).unwrap().volume.to_bits()
        );
        let step = step_export(&[&opened], "NODES").unwrap();
        let imported = step_import(&step).unwrap();
        assert_eq!(imported.bodies.len(), 1);
        assert!(topology_closed(&imported.bodies[0].body).unwrap());
    }
}

#[test]
fn exact_and_existing_cylinder_seams_produce_the_same_through_cut_roles() {
    let old = reopen(&prior(Vec3::ZERO, Vec3::Z, 5., 10.));
    let new = reopen(&cylinder(Vec3::ZERO, Vec3::Z, 5., 10.).unwrap());
    let tool = cylinder(Vec3::new(3., 3., -1.), Vec3::Z, 1., 12.).unwrap();
    let outcomes = [&old, &new].map(|target| {
        let cut = boolean(target, &tool, BoolOp::Cut).unwrap().unwrap();
        let history = cut.history().unwrap();
        history.check(&cut, &[target, &tool]).unwrap();
        assert!(topology_closed(&cut).unwrap());
        (
            cut.face_count(),
            cut.vertex_count(),
            measure_mass(&cut).unwrap().volume,
        )
    });
    assert_eq!(outcomes[0].0, outcomes[1].0);
    assert_eq!(outcomes[0].1, outcomes[1].1);
    assert!((outcomes[0].2 - outcomes[1].2).abs() < 1e-6);
}

#[test]
fn signed_and_non_axial_cylinders_keep_the_existing_constructor() {
    for (axis, h) in [(Vec3::X, 10.), (Vec3::Z, -10.)] {
        let old = prior(Vec3::ZERO, axis, 5., h);
        let current = cylinder(Vec3::ZERO, axis, 5., h).unwrap();
        assert_eq!(
            current.inspection_topology().unwrap(),
            old.inspection_topology().unwrap()
        );
        assert_eq!(current.face_sources(), old.face_sources());
        assert_eq!(current.history(), old.history());
    }
}
