//! Independent differential fixtures: public specification and mathematics, not Rhino captures.
use nodes::curve_geometry::NurbsCurve;
use nodes::data_tree::{ItemMatches, MatchMode, match_branches};
use nodes::model::{Graph, MAX_ITEMS, NodeKind, Tree, Value};
use nodes::multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, PortProject, PortRef};
use nodes::persistence::Project;
use std::collections::VecDeque;

fn nums(values: &[f64]) -> Vec<Value> {
    values.iter().copied().map(Value::Number).collect()
}

fn tree(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(path, values)| (path.to_vec(), nums(values)))
            .collect(),
    }
}

// Move one item at a time rather than copying NODES's modulo/slice algorithm.
// GH1 Primer section 1.4.6.4 body, not its contradictory appendix.
fn shift_oracle(input: &[f64], offset: i32, wrap: bool) -> Vec<f64> {
    let mut queue = VecDeque::from(input.to_vec());
    for _ in 0..offset.unsigned_abs() {
        if offset > 0 {
            let Some(item) = queue.pop_front() else {
                break;
            };
            if wrap {
                queue.push_back(item);
            }
        } else {
            let Some(item) = queue.pop_back() else {
                break;
            };
            if wrap {
                queue.push_front(item);
            }
        }
    }
    queue.into_iter().collect()
}

#[test]
fn signed_shift_to_named_dispatch_and_cull_across_saved_branches() {
    let input: [(&[u32], &[f64]); 3] = [
        (&[2, 0], &[11., 22., 33., 44., 55.]),
        (&[4, 2], &[101., 202., 303.]),
        (&[8, 1], &[999.]),
    ];
    let mut graph = Graph::default();
    let list = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0., 100.]).unwrap();
    let shift = graph.add(NodeKind::ShiftList, [200., 0.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [400., 0.]).unwrap();
    let cull = graph.add(NodeKind::CullPattern, [400., 100.]).unwrap();
    graph.bake_node(list, &tree(&input)).unwrap();
    graph
        .bake_node(pattern, &tree(&[(&[0], &[1., 0., 0.])]))
        .unwrap();
    let mut project = PortProject::from_legacy(Project::new("differential", graph)).unwrap();
    for (source, target, key) in [
        (list, shift, "list"),
        (shift, dispatch, "list"),
        (pattern, dispatch, "pattern"),
        (shift, cull, "list"),
        (pattern, cull, "pattern"),
    ] {
        project
            .connect(PortRef::primary(source), target, key)
            .unwrap();
    }
    let a = PortRef {
        node: dispatch,
        port: DISPATCH_A_PORT,
    };
    let b = PortRef {
        node: dispatch,
        port: DISPATCH_B_PORT,
    };
    let c = PortRef::primary(cull);
    let mut evaluator = PortEvaluator::default();
    for offset in -8..=8 {
        for wrap in [false, true] {
            let node = project.project.graph.node_mut(shift).unwrap();
            node.params.insert("offset".into(), f64::from(offset));
            node.params
                .insert("wrap".into(), if wrap { 1. } else { 0. });
            let bytes = project.encode().unwrap();
            project = PortProject::decode(&bytes).unwrap();
            let actual = evaluator.evaluate(&project, &[a, b, c], &|| false).unwrap();
            let expected = |side: bool| Tree {
                branches: input
                    .iter()
                    .map(|(path, list)| {
                        let values = shift_oracle(list, offset, wrap)
                            .into_iter()
                            .zip([true, false, false].into_iter().cycle())
                            .filter(|(_, keep)| *keep == side)
                            .map(|(value, _)| Value::Number(value))
                            .collect();
                        (path.to_vec(), values)
                    })
                    .collect(),
            };
            for (port, want) in [
                (a, expected(true)),
                (b, expected(false)),
                (c, expected(true)),
            ] {
                assert_eq!(
                    actual.outputs[&port],
                    Ok(want),
                    "offset={offset}, wrap={wrap}, port={port:?}"
                );
            }
        }
    }
}

#[test]
fn unequal_item_streams_against_padding_zip_and_nested_loops() {
    // Nonempty streams only: public GH1 rule for repetition/truncation/product.
    // Cross ordering (last input varies fastest) is explicitly NODES policy.
    for a_len in 1..=5 {
        for b_len in 1..=5 {
            for c_len in 1..=5 {
                let a: Vec<_> = (0..a_len).map(|n| f64::from(n + 10)).collect();
                let b: Vec<_> = (0..b_len).map(|n| f64::from(n + 100)).collect();
                let c: Vec<_> = (0..c_len).map(|n| f64::from(n + 1000)).collect();
                let va = nums(&a);
                let vb = nums(&b);
                let vc = nums(&c);
                let lists = [va.as_slice(), vb.as_slice(), vc.as_slice()];
                let short: Vec<_> = a
                    .iter()
                    .zip(&b)
                    .zip(&c)
                    .map(|((&x, &y), &z)| vec![x, y, z])
                    .collect();
                let size = a.len().max(b.len()).max(c.len());
                let pad = |mut xs: Vec<f64>| {
                    let last = *xs.last().unwrap();
                    xs.resize(size, last);
                    xs
                };
                let long: Vec<_> = pad(a.clone())
                    .into_iter()
                    .zip(pad(b.clone()))
                    .zip(pad(c.clone()))
                    .map(|((x, y), z)| vec![x, y, z])
                    .collect();
                let mut cross = Vec::new();
                for &x in &a {
                    for &y in &b {
                        for &z in &c {
                            cross.push(vec![x, y, z]);
                        }
                    }
                }
                for (mode, expected) in [
                    (MatchMode::Shortest, short),
                    (MatchMode::Longest, long),
                    (MatchMode::Cross, cross),
                ] {
                    let actual: Vec<Vec<f64>> = ItemMatches::new(&lists, mode, MAX_ITEMS)
                        .unwrap()
                        .map(|tuple| tuple.iter().map(|value| value.number().unwrap()).collect())
                        .collect();
                    assert_eq!(
                        actual, expected,
                        "mode={mode:?}, lengths={a_len}/{b_len}/{c_len}"
                    );
                }
            }
        }
    }
}

#[test]
fn mixed_depth_master_path_probe_separates_values_from_topology() {
    // David Rutten's public GH 0.9 example. Neither current GH1 nor GH2 was run.
    let inputs = [
        tree(&[(&[0, 0], &[10.]), (&[0, 1], &[20.]), (&[0, 2], &[30.])]),
        tree(&[(&[0, 1, 0], &[1.])]),
    ];
    let actual = match_branches(&inputs).unwrap();
    let gh09_paths = vec![vec![0, 1, 0], vec![0, 1, 1], vec![0, 1, 2]];
    let actual_paths: Vec<_> = actual.iter().map(|row| row.path.clone()).collect();
    // Do not turn a known public-description discrepancy into a passing GH claim.
    // Nor lock in the old NODES path policy: the native evaluator work owns that.
    eprintln!(
        "GH09_PUBLIC_TOPOLOGY expected={gh09_paths:?} actual={actual_paths:?} equal={}",
        gh09_paths == actual_paths
    );
    assert_eq!(actual.len(), 3);
    for (row, x) in actual.iter().zip([10., 20., 30.]) {
        assert_eq!(row.lists[0], &[Value::Number(x)]);
        assert_eq!(row.lists[1], &[Value::Number(1.)]);
    }
}

fn near(actual: f64, expected: f64, abs_tol: f64, context: &str) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= abs_tol,
        "{context}: actual={actual:.17e} expected={expected:.17e} abs_tol={abs_tol:.17e}"
    );
}

#[test]
fn cubic_native_domain_against_independent_polynomial_and_derivatives() {
    // Cubic Bezier C(s) = scale*(s,s^2,s^3), s=(u-2)/4.
    // Analytic derivatives include the native-domain chain rule, not normalized t.
    for scale in [1. / 1024., 1., 1024.] {
        let curve = NurbsCurve::new(
            3,
            vec![
                [0., 0., 0.],
                [scale / 3., 0., 0.],
                [scale * 2. / 3., scale / 3., 0.],
                [scale, scale, scale],
            ],
            vec![1.; 4],
            vec![2., 2., 2., 2., 6., 6., 6., 6.],
        )
        .unwrap();
        let tol = 2e-12 * scale;
        for i in 0..=32 {
            let s = f64::from(i) / 32.;
            let u = 2. + 4. * s;
            let expected = [
                [s, s * s, s * s * s],
                [0.25, s / 2., 0.75 * s * s],
                [0., 0.125, 0.375 * s],
            ];
            for (actual, target) in curve.derivatives(u).unwrap().into_iter().zip(expected) {
                for (actual, target) in actual.into_iter().zip(target) {
                    near(actual, scale * target, tol, "cubic derivatives");
                }
            }
            for (actual, target) in curve.point(u).unwrap().into_iter().zip(expected[0]) {
                near(actual, scale * target, tol, "cubic point");
            }
        }
        for bad in [1.99, 6.01, f64::NAN, f64::INFINITY] {
            assert!(curve.point(bad).is_err(), "out of domain: {bad}");
            assert!(curve.derivatives(bad).is_err(), "out of domain: {bad}");
        }
    }
}

#[test]
fn rational_quarter_circle_against_trigonometric_and_radial_constraints() {
    // Independent rational angle formula: tan(theta/2)=w*t/(1-t+w*t).
    let w = std::f64::consts::FRAC_1_SQRT_2;
    for radius in [0.125, 3., 128.] {
        let curve = NurbsCurve::new(
            2,
            vec![[radius, 0., 0.], [radius, radius, 0.], [0., radius, 0.]],
            vec![1., w, 1.],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .unwrap();
        for i in 0..=32 {
            let t = f64::from(i) / 32.;
            let theta = 2. * (w * t / (1. - t + w * t)).atan();
            let [x, y, z] = curve.point(t).unwrap();
            let tol = 2e-12 * radius;
            near(x, radius * theta.cos(), tol, "quarter circle x");
            near(y, radius * theta.sin(), tol, "quarter circle y");
            near(z, 0., tol, "quarter circle z");
            near(x.hypot(y), radius, tol, "quarter circle radius");
        }
    }
}
