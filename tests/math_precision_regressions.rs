//! Independent numeric answers for representable spreads and extreme products.
use nodes::{
    math_nodes,
    model::{NodeKind, Value},
};

fn aggregate(kind: NodeKind, input: &[f64]) -> Result<f64, String> {
    let values: Vec<Value> = input.iter().copied().map(Value::Number).collect();
    let output = math_nodes::run_list(kind, &[&values], &|| false)?;
    output.first().ok_or("Expected one aggregate")?.number()
}
fn relative(actual: f64, expected: f64, tolerance: f64) {
    assert!(actual.is_finite());
    if expected == 0.0 {
        assert_eq!(actual, expected);
    } else {
        assert!(
            (actual / expected - 1.0).abs() <= tolerance,
            "{actual:e} != {expected:e}"
        );
    }
}

#[test]
fn population_variance_retains_small_spread_after_large_translation() {
    // For two numbers separated by 2, population variance is exactly 1.
    for input in [[0.0, 2.0], [1e16, 1e16 + 2.0], [-1e16, -1e16 + 2.0]] {
        relative(aggregate(NodeKind::Variance, &input).unwrap(), 1.0, 2e-15);
        relative(
            aggregate(NodeKind::StdDeviation, &input).unwrap(),
            1.0,
            2e-15,
        );
    }
    relative(
        aggregate(NodeKind::Variance, &[1e12, 1e12 + 1.0]).unwrap(),
        0.25,
        2e-15,
    );
    // Invariance under an exactly representable binary translation.
    let shifted = [-2.0, -1.0, 0.0, 1.0, 2.0].map(|x| x + 2.0_f64.powi(40));
    relative(aggregate(NodeKind::Variance, &shifted).unwrap(), 2.0, 2e-15);
    assert_eq!(aggregate(NodeKind::Variance, &[1e308; 3]).unwrap(), 0.0);
}

#[test]
fn population_spread_handles_opposite_extrema_without_intermediate_overflow() {
    relative(
        aggregate(NodeKind::StdDeviation, &[-f64::MAX, f64::MAX]).unwrap(),
        f64::MAX,
        2e-15,
    );
    relative(
        aggregate(NodeKind::Variance, &[-1e154, 1e154]).unwrap(),
        1e308,
        2e-15,
    );
    relative(
        aggregate(NodeKind::StdDeviation, &[-1e200, 1e200]).unwrap(),
        1e200,
        2e-15,
    );
    assert!(aggregate(NodeKind::Variance, &[-1e200, 1e200]).is_err());
    assert!(aggregate(NodeKind::Variance, &[f64::NAN]).is_err());
    assert!(aggregate(NodeKind::StdDeviation, &[f64::INFINITY]).is_err());
}

#[test]
fn products_recover_from_extreme_intermediate_exponents_in_any_order() {
    for (a, b, expected) in [(1e-200, 1e200, 1e-200), (1e200, 1e-200, 1e200)] {
        for input in [[a, a, b], [a, b, a], [b, a, a]] {
            relative(
                aggregate(NodeKind::Product, &input).unwrap(),
                expected,
                2e-15,
            );
        }
    }
    // Powers of two have an exact mantissa and an exact expected product.
    let large = 2.0_f64.powi(1000);
    let small = 2.0_f64.powi(-1000);
    assert_eq!(
        aggregate(NodeKind::Product, &[large, large, small, small]).unwrap(),
        1.0
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[-large, small]).unwrap(),
        -1.0
    );
    assert_eq!(aggregate(NodeKind::Product, &[]).unwrap(), 1.0);
}

#[test]
fn products_preserve_subnormal_inputs_and_outputs() {
    let tiny = f64::from_bits(1);
    assert_eq!(aggregate(NodeKind::Product, &[tiny]).unwrap().to_bits(), 1);
    assert_eq!(
        aggregate(NodeKind::Product, &[tiny, 2.0])
            .unwrap()
            .to_bits(),
        2
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[tiny, 1.5])
            .unwrap()
            .to_bits(),
        2
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[tiny, 0.75])
            .unwrap()
            .to_bits(),
        1
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[f64::MIN_POSITIVE, 0.5])
            .unwrap()
            .to_bits(),
        1_u64 << 51
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[f64::MAX, 1.0]).unwrap(),
        f64::MAX
    );
    // An intermediate below all f64 values can return to a normal result later.
    relative(
        aggregate(NodeKind::Product, &[tiny, tiny, f64::MAX, f64::MAX]).unwrap(),
        2.0_f64.powi(-100) * (1.0 - f64::EPSILON),
        3e-15,
    );
}

#[test]
fn products_report_true_range_loss_but_zero_factors_are_exact() {
    let tiny = f64::from_bits(1);
    assert!(aggregate(NodeKind::Product, &[f64::MAX, 2.0]).is_err());
    assert!(aggregate(NodeKind::Product, &[tiny, 0.5]).is_err());
    assert!(aggregate(NodeKind::Product, &[tiny, tiny]).is_err());
    assert_eq!(
        aggregate(NodeKind::Product, &[f64::MAX, f64::MAX, 0.0]).unwrap(),
        0.0
    );
    assert_eq!(
        aggregate(NodeKind::Product, &[tiny, tiny, 0.0]).unwrap(),
        0.0
    );
    assert!(
        aggregate(NodeKind::Product, &[-0.0, 2.0])
            .unwrap()
            .is_sign_negative()
    );
    assert!(aggregate(NodeKind::Product, &[0.0, f64::NAN]).is_err());
    assert!(aggregate(NodeKind::Product, &[f64::INFINITY, 0.0]).is_err());
}

#[test]
fn precision_aggregations_are_cancellable_and_keep_existing_empty_semantics() {
    for kind in [
        NodeKind::Product,
        NodeKind::Variance,
        NodeKind::StdDeviation,
    ] {
        let values = [Value::Number(1.0), Value::Number(2.0)];
        assert!(math_nodes::run_list(kind, &[&values], &|| true).is_err());
    }
    for kind in [NodeKind::Variance, NodeKind::StdDeviation] {
        assert!(
            math_nodes::run_list(kind, &[&[]], &|| false)
                .unwrap()
                .is_empty()
        );
    }
}

// Regression: a representable tail of the normal density is kept when the unscaled Gaussian underflows.
mod normal_pdf_tail_graph {
    use nodes::engine::Evaluator;
    use nodes::model::{Graph, NodeKind};
    use nodes::persistence::{self, Project};

    #[test]
    fn saved_normal_pdf_tail_does_not_underflow_before_scaling() {
        let mut graph = Graph::default();
        let pdf = graph.add(NodeKind::NormalPdf, [0., 0.]).unwrap();
        let folder = std::env::temp_dir().join(format!("nodes-normal-pdf-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("正規分布の裾.morph");
        // Oracle: 100-digit independent Decimal evaluation from the exact stored f64 inputs.
        let mut failures = Vec::new();
        let cases: [(f64, f64, f64); 4] = [
            (3.865e-11, 1e-12, 1.66523572476e-313),
            (-3.865e-11, 1e-12, 1.66523572476e-313),
            (0., 1., 0.398_942_280_401_432_7),
            (40., 1., 0.),
        ];
        for (x, sigma, expected) in cases {
            let params = &mut graph.node_mut(pdf).unwrap().params;
            params.insert("x".into(), x);
            params.insert("sigma".into(), sigma);
            persistence::save(&path, &Project::new("正規分布の裾", graph.clone())).unwrap();
            let project = persistence::load(&path).unwrap();
            let actual = Evaluator::default()
                .evaluate(&project.graph, &|| false)
                .outputs[&pdf]
                .as_ref()
                .unwrap()
                .branches[&vec![0]][0]
                .number()
                .unwrap();
            let tolerance = if expected.is_subnormal() {
                f64::from_bits(4)
            } else {
                expected * 2.0 * f64::EPSILON
            };
            if (actual - expected).abs() > tolerance {
                failures.push((x, sigma, expected, actual));
            }
        }
        std::fs::remove_dir_all(folder).unwrap();
        assert!(failures.is_empty(), "{failures:?}");
    }
}

/// Regression tests moved from math_blur_finite_graph.rs.
mod math_blur_finite_graph {
    use nodes::engine::Evaluator;
    use nodes::model::Value;
    use nodes::persistence;

    #[test]
    fn saved_blur_handles_finite_neighbours_whose_sum_overflows() {
        let mut project =
            persistence::decode_project(include_bytes!("fixtures/math-blur-finite.morph")).unwrap();
        let high = 2_f64.powi(1023);
        let mut evaluator = Evaluator::default();
        for (strength, middle) in [(0., 1.), (0.5, 2_f64.powi(1022)), (1., high)] {
            project
                .graph
                .node_mut(6)
                .unwrap()
                .params
                .insert("strength".into(), strength);
            let reopened =
                persistence::decode_project(&serde_json::to_vec(&project).unwrap()).unwrap();
            let result = evaluator.evaluate(&reopened.graph, &|| false);
            let tree = result.outputs[&6].as_ref().unwrap();
            assert_eq!(tree.branches.len(), 2);
            let numbers = |xs: [f64; 3]| xs.map(Value::Number).to_vec();
            assert_eq!(tree.branches[&vec![0, 0]], numbers([high, middle, high]));
            assert_eq!(tree.branches[&vec![1, 0]], numbers([1., 2., 3.]));
        }
    }
}

// Regression: integer division truncates the exact quotient, not a value rounded up to an integer.
mod integer_quotient_graph {
    use nodes::{
        engine::Evaluator,
        gh_gaps2::run_item,
        model::{Graph, NodeKind, Tree, Value},
        persistence::{Project, decode_project},
    };

    fn vals(numbers: &[f64]) -> Vec<Value> {
        numbers.iter().copied().map(Value::Number).collect()
    }
    fn input(first: &[f64], second: &[f64]) -> Tree {
        Tree {
            branches: [
                (vec![2, 3], vals(first)),
                (vec![5], vals(second)),
                (vec![8, 1], vec![]),
            ]
            .into(),
        }
    }

    #[test]
    fn saved_integer_quotient_truncates_before_rounding_across_an_integer() {
        let a = 1_f64.next_down();
        let b = 1. / 3.;
        let mut graph = Graph::default();
        let left = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let right = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let quotient = graph.add(NodeKind::MathIntDivide, [0.; 2]).unwrap();
        graph
            .bake_node(left, &input(&[a, -a, a, -a], &[1., 9., -7.]))
            .unwrap();
        graph
            .bake_node(right, &input(&[b, b, -b, -b], &[b, 3., 2.]))
            .unwrap();
        graph.connect(left, quotient, "a").unwrap();
        graph.connect(right, quotient, "b").unwrap();
        let bytes = serde_json::to_vec(&Project::new("exact integer quotient", graph)).unwrap();
        let graph = decode_project(&bytes).unwrap().graph;
        let result = Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(
            result.outputs[&quotient],
            Ok(input(&[2., -2., -2., 2.], &[3., 3., -3.]))
        );
    }

    #[test]
    fn integer_quotient_leaves_exact_integer_and_rejects_zero_denominator() {
        let divide = |x, y| {
            run_item(
                NodeKind::MathIntDivide,
                &[&Value::Number(x), &Value::Number(y)],
                &|| false,
            )
        };
        let a = 1_f64.next_down();
        let b = 1. / 3.;
        assert_eq!(divide(a, b), Ok(vals(&[2.])));
        assert_eq!(divide(-a, b), Ok(vals(&[-2.])));
        assert_eq!(divide(1., b), Ok(vals(&[3.])));
        assert_eq!(divide(3., 0.75), Ok(vals(&[4.])));
        assert_eq!(divide(5.5, 2.), Ok(vals(&[2.])));
        assert_eq!(
            divide(2_f64.powi(53) - 1., 1.),
            Ok(vals(&[2_f64.powi(53) - 1.]))
        );
        assert!(
            divide(-0.5, 4.).unwrap()[0]
                .number()
                .unwrap()
                .is_sign_negative()
        );
        assert!(divide(1., 0.).is_err());
        assert!(divide(1., -0.).is_err());
    }
}

/// Regression tests moved from trig_near_origin_graph.rs.
mod trig_near_origin_graph {
    use nodes::engine::Evaluator;
    use nodes::model::Value;
    use nodes::persistence;

    #[test]
    fn saved_sine_reciprocals_distinguish_nearby_valid_angles_from_the_origin() {
        let mut project =
            persistence::decode_project(include_bytes!("fixtures/trig-near-origin.morph")).unwrap();
        let mut evaluator = Evaluator::default();
        let mut run = |p: &persistence::Project| {
            let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
            evaluator.evaluate(&reopened.graph, &|| false)
        };
        let output = run(&project);
        for id in [2, 3] {
            let tree = output.outputs[&id].as_ref().unwrap();
            let reciprocal = 2_f64.powi(54);
            assert_eq!(tree.branches.len(), 2);
            assert_eq!(tree.branches[&vec![0, 0]], vec![Value::Number(-reciprocal)]);
            assert_eq!(tree.branches[&vec![0, 1]], vec![Value::Number(reciprocal)]);
        }

        for pole in [0., std::f64::consts::PI] {
            let series = project.graph.node_mut(0).unwrap();
            series.params.insert("start".into(), pole);
            series.params.insert("step".into(), 0.);
            let output = run(&project);
            for id in [2, 3] {
                let error = output.outputs[&id].as_ref().unwrap_err();
                assert!(error.contains("sin が 0"), "{error}");
            }
        }
    }
}

/// Regression tests moved from golden_ratio_subnormal_graph.rs.
mod golden_ratio_subnormal_graph {
    use nodes::engine::Evaluator;
    use nodes::persistence;

    #[test]
    fn saved_golden_ratio_rounds_subnormal_factors_only_once() {
        let mut project =
            persistence::decode_project(include_bytes!("fixtures/golden-ratio-subnormal.morph"))
                .unwrap();
        let mut evaluator = Evaluator::default();
        let mut run = |p: &persistence::Project| {
            let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
            evaluator.evaluate(&reopened.graph, &|| false)
        };
        let output = run(&project);
        let input = output.outputs[&3].as_ref().unwrap();
        let result = output.outputs[&4].as_ref().unwrap();
        assert_eq!(result.branches.len(), 2);
        for (index, sign) in [(0, 1 << 63), (1, 0)] {
            let path = vec![0, index];
            assert_eq!(
                input.branches[&path][0].number().unwrap().to_bits(),
                sign | 7
            );
            assert_eq!(
                result.branches[&path][0].number().unwrap().to_bits(),
                sign | 11
            );
        }

        project
            .graph
            .node_mut(1)
            .unwrap()
            .params
            .insert("x".into(), 0.);
        let normal = run(&project);
        let result = normal.outputs[&4].as_ref().unwrap();
        assert_eq!(
            result.branches[&vec![0, 0]][0].number().unwrap(),
            -11.326_237_921_249_264
        );
        assert_eq!(
            result.branches[&vec![0, 1]][0].number().unwrap(),
            11.326_237_921_249_264
        );
    }
    #[test]
    fn saved_golden_ratio_uses_exact_rounding_near_half_a_subnormal_tick() {
        // Compose the input in three 18-bit chunks so graph parameters
        // stay within their declared ranges, even near the normal boundary.
        let fixture = include_bytes!("fixtures/golden-ratio-boundary-limb-inputs.morph");
        let project = persistence::decode_project(fixture).unwrap();
        let saved = serde_json::to_vec(&project).unwrap();
        let reopened = persistence::decode_project(&saved).unwrap();
        let evaluation = Evaluator::default().evaluate(&reopened.graph, &|| false);
        let input = evaluation.outputs[&50].as_ref().unwrap();
        let result = evaluation.outputs[&51].as_ref().unwrap();
        let examples = [
            (0x8009_e377_9b97_f4a8_u64, 0x8010_0000_0000_0000_u64),
            (0x8009_e377_9b97_f4a7_u64, 0x800f_ffff_ffff_ffff_u64),
            (0x8000_0000_07fc_061c_u64, 0x8000_0000_0ceb_4cd2_u64),
            (0x8000_0000_0000_0007_u64, 0x8000_0000_0000_000b_u64),
            (0x0000_0000_0000_0007_u64, 0x0000_0000_0000_000b_u64),
            (0x0000_0000_07fc_061c_u64, 0x0000_0000_0ceb_4cd2_u64),
            (0x0009_e377_9b97_f4a7_u64, 0x000f_ffff_ffff_ffff_u64),
            (0x0009_e377_9b97_f4a8_u64, 0x0010_0000_0000_0000_u64),
        ];
        assert_eq!(input.branches.len(), examples.len());
        assert_eq!(result.branches.len(), examples.len());
        for (index, (wanted_input, wanted_result)) in examples.into_iter().enumerate() {
            let path = vec![0, index as u32];
            let before = input.branches[&path][0].number().unwrap();
            let after = result.branches[&path][0].number().unwrap();
            assert_eq!(before.to_bits(), wanted_input, "branch {index}");
            assert_eq!(after.to_bits(), wanted_result, "branch {index}");
        }
    }
}

// Numeric sequence edge cases, independently derived from binary64 units.
// The smallest positive subnormal is 2^-1074; no decimal tolerance can
// distinguish the answers at this scale.
mod sequence_subnormal_graph {
    use nodes::engine::Evaluator;
    use nodes::model::{Graph, MAX_ITEMS, NodeKind};

    fn sequence(kind: NodeKind, settings: &[(&str, f64)]) -> Vec<f64> {
        let mut graph = Graph::default();
        let id = graph.add(kind, [0., 0.]).unwrap();
        for &(key, value) in settings {
            graph.node_mut(id).unwrap().params.insert(key.into(), value);
        }
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        evaluation.outputs[&id]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .map(|v| v.number().unwrap())
            .collect()
    }

    #[test]
    fn range_subnormal_midpoints_round_once_with_correct_sign() {
        let tiny = f64::from_bits(1);
        let odd_normal = f64::from_bits(0x0010_0000_0000_0001);
        let sign = 1_u64 << 63;
        let cases = [
            (tiny, 0., 0),
            (3. * tiny, 0., 2),
            (-tiny, 0., sign),
            (-3. * tiny, 0., sign | 2),
            (0., tiny, 0),
            (0., -tiny, sign),
            (odd_normal, f64::MIN_POSITIVE, 0x0010_0000_0000_0000),
        ];
        // Both Range (3 points) and GhRange (2 segments) include the endpoints.
        for (start, end, expected_midpoint) in cases {
            for (kind, key, count) in [
                (NodeKind::Range, "count", 3.),
                (NodeKind::GhRange, "steps", 2.),
            ] {
                let actual = sequence(kind, &[("start", start), ("end", end), (key, count)]);
                let bits: Vec<_> = actual.iter().map(|x| x.to_bits()).collect();
                assert_eq!(
                    bits,
                    [start.to_bits(), expected_midpoint, end.to_bits()],
                    "{kind:?}: {start:e} to {end:e}"
                );
            }
        }
    }

    #[test]
    fn series_subnormal_step_avoids_rounding_the_product_before_cancellation() {
        let step = f64::from_bits(0x000f_ffff_ffff_ffff);
        // In units of 2^-1074 the start is -2^52 and the step is 2^52-1.
        // At index 3 the exact answer is 2^53-3, which is representable.
        let expected: [u64; 4] = [
            0x8010_0000_0000_0000,
            0x8000_0000_0000_0001,
            0x000f_ffff_ffff_fffe,
            0x001f_ffff_ffff_fffd,
        ];
        for direction in [1., -1.] {
            let actual = sequence(
                NodeKind::Series,
                &[
                    ("start", -direction * f64::MIN_POSITIVE),
                    ("step", direction * step),
                    ("count", 4.),
                ],
            );
            let mask = if direction < 0. { 1_u64 << 63 } else { 0 };
            let bits: Vec<_> = actual.iter().map(|x| x.to_bits()).collect();
            assert_eq!(bits, expected.map(|x| x ^ mask));
        }
    }

    #[test]
    fn sequence_keeps_legacy_decimal_rounding_and_bounded_repeated_values() {
        assert_eq!(
            sequence(
                NodeKind::Series,
                &[("start", 0.1), ("step", 0.1), ("count", 4.)]
            ),
            [0.1, 0.2, 0.300_000_000_000_000_04, 0.4]
        );
        assert_eq!(
            sequence(
                NodeKind::Range,
                &[("start", 0.1), ("end", 0.3), ("count", 4.)]
            ),
            [0.1, 0.166_666_666_666_666_69, 0.233_333_333_333_333_34, 0.3]
        );
        let tiny = f64::from_bits(1);
        for step in [tiny, -tiny] {
            assert_eq!(
                sequence(
                    NodeKind::Series,
                    &[("start", 1.), ("step", step), ("count", 512.)]
                ),
                vec![1.; 512]
            );
        }
    }

    #[test]
    fn sequence_count_bounds_are_checked_at_the_graph_boundary_and_recover() {
        for (kind, key) in [
            (NodeKind::Range, "count"),
            (NodeKind::Series, "count"),
            (NodeKind::GhRange, "steps"),
        ] {
            let mut graph = Graph::default();
            let id = graph.add(kind, [0., 0.]).unwrap();
            let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
            let max = kind.spec().inputs[2].max;
            let count = max as usize + if kind == NodeKind::GhRange { 1 } else { 0 };
            assert!(count <= MAX_ITEMS);
            let mut evaluator = Evaluator::default();
            for invalid in [-1., 0.5, max + 1., MAX_ITEMS as f64 + 1., f64::MAX] {
                let params = &mut graph.node_mut(id).unwrap().params;
                params.insert(key.into(), invalid);
                let evaluated = evaluator.evaluate(&graph, &|| false);
                assert!(evaluated.outputs[&id].is_err(), "{kind:?}: {invalid}");
                assert!(evaluated.outputs[&source].is_ok());
            }
            for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                let params = &mut graph.node_mut(id).unwrap().params;
                params.insert(key.into(), invalid);
                let evaluated = evaluator.evaluate(&graph, &|| false);
                assert!(evaluated.outputs[&id].is_err(), "{kind:?}: {invalid}");
            }
            graph.node_mut(id).unwrap().params.insert(key.into(), max);
            let evaluated = evaluator.evaluate(&graph, &|| false);
            assert_eq!(evaluated.outputs[&id].as_ref().unwrap().item_count(), count);

            // Connecting a numeric source must not bypass the target's count limit.
            graph.connect(source, id, key).unwrap();
            for input in [max + 1., max] {
                graph
                    .node_mut(source)
                    .unwrap()
                    .params
                    .insert("value".into(), input);
                let evaluated = evaluator.evaluate(&graph, &|| false);
                assert!(evaluated.outputs[&source].is_ok());
                if input == max {
                    assert_eq!(evaluated.outputs[&id].as_ref().unwrap().item_count(), count);
                } else {
                    assert!(evaluated.outputs[&id].is_err());
                }
            }
        }
    }
}
