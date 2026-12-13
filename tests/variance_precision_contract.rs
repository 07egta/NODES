//! Literal rational / high-precision oracle for the two spread nodes.
use nodes::{
    engine::Evaluator,
    math_nodes,
    model::{Graph, NodeKind, Value},
};

fn spread(kind: NodeKind, data: &[f64], sample: Option<f64>) -> Result<Vec<Value>, String> {
    let values: Vec<_> = data.iter().copied().map(Value::Number).collect();
    if let Some(mode) = sample {
        math_nodes::run_list(kind, &[&values, &[Value::Number(mode)]], &|| false)
    } else {
        math_nodes::run_list(kind, &[&values], &|| false)
    }
}

fn answer(kind: NodeKind, data: &[f64], mode: Option<f64>) -> f64 {
    let result = spread(kind, data, mode).unwrap();
    assert_eq!(result.len(), 1);
    result[0].number().unwrap()
}

fn close(actual: f64, expected: f64) {
    assert!(actual.is_finite());
    assert!(
        (actual / expected - 1.0).abs() <= 3e-15,
        "{actual:e} != {expected:e}"
    );
}

#[test]
fn direct_variance_avoids_sqrt_round_trip_and_retains_translated_spread() {
    use NodeKind::{StdDeviation, Variance};
    // Exact central sum = 6 for [0, 0, 3]; population 2, sample 3.
    // Previous sqrt/rescale/square path rounded population away from 2.
    for base in [0.0, -4.0, 2.0_f64.powi(52), -2.0_f64.powi(52)] {
        for data in [
            [base, base, base + 3.0],
            [base + 3.0, base, base],
            [base, base + 3.0, base],
        ] {
            assert_eq!(answer(Variance, &data, None), 2.0);
            assert_eq!(answer(Variance, &data, Some(0.0)), 2.0);
            assert_eq!(answer(Variance, &data, Some(1.0)), 3.0);
            close(answer(StdDeviation, &data, None), std::f64::consts::SQRT_2);
            close(
                answer(StdDeviation, &data, Some(1.0)),
                1.732_050_807_568_877_2,
            );
        }
    }
}

#[test]
fn independent_rational_and_decimal_oracle() {
    use NodeKind::{StdDeviation, Variance};
    // Exact rational arithmetic: mean = 6; sum of squared deviations = 112.
    // SD literals were rounded from an 80-digit Decimal square root.
    for base in [0.0, 1e12, -1e12] {
        let data = [0.0, 1.0, 7.0, 11.0, 11.0].map(|x| x + base);
        close(answer(Variance, &data, None), 22.4);
        close(answer(Variance, &data, Some(1.0)), 28.0);
        close(answer(StdDeviation, &data, None), 4.732_863_826_479_693);
        close(
            answer(StdDeviation, &data, Some(1.0)),
            5.291_502_622_129_181,
        );
    }
}

#[test]
fn cardinality_and_mode_contract() {
    for kind in [NodeKind::Variance, NodeKind::StdDeviation] {
        assert!(spread(kind, &[], None).unwrap().is_empty());
        assert!(spread(kind, &[], Some(1.0)).unwrap().is_empty());
        assert_eq!(answer(kind, &[1e308], None), 0.0);
        assert_eq!(answer(kind, &[1e308], Some(0.0)), 0.0);
        assert!(spread(kind, &[1.0], Some(1.0)).is_err());
        assert_eq!(answer(kind, &[1e308; 3], Some(1.0)), 0.0);
        for invalid in [-1.0, 0.5, 2.0, f64::NAN, f64::INFINITY] {
            assert!(spread(kind, &[1.0, 2.0], Some(invalid)).is_err());
        }
    }
}

#[test]
fn subnormal_variance_and_large_standard_deviation_are_separate() {
    use NodeKind::{StdDeviation, Variance};
    let tiny = f64::from_bits(1);
    let d = 2.0_f64.powi(-536);
    assert_eq!(answer(Variance, &[0.0, d], None), tiny);
    assert_eq!(answer(Variance, &[0.0, 0.0, 0.0, d], None), tiny);
    assert_eq!(answer(Variance, &[0.0, 0.0, 0.0, d], Some(1.0)), tiny);
    assert_eq!(answer(StdDeviation, &[0.0, d], None), d * 0.5);
    assert_eq!(answer(Variance, &[0.0, d * 0.5], None), 0.0);
    close(answer(StdDeviation, &[-1e200, 1e200], None), 1e200);
    close(
        answer(StdDeviation, &[-1e200, 1e200], Some(1.0)),
        1.414_213_562_373_095e200,
    );
    assert!(spread(Variance, &[-1e200, 1e200], None).is_err());
    assert!(spread(StdDeviation, &[-f64::MAX, f64::MAX], Some(1.0)).is_err());
}

#[test]
fn graph_missing_legacy_mode_defaults_to_population_and_sample_is_selectable() {
    use NodeKind::{GhRange, StdDeviation, Variance};
    let mut graph = Graph::default();
    let range = graph.add(GhRange, [0.0, 0.0]).unwrap();
    let params = &mut graph.node_mut(range).unwrap().params;
    params.insert("start".into(), 0.0);
    params.insert("end".into(), 6.0);
    params.insert("steps".into(), 2.0);

    let mut checks = Vec::new();
    for (kind, expected_population, expected_sample) in [
        (Variance, 6.0, 9.0),
        (StdDeviation, 2.449_489_742_783_178, 3.0),
    ] {
        let legacy = graph.add(kind, [0.0, 0.0]).unwrap();
        graph.node_mut(legacy).unwrap().params.remove("sample");
        graph.connect(range, legacy, "values").unwrap();
        let sample = graph.add(kind, [0.0, 0.0]).unwrap();
        graph
            .node_mut(sample)
            .unwrap()
            .params
            .insert("sample".into(), 1.0);
        graph.connect(range, sample, "values").unwrap();
        checks.extend([(legacy, expected_population), (sample, expected_sample)]);
    }
    graph.validate().unwrap();
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    for (id, expected) in checks {
        let values = &ev.outputs[&id].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(values.len(), 1);
        close(values[0].number().unwrap(), expected);
    }
}
