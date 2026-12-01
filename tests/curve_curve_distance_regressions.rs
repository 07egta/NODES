use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::kernel_bridge as kb;
use nodes::model::Curve;

fn line(a: [f64; 3], b: [f64; 3]) -> Curve {
    let geometry = CurveGeometry::nurbs(NurbsCurve::polyline(vec![a, b], false).unwrap());
    kb::curve_value(geometry, &|| false).unwrap()
}

#[test]
fn moving_skew_curves_does_not_create_an_intersection() {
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
