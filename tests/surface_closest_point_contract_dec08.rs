//! Surface Closest Point (GH1 P, uvP, D) node-local contract.
//!
//! Public signature: https://grasshopperdocs.com/components/grasshoppersurface/surfaceClosestPoint.html
//! Surface projection and projection onto a trimmed B-rep face are distinct.
//! This suite intentionally records
//! rejection of a B-rep with a hole, not support for a trimmed-face projection.
//! NODES SurfaceValue currently stores an untrimmed mathematical surface;
//! its UV is normalized, and the existing non-plane analytic UV fallback
//! is numerical. GH native domains and exact tie selection are not certified.
//! All geometric expected values below are independent of the search kernel.
//! The grouped API is staged in #1119, not yet routed through the main graph.
//! GH1 lists Point then Surface; the existing NODES adapter uses Surface then
//! Point. This tests the NODES order, not GH import or port routing parity.
use nodes::data_tree::MatchMode;
use nodes::model::{Curve, DataType, NodeKind as K, Tree, Value};
use nodes::multi_port::OutputPort;
use nodes::standard_outputs::solve;
use nodes::surface_kernel::{NurbsSurface, PlaneSurface, Surface, SurfaceValue};
use std::sync::Arc;

const ALIASES: [K; 2] = [K::SurfaceClosestPoint, K::SurfaceClosestUv];
const NUMERICAL_TOL: f64 = 2e-6;

fn surface_tree(surface: Surface) -> Tree {
    Tree::single(Value::Surface(Arc::new(
        SurfaceValue::new(surface, &|| false).unwrap(),
    )))
}

fn point_tree(p: [f64; 3]) -> Tree {
    Tree::single(Value::Point(p))
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} (tolerance {tolerance})"
    );
}

fn point_close(actual: [f64; 3], expected: [f64; 3], tolerance: f64) {
    for (a, e) in actual.into_iter().zip(expected) {
        close(a, e, tolerance);
    }
}

fn length(p: [f64; 3]) -> f64 {
    p[0].hypot(p[1]).hypot(p[2])
}

fn outputs(kind: K, surface: &Tree, points: &Tree) -> Vec<(OutputPort, Tree)> {
    let out = solve(
        kind,
        &[surface.clone(), points.clone()],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(
        out.iter()
            .map(|(port, _)| (port.id, port.label, port.kind))
            .collect::<Vec<_>>(),
        vec![
            (4, "Point", DataType::Point),
            (5, "UV Point", DataType::Point),
            (6, "Distance", DataType::Number),
        ]
    );
    out
}

fn item(out: &[(OutputPort, Tree)], path: &[u32], index: usize) -> ([f64; 3], [f64; 3], f64) {
    let Value::Point(p) = &out[0].1.branches.get(path).unwrap()[index] else {
        panic!("Point output must contain points");
    };
    let Value::Point(uv) = &out[1].1.branches.get(path).unwrap()[index] else {
        panic!("UV output must contain points");
    };
    let d = out[2].1.branches.get(path).unwrap()[index]
        .number()
        .unwrap();
    assert!(p.iter().all(|x| x.is_finite()));
    assert!((0. ..=1.).contains(&uv[0]));
    assert!((0. ..=1.).contains(&uv[1]));
    assert_eq!(uv[2], 0.);
    assert!(d.is_finite() && d >= 0.);
    (*p, *uv, d)
}

fn check_locus(surface: &Surface, query: [f64; 3], p: [f64; 3], uv: [f64; 3], distance: f64) {
    // A consistency check only; the independent geometric oracles are below.
    point_close(surface.evaluate(uv[0], uv[1]).unwrap().point, p, 1e-10);
    close(
        length(std::array::from_fn(|i| query[i] - p[i])),
        distance,
        1e-10,
    );
}

#[test]
fn bounded_plane_edges_corners_and_on_surface() {
    // Rectangle [-4,4] x [-2,2], z=0. The constrained minimum clamps each
    // Cartesian coordinate independently.
    let surface = Surface::plane(8., 4.).unwrap();
    let input = surface_tree(surface.clone());
    let cases = [
        ([6., 1., 3.], [4., 1., 0.], [1., 0.75, 0.], 13_f64.sqrt()),
        ([-6., -5., 4.], [-4., -2., 0.], [0., 0., 0.], 29_f64.sqrt()),
        ([2., 1., 0.], [2., 1., 0.], [0.75, 0.75, 0.], 0.),
    ];
    for kind in ALIASES {
        for (query, expected, expected_uv, expected_d) in cases {
            let out = outputs(kind, &input, &point_tree(query));
            let (p, uv, d) = item(&out, &[0], 0);
            point_close(p, expected, 1e-12);
            point_close(uv, expected_uv, 1e-12);
            close(d, expected_d, 1e-12);
            check_locus(&surface, query, p, uv, d);
        }
    }
}

#[test]
fn native_knots_still_use_the_documented_normalized_uv() {
    // The degree-one rectangle is x=8u, y=4v, z=0 on normalized UV.
    // Its original knot ranges [10,20] and [-3,5] are deliberately nonunit.
    let nurbs = NurbsSurface::new(
        2,
        2,
        1,
        1,
        vec![10., 10., 20., 20.],
        vec![-3., -3., 5., 5.],
        vec![[0., 0., 0.], [0., 4., 0.], [8., 0., 0.], [8., 4., 0.]],
        vec![1.; 4],
    )
    .unwrap();
    let surface = Surface::nurbs(nurbs);
    let input = surface_tree(surface.clone());
    let query = [2., 3., 5.];
    for kind in ALIASES {
        let out = outputs(kind, &input, &point_tree(query));
        let (p, uv, d) = item(&out, &[0], 0);
        point_close(p, [2., 3., 0.], NUMERICAL_TOL);
        point_close(uv, [0.25, 0.75, 0.], NUMERICAL_TOL);
        close(d, 5., NUMERICAL_TOL);
        check_locus(&surface, query, p, uv, d);
    }
}

#[test]
fn periodic_cylinder_seam_and_axial_boundary() {
    let surface = Surface::frustum(2., 2., 4.).unwrap();
    let input = surface_tree(surface.clone());
    // An off-grid angle just below the seam must wrap to the same locus.
    let query = [4., -0.001, 2.];
    let rho = 4_f64.hypot(0.001);
    let expected = [8. / rho, -0.002 / rho, 2.];
    let expected_u = (-0.001_f64).atan2(4.) / std::f64::consts::TAU + 1.;
    for kind in ALIASES {
        let out = outputs(kind, &input, &point_tree(query));
        let (p, uv, d) = item(&out, &[0], 0);
        point_close(p, expected, NUMERICAL_TOL);
        close(uv[0], expected_u, NUMERICAL_TOL);
        close(uv[1], 0.5, NUMERICAL_TOL);
        close(d, rho - 2., NUMERICAL_TOL);
        check_locus(&surface, query, p, uv, d);

        let query = [5., 0., 7.];
        let out = outputs(kind, &input, &point_tree(query));
        let (p, uv, d) = item(&out, &[0], 0);
        point_close(p, [2., 0., 4.], NUMERICAL_TOL);
        assert!(uv[0].min(1. - uv[0]) <= NUMERICAL_TOL);
        close(uv[1], 1., NUMERICAL_TOL);
        close(d, 18_f64.sqrt(), NUMERICAL_TOL);
        check_locus(&surface, query, p, uv, d);
    }
}

#[test]
fn torus_two_periodic_axes_and_sphere_nonunique_minimum() {
    let torus = Surface::torus(10., 2.).unwrap();
    let input = surface_tree(torus.clone());
    let sphere = Surface::sphere(2.).unwrap();
    let sphere_input = surface_tree(sphere.clone());
    for kind in ALIASES {
        let query = [15., 0., 0.];
        let out = outputs(kind, &input, &point_tree(query));
        let (p, uv, d) = item(&out, &[0], 0);
        point_close(p, [12., 0., 0.], NUMERICAL_TOL);
        assert!(uv[0].min(1. - uv[0]) <= NUMERICAL_TOL);
        assert!(uv[1].min(1. - uv[1]) <= NUMERICAL_TOL);
        close(d, 3., NUMERICAL_TOL);
        check_locus(&torus, query, p, uv, d);

        let query = [10., 0., 5.];
        let out = outputs(kind, &input, &point_tree(query));
        let (p, uv, d) = item(&out, &[0], 0);
        point_close(p, [10., 0., 2.], NUMERICAL_TOL);
        close(uv[1], 0.25, NUMERICAL_TOL);
        close(d, 3., NUMERICAL_TOL);
        check_locus(&torus, query, p, uv, d);

        // Every point on a centered sphere is equally near its center.
        // No particular U/V or XYZ tie winner is specified by GH's port list.
        let query = [0.; 3];
        let out = outputs(kind, &sphere_input, &point_tree(query));
        let (p, uv, d) = item(&out, &[0], 0);
        close(length(p), 2., NUMERICAL_TOL);
        close(d, 2., NUMERICAL_TOL);
        check_locus(&sphere, query, p, uv, d);

        // At the north pole longitude is undefined; latitude and XYZ are not.
        let query = [0., 0., 5.];
        let out = outputs(kind, &sphere_input, &point_tree(query));
        let (p, uv, d) = item(&out, &[0], 0);
        point_close(p, [0., 0., 2.], NUMERICAL_TOL);
        close(uv[1], 1., NUMERICAL_TOL);
        close(d, 3., NUMERICAL_TOL);
        check_locus(&sphere, query, p, uv, d);
    }
}

#[test]
fn sparse_paths_empty_inputs_invalid_input_and_cancel() {
    let input = surface_tree(Surface::plane(8., 4.).unwrap());
    let points = Tree {
        branches: [
            (
                vec![2, 7],
                vec![Value::Point([2., 1., 3.]), Value::Point([0., 0., 5.])],
            ),
            (vec![9], vec![]),
            (vec![11], vec![Value::Point([6., 0., 0.])]),
        ]
        .into(),
    };
    for kind in ALIASES {
        let out = outputs(kind, &input, &points);
        for (_, tree) in &out {
            assert_eq!(tree.branches.len(), 3);
            assert_eq!(tree.branches[&vec![2, 7]].len(), 2);
            assert!(tree.branches[&vec![9]].is_empty());
            assert_eq!(tree.branches[&vec![11]].len(), 1);
        }
        assert_eq!(item(&out, &[2, 7], 0), ([2., 1., 0.], [0.75, 0.75, 0.], 3.));
        assert_eq!(item(&out, &[2, 7], 1), ([0., 0., 0.], [0.5, 0.5, 0.], 5.));
        assert_eq!(item(&out, &[11], 0), ([4., 0., 0.], [1., 0.5, 0.], 2.));

        for empty_inputs in [
            [input.clone(), Tree::default()],
            [Tree::default(), points.clone()],
            [Tree::default(), Tree::default()],
        ] {
            let empty = outputs(kind, &empty_inputs[0], &empty_inputs[1]);
            assert!(
                empty
                    .iter()
                    .all(|(_, tree)| tree.branches.values().all(Vec::is_empty))
            );
        }

        for query in [[f64::NAN, 0., 0.], [0., f64::INFINITY, 0.]] {
            assert!(
                solve(
                    kind,
                    &[input.clone(), point_tree(query)],
                    MatchMode::Longest,
                    None,
                    &|| false,
                )
                .is_err()
            );
        }
        assert!(
            solve(
                kind,
                &[input.clone(), point_tree([0.; 3])],
                MatchMode::Longest,
                None,
                &|| true,
            )
            .is_err()
        );
    }
}

fn square(half: f64) -> Curve {
    Curve {
        points: vec![
            [-half, -half, 0.],
            [half, -half, 0.],
            [half, half, 0.],
            [-half, half, 0.],
        ],
        closed: true,
        geometry: None,
    }
}

#[test]
fn holed_brep_is_rejected_instead_of_projecting_to_inactive_region() {
    // Real B-rep: square annulus extruded by 2. The top cap has a square hole
    // [-1,1]^2, not a full untrimmed plane. From (0,0,3) the active top cap's
    // minimum is sqrt(2), not 1. There is no B-rep face input in this adapter;
    // rejection is the present safety contract, not a GH compatibility pass.
    let outer = square(4.);
    let hole = square(1.);
    let brep = nodes::kernel_bridge::extrude(&outer, &[&hole], 2., &|| false).unwrap();
    assert!(
        brep.body()
            .faces(1e-3)
            .unwrap()
            .iter()
            .any(|face| (face.area - 60.).abs() < 1e-6),
        "fixture must actually contain a cap with the square hole"
    );
    let input = Tree::single(Value::Brep(Arc::new(brep)));
    let query = point_tree([0., 0., 3.]);
    for kind in ALIASES {
        assert!(
            solve(
                kind,
                &[input.clone(), query.clone()],
                MatchMode::Longest,
                None,
                &|| false,
            )
            .is_err(),
            "a trimmed B-rep must not silently become an untrimmed surface"
        );
    }
}

#[test]
fn translated_skew_plane_constrained_edge_is_not_independent_uv_clamping() {
    // Origin O=(10,-3,2), axes A=(4,0,0), B=(2,4,0).
    // For Q=(10,0,7), the unconstrained UV is (-3/8,3/4).
    // On the minimizing edge u=0, v=dot(Q-O,B)/dot(B,B)=12/20.
    // Simply clamping the unconstrained UV would incorrectly retain v=3/4.
    let plane = PlaneSurface::new([10., -3., 2.], [4., 0., 0.], [2., 4., 0.]).unwrap();
    let surface = Surface::from_plane(plane);
    let input = surface_tree(surface.clone());
    for kind in ALIASES {
        let query = [10., 0., 7.];
        let out = outputs(kind, &input, &point_tree(query));
        let (p, uv, d) = item(&out, &[0], 0);
        point_close(p, [11.2, -0.6, 2.], 1e-12);
        point_close(uv, [0., 0.6, 0.], 1e-12);
        close(d, 26.8_f64.sqrt(), 1e-12);
        check_locus(&surface, query, p, uv, d);

        let query = [13., -1., 7.];
        let out = outputs(kind, &input, &point_tree(query));
        let (p, uv, d) = item(&out, &[0], 0);
        point_close(p, [13., -1., 2.], 1e-12);
        point_close(uv, [0.5, 0.5, 0.], 1e-12);
        close(d, 5., 1e-12);
        check_locus(&surface, query, p, uv, d);
    }
}

#[test]
fn torus_axis_tie_has_a_circle_of_distinct_minimizers() {
    // Every point on the inner equator (rho=R-r=8, z=0) is a global
    // minimizer for the origin. Do not impose a particular longitude.
    let surface = Surface::torus(10., 2.).unwrap();
    let input = surface_tree(surface.clone());
    let query = [0.; 3];
    for kind in ALIASES {
        let out = outputs(kind, &input, &point_tree(query));
        let (p, uv, d) = item(&out, &[0], 0);
        close(p[0].hypot(p[1]), 8., NUMERICAL_TOL);
        close(p[2], 0., NUMERICAL_TOL);
        close(uv[1], 0.5, NUMERICAL_TOL);
        close(d, 8., NUMERICAL_TOL);
        check_locus(&surface, query, p, uv, d);
    }
}
