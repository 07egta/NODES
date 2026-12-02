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
