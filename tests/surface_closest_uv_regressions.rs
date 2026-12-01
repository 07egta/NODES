use nodes::gh_curve_surface;
use nodes::model::{NodeKind, Value};
use nodes::surface_kernel::{NurbsSurface, PlaneSurface, Surface, SurfaceValue};
use std::sync::Arc;

fn query(surface: &Surface, point: [f64; 3], stop: &dyn Fn() -> bool) -> Result<[f64; 2], String> {
    let value = Value::Surface(Arc::new(SurfaceValue::new(surface.clone(), &|| false)?));
    let vals = gh_curve_surface::run_item(
        NodeKind::SurfaceClosestUv,
        &[&value, &Value::Point(point)],
        stop,
    )?;
    Ok([vals[0].number()?, vals[1].number()?])
}

fn near(actual: [f64; 3], expected: [f64; 3], eps: f64) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() <= eps),
        "{actual:?} != {expected:?} (tol {eps})"
    );
}

fn plane(spans: [f64; 3]) -> Surface {
    let [lo, knot, hi] = spans;
    Surface::nurbs(
        NurbsSurface::new(
            3,
            2,
            1,
            1,
            vec![lo, lo, knot, hi, hi],
            vec![-8., -8., 12., 12.],
            vec![
                [0., 0., 0.],
                [0., 10., 0.],
                [100., 0., 0.],
                [100., 10., 0.],
                [101., 0., 0.],
                [101., 10., 0.],
            ],
            vec![1.; 6],
        )
        .unwrap(),
    )
}

#[test]
fn uv_node_finds_narrow_knot_cell_in_normalized_coordinates() {
    for domain in [[0., 1e-12, 1.], [40., 40.000_001, 1040.]] {
        let surface = plane(domain);
        let uv = query(&surface, [25., 7.1, 5.], &|| false).unwrap();
        let expected_u = (domain[1] - domain[0]) / (domain[2] - domain[0]) / 4.;
        assert!((uv[0] - expected_u).abs() <= expected_u * 1e-7, "{uv:?}");
        assert!((uv[1] - 0.71).abs() < 1e-9, "{uv:?}");
        near(
            surface.evaluate(uv[0], uv[1]).unwrap().point,
            [25., 7.1, 0.],
            1e-5,
        );
    }
}

#[test]
fn both_projection_modes_find_each_bounded_edge_corner_and_exact_knot() {
    let surface = plane([0., 1e-12, 1.]);
    for (xy, expected) in [
        ([-5., 7.1], [0., 7.1]),
        ([200., 7.1], [101., 7.1]),
        ([28., -5.], [28., 0.]),
        ([28., 20.], [28., 10.]),
        ([-5., -5.], [0., 0.]),
        ([-5., 20.], [0., 10.]),
        ([200., -5.], [101., 0.]),
        ([200., 20.], [101., 10.]),
        ([100., 7.1], [100., 7.1]),
    ] {
        let target = [xy[0], xy[1], 5.];
        let expected_xyz = [expected[0], expected[1], 0.];
        let uv = query(&surface, target, &|| false).unwrap();
        near(
            surface.evaluate(uv[0], uv[1]).unwrap().point,
            expected_xyz,
            1e-8,
        );
        near(
            surface
                .closest_point_cancellable(target, &|| false)
                .unwrap(),
            expected_xyz,
            1e-8,
        );
    }
}

#[test]
fn uv_node_uses_the_same_candidate_as_xyz_for_a_nonlinear_rational_surface() {
    let radius = 5.;
    let surface = Surface::nurbs(NurbsSurface::vase(radius, radius, radius, 7.).unwrap());
    let (s, c) = 0.37_f64.sin_cos();
    let target = [6. * c, 6. * s, 2.4];
    let expected = [radius * c, radius * s, 2.4];
    let uv = query(&surface, target, &|| false).unwrap();
    let evaluated = surface.evaluate(uv[0], uv[1]).unwrap().point;
    near(evaluated, expected, 1e-6);
    near(
        evaluated,
        surface
            .closest_point_cancellable(target, &|| false)
            .unwrap(),
        1e-12,
    );
}

#[test]
fn uv_node_keeps_analytic_primitive_fallback_and_cancellation() {
    let flat = Surface::from_plane(PlaneSurface::new([0.; 3], [8., 0., 0.], [0., 5., 0.]).unwrap());
    let uv = query(&flat, [3., 2., 1.], &|| false).unwrap();
    near(
        flat.evaluate(uv[0], uv[1]).unwrap().point,
        [3., 2., 0.],
        1e-6,
    );
    assert!(query(&plane([0., 1e-12, 1.]), [25., 7.1, 5.], &|| true).is_err());
}
