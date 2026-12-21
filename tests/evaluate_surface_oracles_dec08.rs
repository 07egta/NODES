//! Independent analytical oracles for the current EvaluateSurface point adapter and
//! SurfaceDirection's separate normal/U/V outputs. This does not introduce GH ports.
use nodes::{
    model::{NodeKind as K, Value},
    surface_kernel::{NurbsSurface, PlaneSurface, Surface, SurfaceValue},
    surface_nodes,
};
use std::{
    f64::consts::{PI, TAU},
    sync::Arc,
};

fn close(actual: [f64; 3], expected: [f64; 3]) {
    for (axis, (a, e)) in actual.into_iter().zip(expected).enumerate() {
        assert!(
            a.is_finite() && (a - e).abs() <= 2e-9 * e.abs().max(1.),
            "coordinate {axis}: {a} != {e}"
        );
    }
}

fn adapter(surface: &Surface, u: f64, v: f64, axis: Option<f64>) -> Result<[f64; 3], String> {
    let shape = Value::Surface(Arc::new(SurfaceValue::new(surface.clone(), &|| false)?));
    let u = Value::Number(u);
    let v = Value::Number(v);
    let direction = Value::Number(axis.unwrap_or(0.));
    let values: Vec<&Value> = if axis.is_some() {
        vec![&shape, &u, &v, &direction]
    } else {
        vec![&shape, &u, &v]
    };
    let output = surface_nodes::run(
        if axis.is_some() {
            K::SurfaceDirection
        } else {
            K::EvaluateSurface
        },
        &values,
        &|| false,
    )?;
    match output.as_slice() {
        [Value::Point(p)] => Ok(*p),
        _ => Err("expected one legacy Point output".into()),
    }
}

#[test]
fn skew_plane_corners_and_reversed_orientation_are_analytical() {
    for v_axis in [[1., 3., 0.], [1., -3., 0.]] {
        let origin = [2., -4., 7.];
        let u_axis = [4., 0., 0.];
        let surface = Surface::from_plane(PlaneSurface::new(origin, u_axis, v_axis).unwrap());
        let normal = if v_axis[1] > 0. {
            [0., 0., 1.]
        } else {
            [0., 0., -1.]
        };
        for (u, v) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.), (0.25, 0.75)] {
            let expected = [
                origin[0] + u_axis[0] * u + v_axis[0] * v,
                origin[1] + u_axis[1] * u + v_axis[1] * v,
                origin[2],
            ];
            close(adapter(&surface, u, v, None).unwrap(), expected);
            close(adapter(&surface, u, v, Some(0.)).unwrap(), normal);
            close(adapter(&surface, u, v, Some(1.)).unwrap(), u_axis);
            close(adapter(&surface, u, v, Some(2.)).unwrap(), v_axis);
        }
    }
}

#[test]
fn cylinder_and_torus_seams_keep_position_and_derivative_orientation() {
    let cylinder = Surface::frustum(3., 3., 8.).unwrap();
    for u in [0., 1.] {
        for v in [0., 0.4, 1.] {
            close(adapter(&cylinder, u, v, None).unwrap(), [3., 0., 8. * v]);
            close(adapter(&cylinder, u, v, Some(0.)).unwrap(), [1., 0., 0.]);
            close(
                adapter(&cylinder, u, v, Some(1.)).unwrap(),
                [0., TAU * 3., 0.],
            );
            close(adapter(&cylinder, u, v, Some(2.)).unwrap(), [0., 0., 8.]);
        }
    }
    let torus = Surface::torus(5., 2.).unwrap();
    for u in [0., 1.] {
        for v in [0., 1.] {
            close(adapter(&torus, u, v, None).unwrap(), [7., 0., 0.]);
            close(adapter(&torus, u, v, Some(0.)).unwrap(), [1., 0., 0.]);
            close(adapter(&torus, u, v, Some(1.)).unwrap(), [0., TAU * 7., 0.]);
            close(adapter(&torus, u, v, Some(2.)).unwrap(), [0., 0., TAU * 2.]);
        }
    }
}

#[test]
fn sphere_equator_and_poles_have_different_tangent_contracts() {
    let sphere = Surface::sphere(4.).unwrap();
    close(adapter(&sphere, 0., 0.5, None).unwrap(), [4., 0., 0.]);
    close(adapter(&sphere, 0., 0.5, Some(0.)).unwrap(), [1., 0., 0.]);
    close(
        adapter(&sphere, 0., 0.5, Some(1.)).unwrap(),
        [0., TAU * 4., 0.],
    );
    close(
        adapter(&sphere, 0., 0.5, Some(2.)).unwrap(),
        [0., 0., PI * 4.],
    );
    for (v, z) in [(0., -4.), (1., 4.)] {
        for u in [0., 0.37, 1.] {
            close(adapter(&sphere, u, v, None).unwrap(), [0., 0., z]);
            close(adapter(&sphere, u, v, Some(0.)).unwrap(), [0., 0., z / 4.]);
            close(adapter(&sphere, u, v, Some(1.)).unwrap(), [0., 0., 0.]);
            assert!(sphere.evaluate(u, v).unwrap().normal().is_err());
            assert!(sphere.normal(u, v).is_ok());
        }
    }
}

#[test]
fn native_nonunit_knots_still_use_normalized_adapter_uv() {
    // Degree-1 planar patch, asymmetric native domains: U [2,6], V [-5,1].
    let patch = NurbsSurface::new(
        2,
        2,
        1,
        1,
        vec![2., 2., 6., 6.],
        vec![-5., -5., 1., 1.],
        vec![[1., 2., 3.], [1., 10., 3.], [13., 2., 3.], [13., 10., 3.]],
        vec![1.; 4],
    )
    .unwrap();
    assert_eq!(patch.native_domain(), [[2., 6.], [-5., 1.]]);
    let surface = Surface::nurbs(patch);
    for (u, v) in [(0., 0.), (1., 1.), (0.25, 0.75), (0.5, 0.5)] {
        close(
            adapter(&surface, u, v, None).unwrap(),
            [1. + 12. * u, 2. + 8. * v, 3.],
        );
        close(adapter(&surface, u, v, Some(0.)).unwrap(), [0., 0., 1.]);
        close(adapter(&surface, u, v, Some(1.)).unwrap(), [12., 0., 0.]);
        close(adapter(&surface, u, v, Some(2.)).unwrap(), [0., 8., 0.]);
    }
}

#[test]
fn invalid_uv_and_nonfinite_coordinates_are_rejected_without_clamping() {
    let plane = Surface::plane(4., 6.).unwrap();
    for (u, v) in [
        (-0.01, 0.5),
        (1.01, 0.5),
        (0.5, -0.01),
        (0.5, 1.01),
        (f64::NAN, 0.5),
        (0.5, f64::INFINITY),
    ] {
        assert!(adapter(&plane, u, v, None).is_err(), "{u:?}, {v:?}");
        for axis in [0., 1., 2.] {
            assert!(adapter(&plane, u, v, Some(axis)).is_err(), "{u:?}, {v:?}");
        }
    }
    // A zero-area bilinear chart can return a point but has no unique normal.
    // The graph cannot carry it: a surface value needs a display mesh, and every
    // preview triangle of this chart has zero area, so the adapter refuses it at
    // construction. The point and derivatives the nodes would return come from the
    // surface evaluation itself, checked directly.
    let collapsed = Surface::nurbs(
        NurbsSurface::bilinear([0., 0., 0.], [0., 0., 0.], [1., 0., 0.], [1., 0., 0.]).unwrap(),
    );
    for axis in [None, Some(0.), Some(1.), Some(2.)] {
        assert!(adapter(&collapsed, 0.5, 0.5, axis).is_err());
    }
    let sample = collapsed.evaluate(0.5, 0.5).unwrap();
    close(sample.point, [0.5, 0., 0.]);
    assert!(collapsed.normal(0.5, 0.5).is_err());
    close(sample.du, [1., 0., 0.]);
    close(sample.dv, [0., 0., 0.]);
}

#[test]
fn adapter_cancellation_is_not_a_successful_sample() {
    let surface = Surface::plane(4., 6.).unwrap();
    let shape = Value::Surface(Arc::new(SurfaceValue::new(surface, &|| false).unwrap()));
    let u = Value::Number(0.5);
    let v = Value::Number(0.5);
    for kind in [K::EvaluateSurface, K::SurfaceDirection] {
        let axis = Value::Number(0.);
        let args: Vec<&Value> = if kind == K::EvaluateSurface {
            vec![&shape, &u, &v]
        } else {
            vec![&shape, &u, &v, &axis]
        };
        assert!(surface_nodes::run(kind, &args, &|| true).is_err());
    }
}
