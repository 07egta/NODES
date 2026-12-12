// Run the kernel's cylinder checks through the root package's default CI.
// The existing Check workflow runs cargo test --all-targets at the workspace root
// without --workspace, so member-package tests otherwise do not run here.
include!("../crates/sc-kernel/tests/certified_cylinder_construction.rs");

#[test]
fn reflected_axial_carriers_keep_outward_winding_and_history() {
    use solidcraft_geom::brep::Curve;
    use solidcraft_kernel::transform_matrix;

    let base = Vec3::new(3., -2., 1.);
    let old = prior(base, Vec3::Z, 2.5, 7.);
    let new = cylinder(base, Vec3::Z, 2.5, 7.).unwrap();
    let matrix = [
        [0., 0., 1., 0.],
        [0., 1., 0., 0.],
        [1., 0., 0., 0.],
        [11., 13., 17., 1.],
    ];
    let center = Vec3::new(15.5, 11., 20.);
    let expected = 43.75 * std::f64::consts::PI;
    let mut face_sources = Vec::new();

    for (input, is_new) in [(&old, false), (&new, true)] {
        let inspected = input.inspection_topology().unwrap();
        let cap_arcs = inspected.0.shells[0]
            .edges
            .iter()
            .filter_map(|edge| match &edge.curve {
                Curve::RationalSpline { homogeneous, .. } => Some(homogeneous.len()),
                _ => None,
            })
            .collect::<Vec<_>>();
        if is_new {
            assert_eq!(
                cap_arcs,
                vec![5; 4],
                "the tested cylinder must use the new carrier"
            );
        } else {
            assert_ne!(
                cap_arcs,
                vec![5; 4],
                "the old constructor must be a different carrier"
            );
        }

        let placed = transform_matrix(input, matrix).unwrap();
        assert_eq!(placed.face_count(), 4);
        assert!(topology_closed(&placed).unwrap());
        placed.history().unwrap().check(&placed, &[input]).unwrap();
        face_sources.push(placed.face_sources().unwrap().to_vec());

        let opened = reopen(&placed);
        assert_eq!(opened.face_sources(), placed.face_sources());
        assert_eq!(opened.history(), placed.history());
        assert_eq!(
            opened.inspection_topology().unwrap(),
            placed.inspection_topology().unwrap()
        );
        for body in [&placed, &opened] {
            let mesh = body.tessellate(0.005).unwrap();
            assert!(!mesh.triangles.is_empty());
            let signed: f64 = mesh
                .triangles
                .iter()
                .map(|t| {
                    let [a, b, c] = t.map(|index| mesh.positions[index as usize] - center);
                    a.dot(b.cross(c)) / 6.
                })
                .sum();
            assert!(signed > 0., "outward winding: {signed}");
            assert!(
                (signed - expected).abs() < expected * 0.01,
                "{signed} vs {expected}"
            );
        }
    }
    assert_eq!(face_sources[0], face_sources[1]);
}
