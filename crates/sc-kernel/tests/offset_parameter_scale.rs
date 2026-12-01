//! The same exact NURBS surface with a different UV unit has the same fold radius.
use solidcraft_geom::{Vec3, bspline::NurbsSurface, tspline::TSpline};
use solidcraft_kernel::{Body, KernelError, offset_surface, tspline_sheet};

fn parabola_sheet(u_span: f64) -> Body {
    // Cubic degree elevation of z=x², x∈[-1,1], extruded 1 mm in Y.
    let mut pts = Vec::new();
    for y in [0.0, 1.0] {
        for (x, z) in [(-1.0, 1.0), (-1.0 / 3.0, -1.0 / 3.0), (1.0 / 3.0, -1.0 / 3.0), (1.0, 1.0)] {
            pts.push(Vec3::new(x, y, z));
        }
    }
    let u = vec![0.0, 0.0, 0.0, 0.0, u_span, u_span, u_span, u_span];
    let v = vec![0.0, 0.0, 1.0, 1.0];
    let surface = NurbsSurface::new([3, 1], [u, v], &pts, &[1.0; 8]).unwrap();
    tspline_sheet(&TSpline::from_nurbs(&surface).unwrap()).unwrap()
}

#[test]
fn a_slow_u_parameter_does_not_hide_a_real_fold() {
    for span in [1.0, 1e10] {
        let b = parabola_sheet(span);
        assert!(b.is_surface() && b.face_count() == 1);
        // At x=0 the concave curvature is 2/mm, so +0.6 goes past its 0.5 mm centre.
        match offset_surface(&b, &[0], 0.6, 0.01) {
            Err(KernelError::Invalid(reason)) if reason.contains("0.5000 mm") && reason.contains("fold") => {}
            Ok(_) => panic!("accepted a folded surface with U span {span:e}"),
            Err(other) => panic!("wrong failure with U span {span:e}: {other}"),
        }
    }
}

#[test]
fn an_offset_on_the_clear_side_or_within_the_radius_still_succeeds() {
    for span in [1.0, 1e10] {
        let b = parabola_sheet(span);
        for d in [0.2, -0.6] {
            let out = offset_surface(&b, &[0], d, 0.01).unwrap();
            assert!(out.is_surface() && out.face_count() == 1);
        }
    }
}
