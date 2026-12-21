use nodes::data_tree::MatchMode;
use nodes::model::{Curve, DataType, NodeKind as K, Tree, Value};
use nodes::multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT, PRIMARY_PORT, X_PORT, Y_PORT, Z_PORT};
use nodes::standard_outputs::{ports, solve};
use std::sync::Arc;

fn numbers(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn point(p: [f64; 3]) -> Tree {
    Tree::single(Value::Point(p))
}

fn n(v: f64) -> Tree {
    Tree::single(Value::Number(v))
}

fn tree(entries: &[(Vec<u32>, Vec<Value>)]) -> Tree {
    Tree {
        branches: entries.iter().cloned().collect(),
    }
}

#[test]
fn xyz_order_types_sparse_paths_and_empty_branches() {
    let input = tree(&[
        (
            vec![2, 7],
            vec![Value::Point([1., -2., 3.]), Value::Point([4., 5., -6.])],
        ),
        (vec![9], vec![]),
    ]);
    for kind in [K::PointComponent, K::VectorComponent] {
        let out = solve(
            kind,
            std::slice::from_ref(&input),
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(
            out.iter()
                .map(|(p, _)| (p.id, p.label, p.kind))
                .collect::<Vec<_>>(),
            vec![
                (X_PORT, "X", DataType::Number),
                (Y_PORT, "Y", DataType::Number),
                (Z_PORT, "Z", DataType::Number)
            ]
        );
        for (i, expected) in [numbers(&[1., 4.]), numbers(&[-2., 5.]), numbers(&[3., -6.])]
            .into_iter()
            .enumerate()
        {
            assert_eq!(out[i].1, tree(&[(vec![2, 7], expected), (vec![9], vec![])]));
        }
    }
    assert!(
        solve(
            K::PointComponent,
            &[n(1.)],
            MatchMode::Longest,
            None,
            &|| false
        )
        .is_err()
    );
    assert!(
        solve(
            K::PointComponent,
            &[point([f64::NAN, 1., 2.])],
            MatchMode::Longest,
            None,
            &|| false
        )
        .is_err()
    );
}

#[test]
fn dispatch_uses_repeating_pattern_and_independent_empty_outputs() {
    let input = tree(&[
        (vec![2, 7], numbers(&[10., 20., 30., 40., 50.])),
        (vec![9], vec![]),
    ]);
    let pattern = tree(&[(vec![0], numbers(&[1., 0., 0.]))]);
    let out = solve(
        K::SetDispatch,
        &[input.clone(), pattern],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(out[0].0.id, DISPATCH_A_PORT);
    assert_eq!(out[1].0.id, DISPATCH_B_PORT);
    assert_eq!(
        out[0].1,
        tree(&[(vec![2, 7], numbers(&[10., 40.])), (vec![9], vec![])])
    );
    assert_eq!(
        out[1].1,
        tree(&[(vec![2, 7], numbers(&[20., 30., 50.])), (vec![9], vec![])])
    );
    assert!(
        solve(
            K::SetDispatch,
            &[input.clone(), Tree::default()],
            MatchMode::Longest,
            None,
            &|| false
        )
        .is_err()
    );
    assert!(
        solve(
            K::SetDispatch,
            &[input, point([1., 0., 0.])],
            MatchMode::Longest,
            None,
            &|| false
        )
        .is_err()
    );
}

#[test]
fn split_list_has_index_on_b_and_preserves_old_head_tail() {
    let input = tree(&[
        (vec![3], numbers(&[8., 9., 10.])),
        (vec![7, 1], numbers(&[20.])),
    ]);
    for kind in [K::SetSplitHead, K::SetSplitTail] {
        let out = solve(
            kind,
            &[input.clone(), n(2.)],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(
            out[0].1,
            tree(&[(vec![3], numbers(&[8., 9.])), (vec![7, 1], numbers(&[20.]))])
        );
        assert_eq!(
            out[1].1,
            tree(&[(vec![3], numbers(&[10.])), (vec![7, 1], vec![])])
        );
        assert!(
            solve(
                kind,
                &[input.clone(), n(1.5)],
                MatchMode::Longest,
                None,
                &|| false
            )
            .is_err()
        );
    }
    for (index, head, tail) in [
        (0., vec![], numbers(&[1., 2.])),
        (20., numbers(&[1., 2.]), vec![]),
    ] {
        let data = tree(&[(vec![0], numbers(&[1., 2.]))]);
        let out = solve(
            K::SetSplitHead,
            &[data, n(index)],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(out[0].1, tree(&[(vec![0], head)]));
        assert_eq!(out[1].1, tree(&[(vec![0], tail)]));
    }
    let legacy_list = numbers(&[1., 2., 3.]);
    let index = numbers(&[1.]);
    let args = &[legacy_list.as_slice(), index.as_slice()];
    assert_eq!(
        nodes::gh_gaps2::run_list(K::SetSplitHead, args, &|| false).unwrap(),
        numbers(&[1.])
    );
    assert_eq!(
        nodes::gh_gaps2::run_list(K::SetSplitTail, args, &|| false).unwrap(),
        numbers(&[2., 3.])
    );
}

#[test]
fn split_tree_and_statistics_use_real_paths_not_flattened_surrogates() {
    let input = tree(&[
        (vec![2, 7], numbers(&[8., 9.])),
        (vec![2, 8], vec![]),
        (vec![9], numbers(&[3.])),
    ]);
    let out = solve(
        K::SplitTree,
        std::slice::from_ref(&input),
        MatchMode::Longest,
        Some("{2;*}"),
        &|| false,
    )
    .unwrap();
    assert_eq!(
        out[0].1,
        tree(&[(vec![2, 7], numbers(&[8., 9.])), (vec![2, 8], vec![])])
    );
    assert_eq!(out[1].1, tree(&[(vec![9], numbers(&[3.]))]));
    for (side, (_, output)) in out.iter().enumerate() {
        assert_eq!(
            nodes::gh_tree_mask::split_tree(&input, "{2;*}", side).unwrap(),
            *output
        );
    }
    let stats = solve(
        K::TreeStatistics,
        &[input],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(stats[0].0.label, "Length");
    assert_eq!(stats[0].1, tree(&[(vec![0], numbers(&[2., 0., 1.]))]));
    assert_eq!(stats[1].0.label, "Count");
    assert_eq!(stats[1].1, n(3.));
    assert!(
        solve(
            K::SplitTree,
            &[Tree::default()],
            MatchMode::Longest,
            Some("bad"),
            &|| false
        )
        .is_err()
    );
}

#[test]
fn plane_parts_use_one_orthonormal_frame() {
    let input = [
        point([3., 4., 5.]),
        point([0., 2., 0.]),
        point([-3., 1., 0.]),
    ];
    let out = solve(
        K::PlaneDeconstruct,
        &input,
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    let expected = [[3., 4., 5.], [0., 1., 0.], [-1., 0., 0.], [0., 0., 1.]];
    for (i, p) in expected.into_iter().enumerate() {
        assert_eq!(out[i].1, point(p));
    }
    assert!(
        solve(
            K::PlaneDeconstruct,
            &[input[0].clone(), input[1].clone(), input[1].clone()],
            MatchMode::Longest,
            None,
            &|| false
        )
        .is_err()
    );
}

#[test]
fn analytic_line_endpoints_and_evaluation() {
    let curve = Tree::single(Value::Curve(Arc::new(Curve {
        points: vec![[0., 0., 0.], [4., 0., 0.]],
        closed: false,
        geometry: None,
    })));
    let out = solve(
        K::CurveStart,
        std::slice::from_ref(&curve),
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(out[0].1, point([0., 0., 0.]));
    assert_eq!(out[1].1, point([4., 0., 0.]));
    let out = solve(
        K::CurveEvaluate,
        &[curve.clone(), n(0.5)],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(out[0].1, point([2., 0., 0.]));
    assert_eq!(out[1].1, point([1., 0., 0.]));
    let out = solve(
        K::CurveEvaluateLength,
        &[curve, n(2.)],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    let Value::Point(p) = &out[0].1.branches[&vec![0]][0] else {
        panic!("point expected")
    };
    assert!((p[0] - 2.).abs() < 1e-10);
    assert_eq!(out[1].1, point([1., 0., 0.]));
    let t = out[2].1.branches[&vec![0]][0].number().unwrap();
    assert!((t - 0.5).abs() < 1e-10);
}

#[test]
fn no_primary_collision_and_cancelled_or_invalid_calls_fail() {
    for &kind in K::all() {
        let mut ids = std::collections::BTreeSet::new();
        for port in ports(kind) {
            assert_ne!(port.id, PRIMARY_PORT);
            assert!(ids.insert(port.id));
            if kind.spec().output == DataType::Point {
                assert!(![X_PORT, Y_PORT, Z_PORT].contains(&port.id));
            }
        }
    }
    assert!(
        solve(
            K::PointComponent,
            &[point([1., 2., 3.])],
            MatchMode::Longest,
            None,
            &|| true
        )
        .is_err()
    );
    assert!(
        solve(
            K::PointComponent,
            &[point([1., 2., 3.]), n(1.)],
            MatchMode::Longest,
            None,
            &|| false
        )
        .is_err()
    );
    assert!(solve(K::Number, &[n(1.)], MatchMode::Longest, None, &|| false).is_err());
}

// The search point is offset from an analytic line; expectations are not
// obtained from the production closest-point implementation.
#[test]
fn grouped_curve_closest_point_preserves_correspondence() {
    let curve = Tree::single(Value::Curve(Arc::new(Curve {
        points: vec![[0., 0., 0.], [4., 0., 0.]],
        closed: false,
        geometry: None,
    })));
    let query = tree(&[
        (
            vec![2, 7],
            vec![Value::Point([2., 3., 0.]), Value::Point([7., 0., 0.])],
        ),
        (vec![9], vec![]),
    ]);
    for kind in [K::CurveClosestPoint, K::CurveClosestParameter] {
        let out = solve(
            kind,
            &[curve.clone(), query.clone()],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        let schema = [
            (4, "Point", DataType::Point),
            (5, "Parameter", DataType::Number),
            (6, "Distance", DataType::Number),
        ];
        for ((port, result), (id, label, kind)) in out.iter().zip(schema) {
            assert_eq!((port.id, port.label, port.kind), (id, label, kind));
            assert_eq!(result.branches[&vec![2, 7]].len(), 2);
            assert!(result.branches[&vec![9]].is_empty());
        }
        let values = &out[0].1.branches[&vec![2, 7]];
        for (value, x) in values.iter().zip([2., 4.]) {
            let Value::Point(p) = value else {
                panic!("point expected");
            };
            assert!((p[0] - x).abs() < 1e-10);
            assert_eq!([p[1], p[2]], [0., 0.]);
        }
        for (value, expected) in out[1].1.branches[&vec![2, 7]].iter().zip([0.5, 1.]) {
            assert!((value.number().unwrap() - expected).abs() < 1e-10);
        }
        for value in &out[2].1.branches[&vec![2, 7]] {
            assert!((value.number().unwrap() - 3.).abs() < 1e-10);
        }
    }
    assert!(
        solve(
            K::CurveClosestPoint,
            &[curve, point([f64::NAN, 0., 0.])],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .is_err()
    );
}

#[test]
fn grouped_surface_outputs_have_analytic_plane_expectations() {
    let surface = nodes::surface_nodes::run(
        K::PlaneSurface,
        &[&Value::Number(8.), &Value::Number(4.)],
        &|| false,
    )
    .unwrap()
    .remove(0);
    let surface = Tree::single(surface);
    for kind in [K::SurfaceClosestPoint, K::SurfaceClosestUv] {
        let out = solve(
            kind,
            &[surface.clone(), point([2., 1., 3.])],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(out[0].1, point([2., 1., 0.]));
        assert_eq!(out[1].1, point([0.75, 0.75, 0.]));
        assert_eq!(out[2].1, n(3.));
        assert_eq!(out[1].0.label, "UV Point");
    }
    let inputs = [surface, n(0.75), n(0.75)];
    let evaluated = solve(
        K::EvaluateSurface,
        &inputs,
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    for ((_, result), expected) in
        evaluated
            .iter()
            .zip([[2., 1., 0.], [0., 0., 1.], [8., 0., 0.], [0., 4., 0.]])
    {
        assert_eq!(*result, point(expected));
    }
    let curvature = solve(
        K::SurfacePrincipalCurvatures,
        &inputs,
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(curvature[0].1, n(0.));
    assert_eq!(curvature[1].1, n(0.));
}

#[test]
fn grouped_sort_keys_values_stable_and_legacy_compatible() {
    let values = tree(&[
        (vec![2, 7], numbers(&[10., 20., 30., 40.])),
        (vec![9], vec![]),
    ]);
    let keys = tree(&[
        (vec![2, 7], numbers(&[3., -0., 0., -1.])),
        (vec![9], vec![]),
    ]);
    let out = solve(
        K::SetSortByKeys,
        &[values.clone(), keys.clone()],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(out[0].0.label, "Keys");
    assert_eq!(out[0].0.kind, DataType::Number);
    assert_eq!(out[1].0.label, "Values A");
    assert_eq!(out[1].0.kind, DataType::Any);
    assert_eq!(
        out[0].1,
        tree(&[
            (vec![2, 7], numbers(&[-1., -0., 0., 3.])),
            (vec![9], vec![])
        ])
    );
    assert_eq!(
        out[1].1,
        tree(&[
            (vec![2, 7], numbers(&[40., 20., 30., 10.])),
            (vec![9], vec![])
        ])
    );
    let path = vec![2, 7];
    let sorted_keys = &out[0].1.branches[&path];
    assert!(sorted_keys[1].number().unwrap().is_sign_negative());
    assert!(sorted_keys[2].number().unwrap().is_sign_positive());
    assert_eq!(
        nodes::gh_gaps2::run_list(
            K::SetSortByKeys,
            &[&values.branches[&path], &keys.branches[&path]],
            &|| false
        )
        .unwrap(),
        out[1].1.branches[&path]
    );
    assert!(
        solve(
            K::SetSortByKeys,
            &[values.clone(), n(2.)],
            MatchMode::Longest,
            None,
            &|| false
        )
        .is_err()
    );
    assert!(
        solve(
            K::SetSortByKeys,
            &[n(1.), n(f64::NAN)],
            MatchMode::Longest,
            None,
            &|| false
        )
        .is_err()
    );
}

#[test]
fn surface_curvature_group_reuses_analytic_sphere_kernel() {
    let sphere = nodes::surface_nodes::run(K::SphereSurface, &[&Value::Number(2.)], &|| false)
        .unwrap()
        .remove(0);
    let inputs = [Tree::single(sphere), n(0.25), n(0.5)];
    for kind in [K::SurfaceGaussianCurvature, K::SurfaceMeanCurvature] {
        let out = solve(kind, &inputs, MatchMode::Longest, None, &|| false).unwrap();
        assert_eq!((out[0].0.id, out[0].0.label), (2, "Gaussian"));
        assert_eq!((out[1].0.id, out[1].0.label), (3, "Mean"));
        for ((_, result), expected) in out.iter().zip([0.25, -0.5]) {
            let actual = result.branches[&vec![0]][0].number().unwrap();
            assert!((actual - expected).abs() < 1e-10);
        }
        assert!(
            solve(
                kind,
                &[inputs[0].clone(), n(0.25), n(0.)],
                MatchMode::Longest,
                None,
                &|| false
            )
            .is_err()
        );
    }
}

#[test]
fn deconstruct_mesh_partial_preserves_vertex_normal_order() {
    let vertices = vec![[0., 0., 0.], [2., 0., 0.], [0., 3., 0.], [4., 5., 6.]];
    let mesh = Value::Mesh(Arc::new(nodes::model::Mesh {
        vertices: vertices.clone(),
        triangles: vec![[0, 1, 2]],
    }));
    let input = tree(&[(vec![3, 7], vec![mesh]), (vec![9], vec![])]);
    for kind in [K::MeshVertices, K::MeshVertexNormals] {
        let out = solve(
            kind,
            std::slice::from_ref(&input),
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].0.id, out[0].0.label), (4, "Vertices"));
        assert_eq!((out[1].0.id, out[1].0.label), (7, "Normals"));
        let expected = vertices.iter().copied().map(Value::Point).collect();
        assert_eq!(out[0].1, tree(&[(vec![3, 7], expected), (vec![9], vec![])]));
        let normals = vec![
            Value::Point([0., 0., 1.]),
            Value::Point([0., 0., 1.]),
            Value::Point([0., 0., 1.]),
            Value::Point([0., 0., 0.]),
        ];
        assert_eq!(out[1].1, tree(&[(vec![3, 7], normals), (vec![9], vec![])]));
    }
    let invalid = Tree::single(Value::Mesh(Arc::new(nodes::model::Mesh {
        vertices,
        triangles: vec![[0, 1, 99]],
    })));
    assert!(
        solve(
            K::MeshVertices,
            &[invalid],
            MatchMode::Longest,
            None,
            &|| false
        )
        .is_err()
    );
}

#[test]
fn evaluate_curve_reports_one_sided_kink_angles() {
    let curve = Tree::single(Value::Curve(Arc::new(Curve {
        points: vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.]],
        closed: false,
        geometry: None,
    })));
    let parameters = tree(&[(vec![0], numbers(&[0., 0.25, 0.5, 0.75, 1.]))]);
    let out = solve(
        K::CurveEvaluate,
        &[curve, parameters],
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(out.len(), 3);
    assert_eq!((out[2].0.id, out[2].0.label), (6, "Angle"));
    assert_eq!(out[2].0.kind, DataType::Number);
    let path = vec![0];
    let expected_points = [
        [0., 0., 0.],
        [1., 0., 0.],
        [2., 0., 0.],
        [2., 1., 0.],
        [2., 2., 0.],
    ];
    let expected_tangents = [
        [1., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 1., 0.],
        [0., 1., 0.],
    ];
    for (value, p) in out[0].1.branches[&path].iter().zip(expected_points) {
        assert_eq!(*value, Value::Point(p));
    }
    for (value, t) in out[1].1.branches[&path].iter().zip(expected_tangents) {
        assert_eq!(*value, Value::Point(t));
    }
    let expected_angles = [0., 0., std::f64::consts::FRAC_PI_2, 0., 0.];
    for (value, angle) in out[2].1.branches[&path].iter().zip(expected_angles) {
        assert!((value.number().unwrap() - angle).abs() < 1e-12);
    }
}

#[test]
fn evaluate_curve_closed_seam_and_branch_matching() {
    let square = Tree::single(Value::Curve(Arc::new(Curve {
        points: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        closed: true,
        geometry: None,
    })));
    for t in [0., 1.] {
        let out = solve(
            K::CurveEvaluate,
            &[square.clone(), n(t)],
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(out[0].1, point([0., 0., 0.]));
        let angle = out[2].1.branches[&vec![0]][0].number().unwrap();
        assert!((angle - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    }
    let line = |length| {
        Value::Curve(Arc::new(Curve {
            points: vec![[0., 0., 0.], [length, 0., 0.]],
            closed: false,
            geometry: None,
        }))
    };
    let curves = tree(&[(vec![2, 7], vec![line(2.), line(4.)]), (vec![9], vec![])]);
    let parameters = tree(&[(vec![0], numbers(&[0., 0.5, 1.]))]);
    for (mode, expected) in [
        (MatchMode::Shortest, vec![0., 2.]),
        (MatchMode::Longest, vec![0., 2., 4.]),
        (MatchMode::Cross, vec![0., 1., 2., 0., 2., 4.]),
    ] {
        let out = solve(
            K::CurveEvaluate,
            &[curves.clone(), parameters.clone()],
            mode,
            None,
            &|| false,
        )
        .unwrap();
        let path = vec![2, 7];
        for (_, output) in &out {
            assert_eq!(output.branches[&path].len(), expected.len());
            assert!(output.branches[&vec![9]].is_empty());
        }
        for (value, x) in out[0].1.branches[&path].iter().zip(expected) {
            assert_eq!(*value, Value::Point([x, 0., 0.]));
        }
        for value in &out[1].1.branches[&path] {
            assert_eq!(*value, Value::Point([1., 0., 0.]));
        }
        for value in &out[2].1.branches[&path] {
            assert_eq!(value.number().unwrap(), 0.);
        }
    }
}

#[test]
fn mesh_area_and_centroid_share_one_surface_measurement() {
    let mesh = Value::Mesh(Arc::new(nodes::model::Mesh {
        vertices: vec![[0., 0., 0.], [6., 0., 0.], [0., 3., 0.]],
        triangles: vec![[0, 1, 2]],
    }));
    let input = tree(&[(vec![2, 4], vec![mesh.clone()]), (vec![9], vec![])]);
    for kind in [K::MeshArea, K::MeshCenter] {
        let out = solve(
            kind,
            std::slice::from_ref(&input),
            MatchMode::Longest,
            None,
            &|| false,
        )
        .unwrap();
        assert_eq!(
            (out[0].0.id, out[0].0.label, out[0].0.kind),
            (4, "Area", DataType::Number)
        );
        assert_eq!(
            (out[1].0.id, out[1].0.label, out[1].0.kind),
            (5, "Centroid", DataType::Point)
        );
        assert_eq!(
            out[0].1,
            tree(&[(vec![2, 4], numbers(&[9.])), (vec![9], vec![])])
        );
        assert_eq!(
            out[1].1,
            tree(&[
                (vec![2, 4], vec![Value::Point([2., 1., 0.])]),
                (vec![9], vec![])
            ])
        );
        let legacy = nodes::mesh_fabrication::run_item(kind, &[&mesh], &|| false).unwrap();
        let lane = usize::from(kind == K::MeshCenter);
        assert_eq!(out[lane].1.branches[&vec![2, 4]], legacy);
    }
    let zero = Tree::single(Value::Mesh(Arc::new(nodes::model::Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]],
        triangles: vec![[0, 1, 2]],
    })));
    assert!(solve(K::MeshArea, &[zero], MatchMode::Longest, None, &|| false).is_err());
}

#[test]
fn mesh_split_plane_retains_above_and_below_when_a_lane_is_empty() {
    let mesh = Value::Mesh(Arc::new(nodes::model::Mesh {
        vertices: vec![[-1., 0., 0.], [1., 0., 0.], [1., 2., 0.]],
        triangles: vec![[0, 1, 2]],
    }));
    let above = Value::Mesh(Arc::new(nodes::model::Mesh {
        vertices: vec![[1., 0., 0.], [2., 0., 0.], [1., 2., 0.]],
        triangles: vec![[0, 1, 2]],
    }));
    let below = Value::Mesh(Arc::new(nodes::model::Mesh {
        vertices: vec![[-2., 0., 0.], [-1., 0., 0.], [-2., 2., 0.]],
        triangles: vec![[0, 1, 2]],
    }));
    let input = tree(&[
        (vec![1], vec![mesh.clone()]),
        (vec![3], vec![above]),
        (vec![5], vec![below]),
        (vec![9], vec![]),
    ]);
    let origin = Value::Point([0., 0., 0.]);
    let normal = Value::Point([1., 0., 0.]);
    let cap = Value::Number(0.);
    let inputs = [
        input,
        Tree::single(origin.clone()),
        Tree::single(normal.clone()),
        Tree::single(cap.clone()),
    ];
    let out = solve(
        K::MeshSplitPlane,
        &inputs,
        MatchMode::Longest,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(
        (out[0].0.id, out[0].0.label, out[0].0.kind),
        (1, "Above", DataType::Mesh)
    );
    assert_eq!(
        (out[1].0.id, out[1].0.label, out[1].0.kind),
        (2, "Below", DataType::Mesh)
    );
    for (lane, expected) in [1.5, 0.5].into_iter().enumerate() {
        let values = &out[lane].1.branches[&vec![1]];
        let [Value::Mesh(part)] = values.as_slice() else {
            panic!("one mesh expected");
        };
        let (area, _) = nodes::mesh_fabrication::area_center(part, &|| false).unwrap();
        assert!((area - expected).abs() < 1e-12);
        let sign = if lane == 0 { 1. } else { -1. };
        assert!(part.vertices.iter().all(|p| sign * p[0] >= -1e-12));
        let side = Value::Number((lane + 1) as f64);
        let legacy = nodes::mesh_fabrication::run_item(
            K::MeshSplitPlane,
            &[&mesh, &origin, &normal, &cap, &side],
            &|| false,
        )
        .unwrap();
        assert_eq!(*values, legacy);
        assert_eq!(out[lane].1.branches[&vec![9]], Vec::<Value>::new());
    }
    assert_eq!(out[0].1.branches[&vec![3]].len(), 1);
    assert!(out[1].1.branches[&vec![3]].is_empty());
    assert!(out[0].1.branches[&vec![5]].is_empty());
    assert_eq!(out[1].1.branches[&vec![5]].len(), 1);
    let mut invalid = inputs;
    invalid[2] = point([0., 0., 0.]);
    assert!(
        solve(
            K::MeshSplitPlane,
            &invalid,
            MatchMode::Longest,
            None,
            &|| false
        )
        .is_err()
    );
}
