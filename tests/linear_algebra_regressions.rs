//! Analytic solutions and inverse identities across extreme row scales.
//! These are finite-precision tests, not an arbitrary-conditioning guarantee.
use nodes::engine::Evaluator;
use nodes::math_nodes;
use nodes::model::{Graph, NodeKind, Value};
use std::cell::Cell;

fn solve_with(
    matrix: &[f64],
    rhs: &[f64],
    size: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    let matrix: Vec<_> = matrix.iter().copied().map(Value::Number).collect();
    let rhs: Vec<_> = rhs.iter().copied().map(Value::Number).collect();
    let size = [Value::Number(size as f64)];
    math_nodes::run_list(NodeKind::LinearSolve, &[&matrix, &rhs, &size], stop)?
        .iter()
        .map(Value::number)
        .collect()
}

fn solve(matrix: &[f64], rhs: &[f64], size: usize) -> Result<Vec<f64>, String> {
    solve_with(matrix, rhs, size, &|| false)
}

fn inverse(matrix: &[f64], size: usize) -> Result<Vec<f64>, String> {
    let matrix: Vec<_> = matrix.iter().copied().map(Value::Number).collect();
    let size = [Value::Number(size as f64)];
    math_nodes::run_list(NodeKind::MatrixInverse, &[&matrix, &size], &|| false)?
        .iter()
        .map(Value::number)
        .collect()
}

fn close(actual: f64, expected: f64) {
    assert!(actual.is_finite(), "nonfinite result {actual}");
    if expected == 0.0 {
        assert!(actual.abs() <= 2e-14, "{actual:e} != zero");
    } else {
        assert!(
            (actual / expected - 1.0).abs() <= 2e-14,
            "{actual:e} != {expected:e}"
        );
    }
}

#[test]
fn large_well_conditioned_rows_do_not_overflow_during_elimination() {
    // A is 1e308 times a 2x2 Hadamard matrix: its 2-norm condition number is one.
    // The former raw second-row subtraction formed -2e308 and rejected both
    // operations despite their finite, analytically known answers.
    let a = [1e308, 1e308, 1e308, -1e308];
    let solution = solve(&a, &[1e308, 0.0], 2).unwrap();
    assert_eq!(solution, vec![0.5, 0.5]);
    let inverted = inverse(&a, 2).unwrap();
    for (&actual, expected) in inverted.iter().zip([5e-309, 5e-309, 5e-309, -5e-309]) {
        close(actual, expected);
    }
    // Independent inverse identity, with each product about one half.
    for row in 0..2 {
        for column in 0..2 {
            let value = a[row * 2] * inverted[column] + a[row * 2 + 1] * inverted[2 + column];
            close(value, f64::from(row == column));
        }
    }
}

#[test]
fn row_scale_and_pivot_swaps_preserve_known_solutions() {
    // The unscaled system is [[4,7],[2,6]] * [2,-1] = [1,-2].
    for (left, right) in [(1.0, 1.0), (1e300, 1e-300), (1e-300, 1e300)] {
        let result = solve(
            &[4.0 * left, 7.0 * left, 2.0 * right, 6.0 * right],
            &[left, -2.0 * right],
            2,
        )
        .unwrap();
        close(result[0], 2.0);
        close(result[1], -1.0);
    }
    let swapped = solve(&[0.0, 1e308, 1e-308, 1e-308], &[1e308, 3e-308], 2).unwrap();
    close(swapped[0], 2.0);
    close(swapped[1], 1.0);

    let tiny = f64::from_bits(1);
    assert_eq!(
        solve(&[tiny, 0.0, 0.0, 2.0 * tiny], &[tiny, 4.0 * tiny], 2).unwrap(),
        vec![1.0, 2.0],
        "subnormal diagonal scales must not be multiplied by overflowing reciprocals"
    );
}

#[test]
fn scaling_neither_overflows_small_rows_nor_erases_meaningful_right_hand_sides() {
    // Unconditionally normalizing the second row would form 2/1e-308 = infinity.
    // Leaving it unchanged permits the second pivot 2e-308 and finite solution.
    let large = solve(&[1.0, -1.0, 1e-308, 1e-308], &[0.0, 2.0], 2).unwrap();
    close(large[0], 1e308);
    close(large[1], 1e308);

    // Normalizing the first row by 1e308 would erase its nonzero RHS, yet the
    // original pivot 2e296 produces the smallest representable positive answer.
    let tiny = solve(&[2e296, 1e308, 0.0, 1e308], &[1e-27, 0.0], 2).unwrap();
    assert_eq!(tiny[0].to_bits(), 1);
    assert_eq!(tiny[1], 0.0);

    // A nonzero normalized RHS is not sufficient: 1e-15/1e308 rounds to a
    // two-unit subnormal, changing the answer by about 1.2 percent. Retaining
    // this row's original scale avoids that precision regression.
    let subnormal = solve(&[2e296, 1e308, 0.0, 1e308], &[1e-15, 0.0], 2).unwrap();
    close(subnormal[0], 5e-312);
    assert_eq!(subnormal[1], 0.0);
}

#[test]
fn singular_unstable_and_unrepresentable_systems_remain_explicit_errors() {
    for matrix in [
        [1.0, 2.0, 2.0, 4.0],
        [1e308, 1e308, 1e-308, 1e-308],
        [0.0, 0.0, 1.0, 1.0],
    ] {
        assert!(solve(&matrix, &[1.0, 1.0], 2).is_err());
        assert!(inverse(&matrix, 2).is_err());
    }
    // Preserve the existing relative 1e-12 pivot rejection policy.
    assert!(solve(&[1.0, 1.0, 1.0, 1.0 + 1e-13], &[2.0, 2.0], 2).is_err());
    assert!(inverse(&[f64::from_bits(1)], 1).is_err());
    assert!(solve(&[f64::MIN_POSITIVE], &[f64::MAX], 1).is_err());
    assert!(solve(&[f64::NAN], &[1.0], 1).is_err());
    assert!(solve(&[1.0], &[f64::INFINITY], 1).is_err());
    assert!(solve(&[1.0, 2.0], &[1.0], 1).is_err());
}

#[test]
fn matrix_normalization_and_elimination_are_cooperatively_cancellable() {
    let size = 16;
    let mut matrix = vec![0.; size * size];
    for i in 0..size {
        matrix[i * size + i] = 1e300;
    }
    let rhs = vec![1e300; size];
    assert!(solve_with(&matrix, &rhs, size, &|| true).is_err());
    let calls = Cell::new(0);
    let result = solve_with(&matrix, &rhs, size, &|| {
        calls.set(calls.get() + 1);
        calls.get() == size + 3
    });
    assert!(result.is_err());
    assert_eq!(
        calls.get(),
        size + 3,
        "stop after normalization and the first pivot"
    );
    assert_eq!(solve(&matrix, &rhs, size).unwrap(), vec![1.; size]);
}

#[test]
fn full_graph_matrix_nodes_return_finite_results_and_reuse_their_cache() {
    let mut graph = Graph::default();
    let matrix = graph.add(NodeKind::Script, [0.; 2]).unwrap();
    graph.node_mut(matrix).unwrap().script = "[1.0e308, 1.0e308, 1.0e308, -1.0e308]".into();
    let rhs = graph.add(NodeKind::Script, [0., 100.]).unwrap();
    graph.node_mut(rhs).unwrap().script = "[1.0e308, 0.0]".into();
    let solution = graph.add(NodeKind::LinearSolve, [200., 0.]).unwrap();
    let inverted = graph.add(NodeKind::MatrixInverse, [200., 100.]).unwrap();
    graph.connect(matrix, solution, "matrix").unwrap();
    graph.connect(rhs, solution, "rhs").unwrap();
    graph.connect(matrix, inverted, "matrix").unwrap();
    graph.validate().unwrap();
    let mut evaluator = Evaluator::default();
    let evaluated = evaluator.evaluate(&graph, &|| false);
    for (id, expected) in [
        (solution, vec![0.5, 0.5]),
        (inverted, vec![5e-309, 5e-309, 5e-309, -5e-309]),
    ] {
        let output = evaluated.outputs[&id].as_ref().unwrap();
        assert_eq!(output.branches.len(), 1);
        let actual = &output.branches[&vec![0]];
        assert_eq!(actual.len(), expected.len());
        for (value, expected) in actual.iter().zip(expected) {
            close(value.number().unwrap(), expected);
        }
    }
    let cached = evaluator.evaluate(&graph, &|| false);
    assert_eq!(cached.outputs, evaluated.outputs);
    assert_eq!(cached.cached, 4);
    assert_eq!(cached.computed, 0);
}

/// Regression tests moved from affine_noisy_row.rs.
mod affine_noisy_row {
    // Allowed last-row roundoff in an affine placement must not warp a real B-rep.
    use solidcraft_geom::Vec3;
    use solidcraft_kernel::{KernelError, box_solid, place_matrix, transform_matrix};

    const CLEAN: [[f64; 4]; 4] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 13.0, 0.0, 1.0],
    ];

    #[test]
    fn accepted_affine_noise_does_not_move_the_copy_off_its_position() {
        let a = Vec3::new(950_272.0, 3.0, 5.0);
        let b = a + Vec3::new(2.0, 3.0, 4.0);
        let source = box_solid(a, b).unwrap();
        let mut noisy = CLEAN;
        noisy[0][3] = 5e-13;
        noisy[1][3] = -2e-13;
        noisy[2][3] = 3e-13;
        noisy[3][3] += 5e-13;
        let tess = source.tessellate(0.01).unwrap();
        let mesh = solidcraft_kernel::mesh_body(&tess.positions, &tess.triangles).unwrap();
        assert!(mesh.is_mesh());
        for transform in [transform_matrix, place_matrix] {
            let reference = transform(&source, CLEAN).unwrap().outline_bounds();
            let body = transform(&source, noisy).unwrap();
            let bbox = body.outline_bounds();
            assert!(
                (bbox.min - reference.min).len() < 1e-9 && (bbox.max - reference.max).len() < 1e-9,
                "{bbox:?} versus affine {reference:?}"
            );
            let mesh_box = transform(&mesh, noisy).unwrap().outline_bounds();
            assert!(
                (mesh_box.min - reference.min).len() < 1e-9
                    && (mesh_box.max - reference.max).len() < 1e-9
            );
            let volume = solidcraft_kernel::measure(&body).unwrap().volume;
            assert!((volume - 24.0).abs() < 1e-7, "volume {volume}");
        }
    }

    #[test]
    fn real_perspective_and_singular_matrices_are_still_rejected() {
        let source = box_solid(Vec3::ZERO, Vec3::new(2.0, 3.0, 4.0)).unwrap();
        let mut perspective = CLEAN;
        perspective[0][3] = 2e-12;
        let mut flat = CLEAN;
        flat[2][2] = 0.0;
        let mut bad_weight = CLEAN;
        bad_weight[3][3] += 2e-12;
        for m in [perspective, flat, bad_weight] {
            assert!(matches!(
                transform_matrix(&source, m),
                Err(KernelError::Invalid(_))
            ));
        }
    }
}
