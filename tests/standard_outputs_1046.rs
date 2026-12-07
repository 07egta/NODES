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
        (vec![2, 7], vec![Value::Point([1., -2., 3.]), Value::Point([4., 5., -6.])]),
        (vec![9], vec![]),
    ]);
    for kind in [K::PointComponent, K::VectorComponent] {
        let out = solve(kind, std::slice::from_ref(&input), MatchMode::Longest, None, &|| false).unwrap();
        assert_eq!(
            out.iter().map(|(p, _)| (p.id, p.label, p.kind)).collect::<Vec<_>>(),
            vec![(X_PORT, "X", DataType::Number), (Y_PORT, "Y", DataType::Number), (Z_PORT, "Z", DataType::Number)]
        );
        for (i, expected) in [numbers(&[1., 4.]), numbers(&[-2., 5.]), numbers(&[3., -6.])].into_iter().enumerate() {
            assert_eq!(out[i].1, tree(&[(vec![2, 7], expected), (vec![9], vec![])]));
        }
    }
    assert!(solve(K::PointComponent, &[n(1.)], MatchMode::Longest, None, &|| false).is_err());
    assert!(solve(K::PointComponent, &[point([f64::NAN, 1., 2.])], MatchMode::Longest, None, &|| false).is_err());
}

#[test]
fn dispatch_uses_repeating_pattern_and_independent_empty_outputs() {
    let input = tree(&[(vec![2, 7], numbers(&[10., 20., 30., 40., 50.])), (vec![9], vec![])]);
    let pattern = tree(&[(vec![0], numbers(&[1., 0., 0.]))]);
    let out = solve(K::SetDispatch, &[input.clone(), pattern], MatchMode::Longest, None, &|| false).unwrap();
    assert_eq!(out[0].0.id, DISPATCH_A_PORT);
    assert_eq!(out[1].0.id, DISPATCH_B_PORT);
    assert_eq!(out[0].1, tree(&[(vec![2, 7], numbers(&[10., 40.])), (vec![9], vec![])]));
    assert_eq!(out[1].1, tree(&[(vec![2, 7], numbers(&[20., 30., 50.])), (vec![9], vec![])]));
    assert!(solve(K::SetDispatch, &[input.clone(), Tree::default()], MatchMode::Longest, None, &|| false).is_err());
    assert!(solve(K::SetDispatch, &[input, point([1., 0., 0.])], MatchMode::Longest, None, &|| false).is_err());
}

#[test]
fn split_list_has_index_on_b_and_preserves_old_head_tail() {
    let input = tree(&[(vec![3], numbers(&[8., 9., 10.])), (vec![7, 1], numbers(&[20.]))]);
    for kind in [K::SetSplitHead, K::SetSplitTail] {
        let out = solve(kind, &[input.clone(), n(2.)], MatchMode::Longest, None, &|| false).unwrap();
        assert_eq!(out[0].1, tree(&[(vec![3], numbers(&[8., 9.])), (vec![7, 1], numbers(&[20.]))]));
        assert_eq!(out[1].1, tree(&[(vec![3], numbers(&[10.])), (vec![7, 1], vec![])]));
        assert!(solve(kind, &[input.clone(), n(1.5)], MatchMode::Longest, None, &|| false).is_err());
    }
    for (index, head, tail) in [(0., vec![], numbers(&[1., 2.])), (20., numbers(&[1., 2.]), vec![])] {
        let data = tree(&[(vec![0], numbers(&[1., 2.]))]);
        let out = solve(K::SetSplitHead, &[data, n(index)], MatchMode::Longest, None, &|| false).unwrap();
        assert_eq!(out[0].1, tree(&[(vec![0], head)]));
        assert_eq!(out[1].1, tree(&[(vec![0], tail)]));
    }
    let legacy_list = numbers(&[1., 2., 3.]);
    let index = numbers(&[1.]);
    let args = &[legacy_list.as_slice(), index.as_slice()];
    assert_eq!(nodes::gh_gaps2::run_list(K::SetSplitHead, args, &|| false).unwrap(), numbers(&[1.]));
    assert_eq!(nodes::gh_gaps2::run_list(K::SetSplitTail, args, &|| false).unwrap(), numbers(&[2., 3.]));
}

#[test]
fn split_tree_and_statistics_use_real_paths_not_flattened_surrogates() {
    let input = tree(&[(vec![2, 7], numbers(&[8., 9.])), (vec![2, 8], vec![]), (vec![9], numbers(&[3.]))]);
    let out = solve(K::SplitTree, std::slice::from_ref(&input), MatchMode::Longest, Some("{2;*}"), &|| false).unwrap();
    assert_eq!(out[0].1, tree(&[(vec![2, 7], numbers(&[8., 9.])), (vec![2, 8], vec![])]));
    assert_eq!(out[1].1, tree(&[(vec![9], numbers(&[3.]))]));
    for (side, (_, output)) in out.iter().enumerate() {
        assert_eq!(nodes::gh_tree_mask::split_tree(&input, "{2;*}", side).unwrap(), *output);
    }
    let stats = solve(K::TreeStatistics, &[input], MatchMode::Longest, None, &|| false).unwrap();
    assert_eq!(stats[0].0.label, "Length");
    assert_eq!(stats[0].1, tree(&[(vec![0], numbers(&[2., 0., 1.]))]));
    assert_eq!(stats[1].0.label, "Count");
    assert_eq!(stats[1].1, n(3.));
    assert!(solve(K::SplitTree, &[Tree::default()], MatchMode::Longest, Some("bad"), &|| false).is_err());
}

#[test]
fn plane_parts_use_one_orthonormal_frame() {
    let input = [point([3., 4., 5.]), point([0., 2., 0.]), point([-3., 1., 0.])];
    let out = solve(K::PlaneDeconstruct, &input, MatchMode::Longest, None, &|| false).unwrap();
    let expected = [[3., 4., 5.], [0., 1., 0.], [-1., 0., 0.], [0., 0., 1.]];
    for (i, p) in expected.into_iter().enumerate() {
        assert_eq!(out[i].1, point(p));
    }
    assert!(solve(K::PlaneDeconstruct, &[input[0].clone(), input[1].clone(), input[1].clone()], MatchMode::Longest, None, &|| false).is_err());
}

#[test]
fn analytic_line_endpoints_and_evaluation() {
    let curve = Tree::single(Value::Curve(Arc::new(Curve {
        points: vec![[0., 0., 0.], [4., 0., 0.]],
        closed: false,
        geometry: None,
    })));
    let out = solve(K::CurveStart, std::slice::from_ref(&curve), MatchMode::Longest, None, &|| false).unwrap();
    assert_eq!(out[0].1, point([0., 0., 0.]));
    assert_eq!(out[1].1, point([4., 0., 0.]));
    let out = solve(K::CurveEvaluate, &[curve.clone(), n(0.5)], MatchMode::Longest, None, &|| false).unwrap();
    assert_eq!(out[0].1, point([2., 0., 0.]));
    assert_eq!(out[1].1, point([1., 0., 0.]));
    let out = solve(K::CurveEvaluateLength, &[curve, n(2.)], MatchMode::Longest, None, &|| false).unwrap();
    let Value::Point(p) = &out[0].1.branches[&vec![0]][0] else { panic!("point expected") };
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
    assert!(solve(K::PointComponent, &[point([1., 2., 3.])], MatchMode::Longest, None, &|| true).is_err());
    assert!(solve(K::PointComponent, &[point([1., 2., 3.]), n(1.)], MatchMode::Longest, None, &|| false).is_err());
    assert!(solve(K::Number, &[n(1.)], MatchMode::Longest, None, &|| false).is_err());
}
