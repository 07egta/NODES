//! Independent answers for the legacy list aggregates, including branch use.
use nodes::{
    data_tree_nodes,
    engine::Evaluator,
    model::{Graph, MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind, Value},
    persistence::{self, Project},
};

fn aggregate(kind: NodeKind, data: &[f64]) -> Result<f64, String> {
    let values: Vec<_> = data.iter().copied().map(Value::Number).collect();
    let result =
        data_tree_nodes::run_list(kind, &[&values], MAX_ITEMS, MAX_TOTAL_WEIGHT, &|| false)?;
    assert_eq!(result.len(), 1);
    result[0].number()
}

#[test]
fn mass_sum_keeps_small_terms_through_cancellation() {
    for data in [[1e16, 1.0, -1e16], [1e16, -1e16, 1.0], [1.0, 1e16, -1e16]] {
        assert_eq!(aggregate(NodeKind::MassAddition, &data).unwrap(), 1.0);
    }
}

#[test]
fn mass_sum_allows_finite_results_after_large_intermediates() {
    assert_eq!(
        aggregate(NodeKind::MassAddition, &[f64::MAX, f64::MAX, -f64::MAX]).unwrap(),
        f64::MAX,
    );
    assert!(aggregate(NodeKind::MassAddition, &[f64::MAX, f64::MAX]).is_err());
}

#[test]
fn mass_product_keeps_an_exact_binary_exponent_until_the_end() {
    let large = 2.0_f64.powi(1000);
    let small = 2.0_f64.powi(-1000);
    for data in [[large, large, small, small], [small, small, large, large]] {
        assert_eq!(aggregate(NodeKind::MassMultiplication, &data).unwrap(), 1.0);
    }
}

#[test]
fn mass_product_handles_zero_sign_subnormals_and_true_range_loss() {
    assert_eq!(
        aggregate(NodeKind::MassMultiplication, &[f64::MAX, f64::MAX, 0.0]).unwrap(),
        0.0
    );
    let tiny = f64::from_bits(1);
    assert_eq!(
        aggregate(NodeKind::MassMultiplication, &[tiny, 2.0])
            .unwrap()
            .to_bits(),
        2
    );
    assert!(
        aggregate(NodeKind::MassMultiplication, &[-0.0, 2.0])
            .unwrap()
            .is_sign_negative()
    );
    assert!(aggregate(NodeKind::MassMultiplication, &[tiny, 0.5]).is_err());
    assert!(aggregate(NodeKind::MassMultiplication, &[f64::MAX, 2.0]).is_err());
}

#[test]
fn aggregate_empty_invalid_and_budget_contracts_remain_explicit() {
    assert_eq!(aggregate(NodeKind::MassAddition, &[]).unwrap(), 0.0);
    assert_eq!(aggregate(NodeKind::MassMultiplication, &[]).unwrap(), 1.0);
    for kind in [NodeKind::MassAddition, NodeKind::MassMultiplication] {
        assert!(aggregate(kind, &[f64::NAN]).is_err());
        assert!(aggregate(kind, &[f64::INFINITY, 0.0]).is_err());
        let values = [Value::Number(2.0)];
        assert!(
            data_tree_nodes::run_list(kind, &[&values], 0, MAX_TOTAL_WEIGHT, &|| false).is_err()
        );
        assert!(data_tree_nodes::run_list(kind, &[&values], MAX_ITEMS, 0, &|| false).is_err());
        assert!(
            data_tree_nodes::run_list(kind, &[&values], MAX_ITEMS, MAX_TOTAL_WEIGHT, &|| true)
                .is_err()
        );
    }
}

#[test]
fn graph_aggregation_preserves_branches_cache_and_serialized_parameters() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Script, [0.0, 0.0]).unwrap();
    graph.node_mut(source).unwrap().script = "[1.0e16, 1.0, -1.0e16, 2.0, 3.0, 4.0]".into();
    let partition = graph.add(NodeKind::PartitionList, [100.0, 0.0]).unwrap();
    let partition_spec = NodeKind::PartitionList.spec();
    graph
        .node_mut(partition)
        .unwrap()
        .params
        .insert(partition_spec.inputs[1].key.into(), 3.0);
    graph
        .connect(source, partition, partition_spec.inputs[0].key)
        .unwrap();
    let sum = graph.add(NodeKind::MassAddition, [200.0, 0.0]).unwrap();
    let key = NodeKind::MassAddition.spec().inputs[0].key;
    graph.connect(partition, sum, key).unwrap();
    let mut evaluator = Evaluator::default();
    let first = evaluator.evaluate(&graph, &|| false);
    let result = first.outputs[&sum].as_ref().unwrap();
    let numbers: Vec<_> = result
        .branches
        .values()
        .flatten()
        .map(|v| v.number().unwrap())
        .collect();
    assert_eq!(numbers, vec![1.0, 9.0]);
    assert_eq!(
        result.branches.keys().cloned().collect::<Vec<_>>(),
        vec![vec![0, 0], vec![0, 1]]
    );
    let project = Project::new("Branch sums", graph);
    let text = serde_json::to_vec(&project).unwrap();
    let loaded = persistence::decode_project(&text).unwrap();
    let second = evaluator.evaluate(&loaded.graph, &|| false);
    assert_eq!(&second.outputs[&sum], &first.outputs[&sum]);
    assert_eq!(second.computed, 0);
}

/// Regression tests moved from weighted_uniform_tiny_graph.rs.
mod weighted_uniform_tiny_graph {
    use nodes::engine::Evaluator;
    use nodes::model::Value;
    use nodes::persistence;

    #[test]
    fn saved_identically_weighted_branch_returns_the_arithmetic_mean() {
        let mut project =
            persistence::decode_project(include_bytes!("fixtures/weighted-uniform-tiny.morph"))
                .unwrap();
        let expected = vec![Value::Number(3. * 2_f64.powi(-801))];
        let mut evaluator = Evaluator::default();
        for (step, control) in [(0., 4.), (2., 5.)] {
            project
                .graph
                .node_mut(5)
                .unwrap()
                .params
                .insert("step".into(), step);
            let reopened =
                persistence::decode_project(&serde_json::to_vec(&project).unwrap()).unwrap();
            let evaluation = evaluator.evaluate(&reopened.graph, &|| false);
            let result = evaluation.outputs[&8].as_ref().unwrap();
            assert_eq!(result.branches.len(), 2);
            assert_eq!(result.branches[&vec![0, 0]], expected);
            assert_eq!(result.branches[&vec![1, 0]], vec![Value::Number(control)]);
        }
    }
}

/// Grasshopper public-component contract fixtures for scalar extrema and Clamp.
/// The public index identifies Min/Max as two-item extrema, Bounds as a list
/// domain, and Larger/Smaller as inclusive comparisons. Unspecified edge cases
/// are recorded as explicit NODES policies rather than runtime-parity claims.
mod scalar_extrema_compatibility {
    use nodes::{
        engine::Evaluator,
        gh_maths, gh_nodes, math_nodes,
        model::{Graph, NodeKind, Value},
    };

    fn graph_pair(kind: NodeKind, left: f64, right: f64) -> Result<Vec<Value>, String> {
        let mut graph = Graph::default();
        let left_id = graph.add(NodeKind::Number, [0.0, 0.0])?;
        let right_id = graph.add(NodeKind::Number, [0.0, 0.0])?;
        graph
            .node_mut(left_id)
            .ok_or_else(|| "left number node disappeared".to_string())?
            .params
            .insert("value".into(), left);
        graph
            .node_mut(right_id)
            .ok_or_else(|| "right number node disappeared".to_string())?
            .params
            .insert("value".into(), right);
        let output_id = graph.add(kind, [160.0, 0.0])?;
        graph.connect(left_id, output_id, "a")?;
        graph.connect(right_id, output_id, "b")?;

        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        match evaluation.outputs.get(&output_id) {
            Some(Ok(tree)) => tree
                .branches
                .get(&vec![0])
                .cloned()
                .ok_or_else(|| "scalar output branch is missing".to_string()),
            Some(Err(error)) => Err(error.clone()),
            None => Err("scalar output is missing".into()),
        }
    }

    fn graph_default(kind: NodeKind) -> Result<Vec<Value>, String> {
        let mut graph = Graph::default();
        let output_id = graph.add(kind, [0.0, 0.0])?;
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        match evaluation.outputs.get(&output_id) {
            Some(Ok(tree)) => tree
                .branches
                .get(&vec![0])
                .cloned()
                .ok_or_else(|| "scalar output branch is missing".to_string()),
            Some(Err(error)) => Err(error.clone()),
            None => Err("scalar output is missing".into()),
        }
    }

    fn values(data: &[f64]) -> Vec<Value> {
        data.iter().copied().map(Value::Number).collect()
    }

    fn numbers(data: &[Value]) -> Vec<f64> {
        data.iter().map(|value| value.number().unwrap()).collect()
    }

    fn bits(data: &[Value]) -> Vec<u64> {
        data.iter()
            .map(|value| value.number().unwrap().to_bits())
            .collect()
    }

    fn comparison(kind: NodeKind, data: &[f64]) -> Result<Vec<Value>, String> {
        let owned = values(data);
        let refs: Vec<&Value> = owned.iter().collect();
        gh_maths::run_item(kind, &refs, &|| false)
    }

    fn clamp(data: &[f64]) -> Result<f64, String> {
        let owned = values(data);
        let refs: Vec<&Value> = owned.iter().collect();
        let output = math_nodes::run_item(NodeKind::Clamp, &refs, &|| false)?;
        if output.len() != 1 {
            return Err("Clamp must return exactly one scalar".into());
        }
        output[0].number()
    }

    fn bounds(kind: NodeKind, data: &[f64]) -> Result<Vec<Value>, String> {
        let owned = values(data);
        match kind {
            NodeKind::Bounds => gh_nodes::run_list(kind, &[&owned], &|| false),
            NodeKind::MathBounds => gh_maths::run_list(kind, &[&owned], &|| false),
            _ => Err("not a Bounds node".into()),
        }
    }

    #[test]
    fn min_max_are_two_input_extrema_and_preserve_ieee_ties() {
        use NodeKind::{Max, Min};

        assert_eq!(numbers(&graph_pair(Min, 7.0, 7.0).unwrap()), vec![7.0]);
        assert_eq!(numbers(&graph_pair(Max, 7.0, 7.0).unwrap()), vec![7.0]);
        assert_eq!(numbers(&graph_default(Min).unwrap()), vec![0.0]);
        assert_eq!(numbers(&graph_default(Max).unwrap()), vec![10.0]);
        // The extreme values the Number source and the Min/Max ports accept.
        // Values outside the existing ±1e6 port range are rejected upstream.
        assert_eq!(numbers(&graph_pair(Min, 1e6, -1e6).unwrap()), vec![-1e6]);
        assert_eq!(numbers(&graph_pair(Max, 1e6, -1e6).unwrap()), vec![1e6]);
        assert!(graph_pair(Min, f64::MAX, -f64::MAX).is_err());

        // IEEE min/max distinguish the extrema of signed zero consistently.
        assert_eq!(
            bits(&graph_pair(Min, -0.0, 0.0).unwrap()),
            vec![(-0.0_f64).to_bits()]
        );
        assert_eq!(
            bits(&graph_pair(Max, -0.0, 0.0).unwrap()),
            vec![0.0_f64.to_bits()]
        );
    }

    #[test]
    fn min_max_reject_non_finite_inputs_instead_of_returning_plausible_extrema() {
        use NodeKind::{Max, Min};

        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(graph_pair(Min, invalid, 1.0).is_err());
            assert!(graph_pair(Max, 1.0, invalid).is_err());
        }
    }

    #[test]
    fn both_bounds_nodes_have_consistent_empty_singleton_and_extreme_contracts() {
        use NodeKind::{Bounds, MathBounds};

        for kind in [Bounds, MathBounds] {
            assert!(bounds(kind, &[]).unwrap().is_empty());
            assert_eq!(numbers(&bounds(kind, &[4.0]).unwrap()), vec![4.0, 4.0]);
            assert_eq!(
                numbers(&bounds(kind, &[4.0, 4.0, 4.0]).unwrap()),
                vec![4.0, 4.0]
            );
            assert_eq!(
                numbers(&bounds(kind, &[3.0, -2.0, 8.0, 1.0]).unwrap()),
                vec![-2.0, 8.0]
            );
            assert_eq!(
                numbers(&bounds(kind, &[f64::MAX, -f64::MAX]).unwrap()),
                vec![-f64::MAX, f64::MAX]
            );
            assert_eq!(
                bits(&bounds(kind, &[-0.0, 0.0]).unwrap()),
                vec![(-0.0_f64).to_bits(), 0.0_f64.to_bits()]
            );

            for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                assert!(bounds(kind, &[1.0, invalid]).is_err());
            }
        }
    }

    #[test]
    fn grasshopper_larger_smaller_comparisons_are_inclusive_and_exact() {
        use NodeKind::{MathLargerOrEqual, MathNotEqual, MathSmallerOrEqual};

        assert_eq!(
            numbers(&comparison(MathLargerOrEqual, &[3.0, 3.0]).unwrap()),
            vec![1.0]
        );
        assert_eq!(
            numbers(&comparison(MathLargerOrEqual, &[2.0, 3.0]).unwrap()),
            vec![0.0]
        );
        assert_eq!(
            numbers(&comparison(MathSmallerOrEqual, &[3.0, 3.0]).unwrap()),
            vec![1.0]
        );
        assert_eq!(
            numbers(&comparison(MathSmallerOrEqual, &[4.0, 3.0]).unwrap()),
            vec![0.0]
        );
        assert_eq!(
            numbers(&comparison(MathNotEqual, &[3.0, 3.0]).unwrap()),
            vec![0.0]
        );
        assert_eq!(
            numbers(&comparison(MathNotEqual, &[3.0, 4.0]).unwrap()),
            vec![1.0]
        );

        assert_eq!(
            numbers(&comparison(MathLargerOrEqual, &[-0.0, 0.0]).unwrap()),
            vec![1.0]
        );
        assert_eq!(
            numbers(&comparison(MathSmallerOrEqual, &[-0.0, 0.0]).unwrap()),
            vec![1.0]
        );
        assert_eq!(
            numbers(&comparison(MathNotEqual, &[-0.0, 0.0]).unwrap()),
            vec![0.0]
        );

        for kind in [MathLargerOrEqual, MathSmallerOrEqual, MathNotEqual] {
            assert!(comparison(kind, &[]).is_err());
            for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                assert!(comparison(kind, &[invalid, 0.0]).is_err());
            }
        }
    }

    #[test]
    fn clamp_normalizes_reversed_endpoints_and_handles_collapsed_domains() {
        assert_eq!(clamp(&[99.0, -2.0, 5.0]).unwrap(), 5.0);
        assert_eq!(clamp(&[-99.0, -2.0, 5.0]).unwrap(), -2.0);
        assert_eq!(clamp(&[3.0, 5.0, -2.0]).unwrap(), 3.0);
        assert_eq!(clamp(&[99.0, 5.0, -2.0]).unwrap(), 5.0);
        assert_eq!(clamp(&[-99.0, 5.0, -2.0]).unwrap(), -2.0);
        assert_eq!(clamp(&[99.0, 5.0, 5.0]).unwrap(), 5.0);
        assert!(clamp(&[]).is_err());

        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(clamp(&[invalid, -1.0, 1.0]).is_err());
            assert!(clamp(&[0.0, invalid, 1.0]).is_err());
            assert!(clamp(&[0.0, -1.0, invalid]).is_err());
        }
    }
}

/// Regression tests moved from prefix_product_recovery_graph.rs.
mod prefix_product_recovery_graph {
    use nodes::engine::Evaluator;
    use nodes::model::Value;
    use nodes::persistence;

    #[test]
    fn saved_cumulative_products_recover_after_a_zero_rounded_prefix() {
        let project =
            persistence::decode_project(include_bytes!("fixtures/prefix-product-recovery.morph"))
                .unwrap();
        let reopened = persistence::decode_project(&serde_json::to_vec(&project).unwrap()).unwrap();
        let evaluation = Evaluator::default().evaluate(&reopened.graph, &|| false);
        let result = evaluation.outputs[&7].as_ref().unwrap();
        let small = 2_f64.powi(-700);
        let values = |numbers: [f64; 3]| numbers.map(Value::Number).to_vec();
        assert_eq!(result.branches.len(), 2);
        assert_eq!(result.branches[&vec![0, 0]], values([small, 0., small]));
        assert_eq!(result.branches[&vec![1, 0]], values([small, 1., small]));
    }
}

#[cfg(test)]
mod prefix_sum_graph {
    use nodes::{
        engine::Evaluator,
        gh_maths::run_list,
        model::{Graph, NodeKind, Tree, Value},
        persistence::{Project, decode_project},
    };

    fn vals(numbers: &[f64]) -> Vec<Value> {
        numbers.iter().copied().map(Value::Number).collect()
    }

    #[test]
    fn cumulative_sum_last_item_matches_sum_after_save_reload() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let prefix = graph.add(NodeKind::MathMassAddition, [0.; 2]).unwrap();
        let total = graph.add(NodeKind::MassAddition, [0.; 2]).unwrap();
        graph
            .bake_node(
                source,
                &Tree {
                    branches: [
                        (vec![2, 3], vals(&[1e16, 1., -1e16])),
                        (vec![4], vals(&[-1e16, 1., 1e16])),
                        (vec![7], vals(&[1., 3., -2.0])),
                        (vec![8, 1], vec![]),
                    ]
                    .into(),
                },
            )
            .unwrap();
        graph
            .connect(
                source,
                prefix,
                NodeKind::MathMassAddition.spec().inputs[0].key,
            )
            .unwrap();
        graph
            .connect(source, total, NodeKind::MassAddition.spec().inputs[0].key)
            .unwrap();
        let bytes =
            serde_json::to_vec(&Project::new("cumulative sum branch order", graph)).unwrap();
        let graph = decode_project(&bytes).unwrap().graph;
        let result = Evaluator::default().evaluate(&graph, &|| false);
        let output = result.outputs[&prefix].as_ref().unwrap();
        assert_eq!(
            *output,
            Tree {
                branches: [
                    (vec![2, 3], vals(&[1e16, 1e16, 1.])),
                    (vec![4], vals(&[-1e16, -1e16, 1.])),
                    (vec![7], vals(&[1., 4., 2.])),
                    (vec![8, 1], vec![]),
                ]
                .into(),
            }
        );
        let sums = result.outputs[&total].as_ref().unwrap();
        for path in [&[2, 3][..], &[4], &[7]] {
            assert_eq!(output.branches[path].last(), sums.branches[path].first());
        }
    }

    #[test]
    fn cumulative_sum_preserves_subnormals_and_rejects_an_unrepresentable_prefix() {
        let min = f64::from_bits(1);
        let input = vals(&[1., min, -1.]);
        let output = run_list(NodeKind::MathMassAddition, &[&input], &|| false).unwrap();
        assert_eq!(output[2].number().unwrap().to_bits(), 1);
        let max = f64::MAX;
        let overflow = vals(&[max, max, -max]);
        assert!(run_list(NodeKind::MathMassAddition, &[&overflow], &|| false).is_err());
        assert!(run_list(NodeKind::MathMassAddition, &[&vals(&[f64::NAN])], &|| false).is_err());
        assert_eq!(
            run_list(NodeKind::MathMassAddition, &[&[]], &|| false),
            Ok(vec![])
        );
    }

    #[test]
    fn cumulative_sum_can_stop_midbranch() {
        use std::cell::Cell;
        let polls = Cell::new(0);
        let data = vec![Value::Number(1.); 128];
        let result = run_list(NodeKind::MathMassAddition, &[&data], &|| {
            polls.set(polls.get() + 1);
            polls.get() >= 12
        });
        assert!(result.is_err());
        assert!(polls.get() >= 12);
    }
}

/// Deterministic xorshift stream: every randomized case replays from the same seed.
struct Seeded(u64);

impl Seeded {
    fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }
}

fn shuffle<T>(rng: &mut Seeded, items: &mut [T]) {
    for i in (1..items.len()).rev() {
        let j = rng.below(i as u64 + 1) as usize;
        items.swap(i, j);
    }
}

#[test]
fn seeded_integer_sums_equal_the_exact_oracle_in_any_order() {
    let mut rng = Seeded(0x9E37_79B9_7F4A_7C15);
    for case in 0..256 {
        let len = rng.below(65) as usize;
        let mut data: Vec<f64> = (0..len)
            .map(|_| (rng.below(2_000_001) as i64 - 1_000_000) as f64)
            .collect();
        let exact: i64 = data.iter().map(|v| *v as i64).sum();
        assert_eq!(
            aggregate(NodeKind::MassAddition, &data).unwrap(),
            exact as f64,
            "case {case} in order"
        );
        shuffle(&mut rng, &mut data);
        assert_eq!(
            aggregate(NodeKind::MassAddition, &data).unwrap(),
            exact as f64,
            "case {case} shuffled"
        );
    }
}

#[test]
fn seeded_cancelling_pairs_leave_only_the_unpaired_term() {
    let mut rng = Seeded(0xD1B5_4A32_D192_ED03);
    for case in 0..256 {
        let mut data = Vec::new();
        for _ in 0..rng.below(32) {
            let v = (rng.below(2_000_001) as i64 - 1_000_000) as f64;
            data.push(v);
            data.push(-v);
        }
        let lone = (rng.below(2_000_001) as i64 - 1_000_000) as f64;
        data.push(lone);
        shuffle(&mut rng, &mut data);
        assert_eq!(
            aggregate(NodeKind::MassAddition, &data).unwrap(),
            lone,
            "case {case}"
        );
    }
}

#[test]
fn seeded_power_of_two_products_match_the_exact_exponent_sum() {
    let mut rng = Seeded(0x2545_F491_4F6C_DD1D);
    for case in 0..256 {
        let len = rng.below(17) as usize;
        let mut data = Vec::with_capacity(len);
        let mut exponent: i32 = 0;
        let mut negative = false;
        for _ in 0..len {
            let e = rng.below(41) as i32 - 20;
            let sign = if rng.below(2) == 0 { 1.0 } else { -1.0 };
            negative ^= sign < 0.0;
            exponent += e;
            data.push(sign * 2.0_f64.powi(e));
        }
        shuffle(&mut rng, &mut data);
        let sign = if negative { -1.0 } else { 1.0 };
        let expected = sign * 2.0_f64.powi(exponent);
        assert_eq!(
            aggregate(NodeKind::MassMultiplication, &data).unwrap(),
            expected,
            "case {case}"
        );
    }
}
