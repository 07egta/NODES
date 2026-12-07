use nodes::data_tree::MatchMode;
use nodes::model::{DataType, NodeKind as K, Tree, Value};
use nodes::standard_outputs::{ports, solve};
use nodes::surface_kernel::{NurbsSurface, PlaneSurface, Surface, SurfaceValue};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

fn surface(geometry: Surface) -> Tree {
    Tree::single(Value::Surface(Arc::new(
        SurfaceValue::new(geometry, &|| false).unwrap(),
    )))
}

fn n(value: f64) -> Tree {
    Tree::single(Value::Number(value))
}

fn evaluate(s: &Tree, u: f64, v: f64) -> [[f64; 3]; 4] {
    let out = solve(
        K::EvaluateSurface,
        &[s.clone(), n(u), n(v)],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(out.len(), 4);
    std::array::from_fn(|i| {
        assert_eq!(out[i].1.item_count(), 1);
        let Value::Point(p) = &out[i].1.branches[&vec![0]][0] else {
            panic!("expected Point lane");
        };
        *p
    })
}

fn close(actual: [[f64; 3]; 4], expected: [[f64; 3]; 4]) {
    for (a, e) in actual
        .into_iter()
        .flatten()
        .zip(expected.into_iter().flatten())
    {
        assert!((a - e).abs() < 1e-10, "{a} != {e}");
    }
}

#[test]
fn plane_schema_endpoints_and_reversed_orientation() {
    let schema = ports(K::EvaluateSurface);
    assert_eq!(
        schema
            .iter()
            .map(|port| (port.id, port.label, port.kind))
            .collect::<Vec<_>>(),
        vec![
            (4, "Point", DataType::Point),
            (5, "Normal", DataType::Point),
            (6, "U direction", DataType::Point),
            (7, "V direction", DataType::Point),
        ]
    );
    let s = surface(Surface::from_plane(
        PlaneSurface::new([1., 2., 3.], [4., 0., 0.], [1., 2., 0.]).unwrap(),
    ));
    let reversed = surface(Surface::from_plane(
        PlaneSurface::new([5., 2., 3.], [-4., 0., 0.], [1., 2., 0.]).unwrap(),
    ));
    close(
        evaluate(&s, 0.25, 0.5),
        [[2.5, 3., 3.], [0., 0., 1.], [4., 0., 0.], [1., 2., 0.]],
    );
    close(
        evaluate(&reversed, 0.75, 0.5),
        [[2.5, 3., 3.], [0., 0., -1.], [-4., 0., 0.], [1., 2., 0.]],
    );
    assert_eq!(evaluate(&s, 0., 0.)[0], [1., 2., 3.]);
    assert_eq!(evaluate(&s, 1., 1.)[0], [6., 4., 3.]);
}

#[test]
fn cylinder_and_torus_seams_have_analytic_lanes() {
    let cylinder = surface(Surface::frustum(2., 2., 5.).unwrap());
    let expected = [
        [2., 0., 1.25],
        [1., 0., 0.],
        [0., 2. * TAU, 0.],
        [0., 0., 5.],
    ];
    for u in [0., 1.] {
        close(evaluate(&cylinder, u, 0.25), expected);
    }
    close(
        evaluate(&cylinder, 0.25, 0.5),
        [
            [0., 2., 2.5],
            [0., 1., 0.],
            [-2. * TAU, 0., 0.],
            [0., 0., 5.],
        ],
    );
    let torus = surface(Surface::torus(5., 2.).unwrap());
    for u in [0., 1.] {
        for v in [0., 1.] {
            close(
                evaluate(&torus, u, v),
                [
                    [7., 0., 0.],
                    [1., 0., 0.],
                    [0., 7. * TAU, 0.],
                    [0., 0., 2. * TAU],
                ],
            );
        }
    }
}

#[test]
fn sphere_equator_and_poles_preserve_defined_normal_and_derivatives() {
    let sphere = surface(Surface::sphere(3.).unwrap());
    close(
        evaluate(&sphere, 0., 0.5),
        [
            [3., 0., 0.],
            [1., 0., 0.],
            [0., 3. * TAU, 0.],
            [0., 0., 3. * PI],
        ],
    );
    // A zero raw U derivative is not a valid unit direction or frame.
    for (v, sign) in [(0., -1.), (1., 1.)] {
        for u in [0., 1.] {
            close(
                evaluate(&sphere, u, v),
                [
                    [0., 0., sign * 3.],
                    [0., 0., sign],
                    [0., 0., 0.],
                    [-sign * 3. * PI, 0., 0.],
                ],
            );
        }
        close(
            evaluate(&sphere, 0.25, v),
            [
                [0., 0., sign * 3.],
                [0., 0., sign],
                [0., 0., 0.],
                [0., -sign * 3. * PI, 0.],
            ],
        );
    }
}

#[test]
fn invalid_uv_and_non_analytic_singularity_are_rejected() {
    let s = surface(Surface::frustum(2., 2., 5.).unwrap());
    for bad in [-0.01, 1.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for (u, v) in [(bad, 0.5), (0.5, bad)] {
            assert!(
                solve(
                    K::EvaluateSurface,
                    &[s.clone(), n(u), n(v)],
                    MatchMode::Longest,
                    None,
                    &|| false,
                )
                .is_err()
            );
        }
    }
    // S(u,v) = (u, (u-5/16)*v, 0). At u=5/16, V collapses.
    // The 24-by-24 preview does not sample the singular line.
    let folded = surface(Surface::nurbs(
        NurbsSurface::bilinear(
            [0., 0., 0.],
            [0., -0.3125, 0.],
            [1., 0., 0.],
            [1., 0.6875, 0.],
        )
        .unwrap(),
    ));
    assert!(
        solve(
            K::EvaluateSurface,
            &[folded, n(0.3125), n(0.5)],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .is_err()
    );
}

#[test]
fn sparse_and_empty_branches_align_available_lanes() {
    let s = surface(Surface::plane(8., 4.).unwrap());
    let item = s.branches[&vec![0]][0].clone();
    let surfaces = Tree {
        branches: [(vec![2, 7], vec![item.clone(), item]), (vec![9], vec![])].into(),
    };
    let us = Tree {
        branches: [
            (vec![2, 7], vec![Value::Number(0.), Value::Number(1.)]),
            (vec![9], vec![]),
        ]
        .into(),
    };
    let vs = Tree {
        branches: [
            (vec![2, 7], vec![Value::Number(0.5), Value::Number(1.)]),
            (vec![9], vec![]),
        ]
        .into(),
    };
    let out = solve(
        K::EvaluateSurface,
        &[surfaces, us, vs],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(out.len(), 4);
    for ((_, lane), expected) in out.iter().zip([
        [[-4., 0., 0.], [4., 2., 0.]],
        [[0., 0., 1.]; 2],
        [[8., 0., 0.]; 2],
        [[0., 4., 0.]; 2],
    ]) {
        assert_eq!(lane.branches[&vec![2, 7]], expected.map(Value::Point));
        assert!(lane.branches[&vec![9]].is_empty());
        assert_eq!(lane.branches.len(), 2);
    }
}
