//! Curve / face crossings on analytic faces are exact (not only display-mesh accurate).
use nodes::curve_geometry::CurveGeometry;
use nodes::kernel_bridge as kb;

fn go() -> bool {
    false
}

fn line(a: [f64; 3], b: [f64; 3]) -> nodes::model::Curve {
    let g = CurveGeometry::nurbs(
        nodes::curve_geometry::NurbsCurve::polyline(vec![a, b], false).unwrap(),
    );
    kb::curve_value(g, &go).unwrap()
}

#[test]
fn line_through_a_sphere_hits_the_exact_surface() {
    let r = 10.;
    let sphere = kb::sphere([0.; 3], r, &go).unwrap();
    let c = line([3., 4., -20.], [3., 4., 20.]);
    let mut hits = kb::curve_brep(&c, &sphere, &go).unwrap();
    hits.sort_by(|a, b| a[2].total_cmp(&b[2]));
    assert_eq!(hits.len(), 2, "{hits:?}");
    let z = (r * r - 25.).sqrt();
    for (p, want) in hits.iter().zip([-z, z]) {
        let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        assert!((len - r).abs() < 1e-8, "radius error {}", len - r);
        assert!((p[2] - want).abs() < 1e-8, "z {} vs {want}", p[2]);
    }
}

#[test]
fn line_through_a_cylinder_hits_wall_and_caps_exactly() {
    let cyl = kb::cylinder([0.; 3], [0., 0., 1.], 10., 20., &go).unwrap();
    // Across the wall at x = +-10 (z = 7), inside the caps.
    let c = line([-20., 0., 7.], [20., 0., 7.]);
    let mut hits = kb::curve_brep(&c, &cyl, &go).unwrap();
    hits.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!((hits[0][0] + 10.).abs() < 1e-8 && (hits[1][0] - 10.).abs() < 1e-8);
    // Along the axis through both caps.
    let c = line([1., 2., -5.], [1., 2., 30.]);
    let mut hits = kb::curve_brep(&c, &cyl, &go).unwrap();
    hits.sort_by(|a, b| a[2].total_cmp(&b[2]));
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits[0][2].abs() < 1e-8 && (hits[1][2] - 20.).abs() < 1e-8);
}

#[test]
fn moving_skew_curves_do_not_create_an_intersection() {
    // The two projections meet in XY, but the true distance in 3D is 30 nm.
    for x in [0., 99_990.] {
        let across_x = line([x - 1., 0., 0.], [x + 1., 0., 0.]);
        let across_y = |z| line([x, -1., z], [x, 1., z]);
        let find = |z| kb::curve_curve(&across_x, &across_y(z), &|| false).unwrap();

        let true_hit = find(0.);
        assert_eq!(true_hit, [[x, 0., 0.]]);
        // Preserve the previously accepted small residual near the origin.
        assert_eq!(find(4e-6).len(), 1);
        let skew = find(3e-5);
        assert!(skew.is_empty(), "false intersection at x={x}: {skew:?}");
    }
}
