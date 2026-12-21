use nodes::{
    engine::Evaluator,
    model::Value,
    persistence,
    surface_curvature::SurfaceJet2,
    surface_kernel::{NurbsSurface, Sample, Surface},
};
use std::{cell::Cell, f64::consts::TAU};

fn jet(a: f64, b: f64, c: f64) -> SurfaceJet2 {
    SurfaceJet2 {
        first: Sample {
            point: [0.; 3],
            du: [1., 0., 0.],
            dv: [0., 1., 0.],
        },
        duu: [0., 0., a],
        duv: [0., 0., b],
        dvv: [0., 0., c],
    }
}

fn close(x: f64, y: f64, tol: f64) {
    assert!((x - y).abs() <= tol, "{x} != {y}, tol {tol}");
}

#[test]
fn inverse_euler_resolves_rotated_quadratics_without_a_direction_grid() {
    for i in 0..=36 {
        let (s, c) = (TAU * i as f64 / 37.).sin_cos();
        for scale in [1e-90, 1., 1e90] {
            // Rotate diag(-2, 5) through a known angle. Independently
            // evaluate the recovered directions in the unrotated form.
            let j = jet(
                scale * (-2. * c * c + 5. * s * s),
                -7. * scale * c * s,
                scale * (5. * c * c - 2. * s * s),
            );
            for (k, count) in [
                (-3., 0),
                (-2., 1),
                (-1., 2),
                (0., 2),
                (4.99, 2),
                (5., 1),
                (6., 0),
            ] {
                let result = j.curvature_directions(k * scale).unwrap();
                assert_eq!(result.len(), count);
                for [x, y, z] in result {
                    close(x.hypot(y), 1., 1e-13);
                    close(z, 0., 1e-13);
                    close(
                        -2. * (c * x + s * y).powi(2) + 5. * (c * y - s * x).powi(2),
                        k,
                        2e-13,
                    );
                }
            }
        }
    }
    assert!(jet(1., 0., 1.).curvature_directions(1.).is_err());
    assert!(jet(1., 0., 1.).curvature_directions(f64::NAN).is_err());
    assert!(jet(1., 0., 1.).curvature_directions(2.).unwrap().is_empty());
}

#[test]
fn extreme_anisotropy_preserves_axes_and_near_asymptotic_solutions() {
    let j = jet(1e150, 0., -1e-180);
    for a in [90., -90., 270., -450.] {
        assert_eq!(j.normal_curvature(a).unwrap(), -1e-180);
    }
    let directions = j.curvature_directions(0.).unwrap();
    assert_eq!(directions.len(), 2);
    for [x, y, _] in directions {
        close(x.abs() / 1e-165, 1., 1e-13);
        assert_eq!(y.abs(), 1.);
    }
    assert_eq!(j.principal_directions().unwrap()[0][0].abs(), 0.);
}

#[test]
fn cylindrical_trace_crosses_a_seam_without_a_chord_and_closes_once() {
    let s = Surface::frustum(10., 10., 60.).unwrap();
    for sign in [-1., 1.] {
        let c = s
            .trace_principal([0.98, 0.25], 0, sign * 200., 0.001, &|| false)
            .unwrap();
        assert!(c.closed);
        assert!(c.geometry.is_none());
        assert_ne!(c.points[0], *c.points.last().unwrap());
        let mut length = 0.;
        for (p, q) in c.points.iter().zip(c.points.iter().cycle().skip(1)) {
            close(p[0].hypot(p[1]), 10., 1e-11);
            close(p[2], 15., 1e-10);
            let r = ((p[0] + q[0]) * 0.5).hypot((p[1] + q[1]) * 0.5);
            assert!(10. - r <= 0.0010000001);
            assert!(sign * (p[0] * q[1] - p[1] * q[0]) > 0.);
            length += (p[0] - q[0]).hypot(p[1] - q[1]);
        }
        close(length, 10. * TAU, 0.01);
    }
    let axial = s
        .trace_principal([0.1, 0.25], 1, -50., 0.01, &|| false)
        .unwrap();
    assert!(!axial.closed);
    close(axial.points.last().unwrap()[2], 0., 1e-10);
}

fn sheared_parabola(origin: f64) -> Surface {
    // S(u,v)=(u,v+u/4,u²), a parabolic extrusion in a skew UV chart.
    let p = (0..3)
        .flat_map(|i| {
            (0..2).map(move |j| {
                let u = 0.5 * i as f64;
                [
                    origin + u,
                    origin + j as f64 + u * 0.25,
                    if i == 2 { 1. } else { 0. },
                ]
            })
        })
        .collect();
    Surface::nurbs(
        NurbsSurface::new(
            3,
            2,
            2,
            1,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
            p,
            vec![1.; 6],
        )
        .unwrap(),
    )
}

#[test]
fn arc_length_and_tangent_transport_are_independent_of_shear_and_translation() {
    let arc = |x: f64| 0.5 * x * (1. + 4. * x * x).sqrt() + 0.25 * (2. * x).asinh();
    for origin in [0., 1e7] {
        let s = sheared_parabola(origin);
        let c = s
            .trace_principal([0.1, 0.5], 1, 0.6, 1e-5, &|| false)
            .unwrap();
        for p in &c.points {
            let x = p[0] - origin;
            close(p[1] - origin, 0.525, 1e-8);
            close(p[2], x * x, 1e-8);
        }
        let end = c.points.last().unwrap()[0] - origin;
        close(arc(end) - arc(0.1), 0.6, 1.5e-5);
    }
}

#[test]
fn singularities_discontinuities_and_cancellation_stop_instead_of_fabricating_a_trace() {
    let s = Surface::sphere(9.).unwrap();
    assert!(
        s.trace_principal([0.4, 0.3], 0, 3., 0.01, &|| false)
            .is_err()
    );
    let c = sheared_parabola(0.);
    let split = c.insert_nurbs_knot(true, 0.3, &|| false).unwrap();
    assert!(
        split
            .trace_principal([0.1, 0.4], 1, 1., 0.01, &|| false)
            .is_err()
    );
    for (i, l, t) in [
        (0, 0., 0.01),
        (2, 1., 0.01),
        (1, f64::NAN, 0.01),
        (1, 3., 0.),
    ] {
        assert!(c.trace_principal([0.25, 0.5], i, l, t, &|| false).is_err());
    }
    let calls = Cell::new(0);
    assert!(
        c.trace_principal([0.1, 0.5], 1, 0.6, 0.001, &|| {
            calls.set(calls.get() + 1);
            calls.get() >= 38
        })
        .is_err()
    );
    assert!(calls.get() >= 38);
}

#[test]
fn torus_example_recomputes_at_elliptic_and_hyperbolic_points() {
    let file = include_bytes!("../examples/curves/21-principal-trace.morph");
    let project = persistence::decode_project(file).unwrap();
    let mut graph = persistence::decode_project(&serde_json::to_vec(&project).unwrap())
        .unwrap()
        .graph;
    let mut eval = Evaluator::default();
    for (v, count) in [(0.5, 2), (0., 0), (0.5, 2)] {
        graph.node_mut(3).unwrap().params.insert("v".into(), v);
        let e = eval.evaluate(&graph, &|| false);
        for id in [1, 2] {
            let tree = e.outputs[&id].as_ref().unwrap();
            let Value::Curve(line) = &tree.branches[&vec![0]][0] else {
                panic!("expected curve")
            };
            assert!(line.closed);
            for p in &line.points {
                close((p[0].hypot(p[1]) - 35.).hypot(p[2]), 8., 1e-10);
            }
        }
        assert_eq!(e.outputs[&3].as_ref().unwrap().item_count(), count);
    }
}
