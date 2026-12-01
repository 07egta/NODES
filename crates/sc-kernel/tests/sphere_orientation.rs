use solidcraft_geom::Vec3;
use solidcraft_kernel::{boolean_checked, measure_mass, sphere};

#[test]
fn canonical_spheres_keep_outward_native_topology_and_preview_winding() {
    let cases = [
        (Vec3::ZERO, 20.0),
        (Vec3::new(320.0, -180.0, 93.0), 0.02),
        (Vec3::new(123.0, 45.0, -234.0), 71_377.850_171_906_19),
    ];
    for (center, radius) in cases {
        let body = sphere(center, radius).unwrap();
        assert_eq!(body.face_count(), 6);
        assert_eq!(body.shell_count(), 1);
        assert!(boolean_checked::has_closed_native_shells(&body));
        assert!(body.history().is_some());
        let mesh = body.tessellate(radius * 0.003).unwrap();
        let mut used = [false; 6];
        let mut volume = 0.0;
        for (idx, triangle) in mesh.triangles.iter().enumerate() {
            let [a, b, c] = triangle.map(|i| mesh.positions[i as usize] - center);
            for p in [a, b, c] {
                assert!((p.len() - radius).abs() <= radius * 1.0e-9);
            }
            let signed = a.dot(b.cross(c));
            assert!(signed >= -radius.powi(3) * 1.0e-12);
            volume += signed / 6.0;
            used[mesh.tri_face[idx] as usize] = true;
        }
        assert!(used.into_iter().all(|seen| seen));
        let analytic = 4.0 / 3.0 * std::f64::consts::PI * radius.powi(3);
        assert!((volume / analytic - 1.0).abs() < 0.02);
        assert!((measure_mass(&body).unwrap().volume / analytic - 1.0).abs() < 0.005);
    }
}
