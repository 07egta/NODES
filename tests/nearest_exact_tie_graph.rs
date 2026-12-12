use nodes::engine::Evaluator;
use nodes::gh_sets::run_list;
use nodes::model::{NodeKind, Value};
use nodes::persistence;

#[test]
fn saved_axis_permuted_point_tie_keeps_first_member_and_index() {
    let project =
        persistence::decode_project(include_bytes!("fixtures/nearest-stable-axis-tie.morph"))
            .unwrap();
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    assert_eq!(
        result.outputs[&4].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(0.)]
    );
    assert_eq!(
        result.outputs[&5].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Point([1., 1., 5.])]
    );
}

#[test]
fn exact_point_ties_survive_floating_range_limits_without_hiding_real_order() {
    let closest = |a: [f64; 3], b: [f64; 3], p: [f64; 3]| {
        run_list(
            NodeKind::SetClosestIndex,
            &[&[Value::Point(a), Value::Point(b)], &[Value::Point(p)]],
            &|| false,
        )
        .unwrap()
    };
    let tiny = f64::from_bits(1);
    assert_eq!(
        closest([tiny, 0., 0.], [0., tiny, 0.], [0.; 3]),
        [Value::Number(0.)]
    );
    let max = f64::MAX;
    assert_eq!(
        closest([max, 0., 0.], [0., max, 0.], [-max; 3]),
        [Value::Number(0.)]
    );
    assert_eq!(
        closest([1., 1., 5_f64.next_up()], [1., 5., 1.], [0.; 3]),
        [Value::Number(1.)]
    );
}

#[test]
fn exact_scalar_nearest_disambiguates_rounded_gaps_and_keeps_true_ties() {
    let edge = 2f64.powi(1023);
    let max = f64::MAX;
    let tiny = f64::from_bits(1);
    let cases = [
        ([1., 2.], edge, 1., 2.),
        ([-1e16, 1e16], 0.5, 1., 1e16),
        ([-max, -max / 2.], max, 1., -max / 2.),
        ([-tiny, tiny], 0., 0., -tiny),
    ];
    for (values, target, index, nearest) in cases {
        let values = values.map(Value::Number);
        let targets = [Value::Number(target)];
        let lists = [&values[..], &targets[..]];
        for (kind, expected) in [
            (NodeKind::SetClosestIndex, index),
            (NodeKind::SetClosestMember, nearest),
        ] {
            assert_eq!(
                run_list(kind, &lists, &|| false).unwrap(),
                [Value::Number(expected)]
            );
        }
    }
}

#[test]
fn scalar_nearest_can_be_cancelled_inside_one_candidate_scan() {
    let calls = std::cell::Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 4
    };
    let values = vec![Value::Number(1.); 1024];
    let targets = [Value::Number(0.)];
    assert!(run_list(NodeKind::SetClosestIndex, &[&values, &targets], &stop).is_err());
    assert_eq!(calls.get(), 4);
}

#[test]
fn saved_scalar_rounding_tie_selects_the_truly_closer_value() {
    let project =
        persistence::decode_project(include_bytes!("fixtures/nearest-scalar-rounded-tie.morph"))
            .unwrap();
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    for id in [4, 5] {
        assert_eq!(
            result.outputs[&id].as_ref().unwrap().branches[&vec![0]],
            [Value::Number(1.)]
        );
    }
}

#[test]
fn symmetric_scalar_midpoint_preserves_zero_and_selects_either_side() {
    let eps = 2_f64.powi(-55);
    for (pair, query, index) in [
        ([-1., 1.], -0., 0),
        ([1., -1.], 0., 0),
        ([-1., 1.], eps, 1),
        ([1., -1.], -eps, 1),
        ([-f64::MAX, f64::MAX], f64::from_bits(1), 1),
        ([f64::MAX, -f64::MAX], -f64::from_bits(1), 1),
    ] {
        let set = pair.map(Value::Number);
        let q = [Value::Number(query)];
        assert_eq!(
            run_list(NodeKind::SetClosestIndex, &[&set, &q], &|| false).unwrap(),
            [Value::Number(index as f64)]
        );
        assert_eq!(
            run_list(NodeKind::SetClosestMember, &[&set, &q], &|| false).unwrap(),
            [set[index].clone()]
        );
    }
}
