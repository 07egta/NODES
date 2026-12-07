//! Independent public-node contracts; no production helper as an oracle.
use nodes::gh_gaps2;
use nodes::math_nodes;
use nodes::model::{NodeKind as K, Value};

fn points(values: &[[f64; 3]]) -> Vec<Value> {
    values.iter().copied().map(Value::Point).collect()
}

fn cull(values: &[[f64; 3]], tolerance: f64) -> Result<Vec<Value>, String> {
    gh_gaps2::run_list(
        K::PointCullDuplicates,
        &[&points(values), &[Value::Number(tolerance)]],
        &|| false,
    )
}

#[test]
fn leave_one_preserves_first_points_and_input_order_across_cell_boundaries() {
    let input = [
        [2., 0., 0.],
        [-1.25, 0., 0.],
        [1.75, 0., 0.],
        [-1., 0., 0.],
        [2., 0., 0.],
    ];
    assert_eq!(cull(&input, 0.25), Ok(points(&input[..2])));
}

#[test]
fn distance_is_euclidean_and_inclusive_at_an_exact_boundary() {
    let input = [[0., 0., 0.], [3., 4., 0.], [0., 0., 6.], [0., 0., 11.]];
    assert_eq!(
        cull(&input, 5.),
        Ok(points(&[[0., 0., 0.], [0., 0., 6.]]))
    );
    assert_eq!(
        cull(&[[0., 0., 0.], [3., 4., 0.]], 4.),
        Ok(points(&[[0., 0., 0.], [3., 4., 0.]]))
    );
}

#[test]
fn retained_representatives_not_discarded_points_define_nodelocal_groups() {
    // This is the existing NODES greedy policy, not a claim about GH chaining.
    assert_eq!(
        cull(&[[0., 0., 0.], [0.75, 0., 0.], [1.5, 0., 0.]], 1.),
        Ok(points(&[[0., 0., 0.], [1.5, 0., 0.]]))
    );
}

#[test]
fn tiny_tolerance_with_large_coordinates_does_not_overflow_cell_indices() {
    let input = [
        [1e9, 0., 0.],
        [-1e9, 0., 0.],
        [1e9, 0., 0.],
        [0., 0., 0.],
        [-1e9, 0., 0.],
        [2e-200, 0., 0.],
        [0.5e-200, 0., 0.],
    ];
    assert_eq!(
        cull(&input, 1e-200),
        Ok(points(&[
            [1e9, 0., 0.],
            [-1e9, 0., 0.],
            [0., 0., 0.],
            [2e-200, 0., 0.],
        ]))
    );
}

#[test]
fn subnormal_diagonal_is_not_equal_to_one_axis_tolerance() {
    let unit = f64::from_bits(1);
    let input = [[0., 0., 0.], [unit, unit, 0.], [unit, 0., 0.]];
    assert_eq!(cull(&input, unit), Ok(points(&input[..2])));
}

#[test]
fn empty_invalid_and_extreme_tolerances() {
    assert_eq!(cull(&[], 0.1), Ok(Vec::new()));
    let input = [[-1e9, -1e9, -1e9], [1e9, 1e9, 1e9]];
    assert_eq!(cull(&input, f64::MAX), Ok(points(&input[..1])));
    for invalid in [0., -0.1, f64::NAN, f64::INFINITY] {
        assert!(cull(&input, invalid).is_err());
    }
    assert!(cull(&[[f64::NAN, 0., 0.]], 0.1).is_err());
    assert!(cull(&[[1e10, 0., 0.]], 0.1).is_err());
    assert!(
        gh_gaps2::run_list(
            K::PointCullDuplicates,
            &[&[Value::Number(1.)], &[Value::Number(0.1)]],
            &|| false,
        )
        .is_err()
    );
}

#[test]
fn create_set_exact_values_are_distinct_from_distance_culling() {
    // Create Set has no tolerance input. The exact comparison and initial
    // occurrence ordering are the currently documented NODES policy.
    let input = vec![
        Value::Number(3.),
        Value::Point([0., 0., 0.]),
        Value::Number(1.),
        Value::Point([0.0005, 0., 0.]),
        Value::Number(3.),
        Value::Point([0., 0., 0.]),
        Value::Number(1.0005),
    ];
    assert_eq!(
        math_nodes::run_list(K::CreateSet, &[&input], &|| false),
        Ok(vec![
            Value::Number(3.),
            Value::Point([0., 0., 0.]),
            Value::Number(1.),
            Value::Point([0.0005, 0., 0.]),
            Value::Number(1.0005),
        ])
    );
    assert_eq!(
        cull(&[[0., 0., 0.], [0.0005, 0., 0.]], 0.001),
        Ok(points(&[[0., 0., 0.]]))
    );
    assert_eq!(
        math_nodes::run_list(K::CreateSet, &[&[]], &|| false),
        Ok(Vec::new())
    );
}

#[test]
fn point_culling_respects_cancellation() {
    let values = points(&[[0., 0., 0.], [1., 0., 0.]]);
    assert!(
        gh_gaps2::run_list(
            K::PointCullDuplicates,
            &[&values, &[Value::Number(0.1)]],
            &|| true,
        )
        .is_err()
    );
}
