//! Independent order-statistic expectations; no computed reference from production.
use nodes::{
    engine::Evaluator,
    math_nodes::run_list,
    model::{Graph, NodeKind, Value},
    persistence::Project,
};

fn run(kind: NodeKind, data: &[f64], percent: &[f64]) -> Vec<f64> {
    let values: Vec<_> = data.iter().copied().map(Value::Number).collect();
    let settings: Vec<_> = percent.iter().copied().map(Value::Number).collect();
    run_list(kind, &[&values, &settings], &|| false)
        .unwrap()
        .iter()
        .map(|value| value.number().unwrap())
        .collect()
}

#[test]
fn median_and_quartiles_of_even_odd_repeated_and_singleton_lists() {
    use NodeKind::{Median, Percentile, Quartiles};
    let cases: &[(&[f64], [f64; 5])] = &[
        (&[40.0, 10.0, 30.0, 20.0], [10.0, 17.5, 25.0, 32.5, 40.0]),
        (&[9.0, -3.0, 2.0, 1.0, 7.0], [-3.0, 1.0, 2.0, 7.0, 9.0]),
        (&[9.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 3.0, 9.0]),
        (&[-7.25], [-7.25; 5]),
        (&[2.0, 2.0], [2.0; 5]),
    ];
    for (input, expected) in cases {
        assert_eq!(run(Quartiles, input, &[]), expected.to_vec());
        assert_eq!(run(Median, input, &[]), vec![expected[2]]);
        for (percent, value) in [0.0, 25.0, 50.0, 75.0, 100.0].into_iter().zip(expected) {
            assert_eq!(run(Percentile, input, &[percent]), vec![*value]);
        }
        let reversed: Vec<_> = input.iter().rev().copied().collect();
        assert_eq!(run(Quartiles, &reversed, &[]), expected.to_vec());
    }
}

#[test]
fn percentile_interpolates_and_preserves_endpoint_bits() {
    use NodeKind::Percentile;
    assert_eq!(run(Percentile, &[0.0, 8.0, 16.0], &[12.5]), vec![2.0]);
    assert_eq!(run(Percentile, &[16.0, 0.0, 8.0], &[87.5]), vec![14.0]);
    assert_eq!(run(Percentile, &[0.0, 8.0], &[25.0, 100.0]), vec![2.0]);
    assert_eq!(
        run(Percentile, &[0.0, -0.0], &[0.0])[0].to_bits(),
        (-0.0_f64).to_bits()
    );
    assert_eq!(
        run(Percentile, &[0.0, -0.0], &[100.0])[0].to_bits(),
        0.0_f64.to_bits()
    );
}

#[test]
fn finite_extremes_do_not_overflow_or_lose_subnormal_midpoints() {
    use NodeKind::{Median, Percentile, Quartiles};
    let max = f64::MAX;
    let tiny = f64::from_bits(1);
    assert_eq!(run(Median, &[max, max], &[]), vec![max]);
    assert_eq!(run(Median, &[-max, max], &[]), vec![0.0]);
    assert_eq!(
        run(Quartiles, &[-max, max], &[]),
        vec![-max, -max / 2.0, 0.0, max / 2.0, max]
    );
    assert_eq!(run(Median, &[tiny, tiny], &[])[0].to_bits(), 1);
    assert_eq!(
        run(Percentile, &[tiny, tiny * 3.0], &[50.0])[0].to_bits(),
        2
    );
}

#[test]
fn empty_invalid_and_cancelled_inputs_have_no_fabricated_statistics() {
    use NodeKind::{Median, Percentile, Quartiles};
    let settings = [Value::Number(50.0)];
    let data = [Value::Number(1.0)];
    for kind in [Median, Quartiles, Percentile] {
        assert!(run(kind, &[], &[50.0]).is_empty());
        for invalid in [
            Value::Number(f64::NAN),
            Value::Number(f64::INFINITY),
            Value::Point([0.0; 3]),
        ] {
            assert!(run_list(kind, &[&[invalid], &settings], &|| false).is_err());
        }
        assert!(run_list(kind, &[&data, &settings], &|| true).is_err());
    }
    for invalid in [-1.0, 101.0, f64::NAN, f64::INFINITY] {
        let p = [Value::Number(invalid)];
        assert!(run_list(Percentile, &[&data, &p], &|| false).is_err());
    }
    assert!(run(Percentile, &[1.0], &[]).is_empty());
}

#[test]
fn graph_registration_and_save_reload_preserve_values_and_branch_paths() {
    use NodeKind::{GhRange, Graft, Median, Percentile, Quartiles};
    let mut graph = Graph::default();
    let source = graph.add(GhRange, [0.0; 2]).unwrap();
    for (key, value) in [("start", 0.0), ("end", 8.0), ("steps", 4.0)] {
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    let graft = graph.add(Graft, [0.0; 2]).unwrap();
    graph.connect(source, graft, "geometry").unwrap();
    let median = graph.add(Median, [0.0; 2]).unwrap();
    let quartiles = graph.add(Quartiles, [0.0; 2]).unwrap();
    let percentile = graph.add(Percentile, [0.0; 2]).unwrap();
    graph.connect(source, median, "values").unwrap();
    graph.connect(graft, quartiles, "values").unwrap();
    graph.connect(source, percentile, "values").unwrap();
    graph
        .node_mut(percentile)
        .unwrap()
        .params
        .insert("percent".into(), 25.0);
    let project = Project::new("statistics", graph);
    let loaded: Project = serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
    loaded.validate().unwrap();
    assert_eq!(project, loaded);
    let result = Evaluator::default().evaluate(&loaded.graph, &|| false);
    assert_eq!(
        result.outputs[&median].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(4.0)]
    );
    assert_eq!(
        result.outputs[&percentile].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(2.0)]
    );
    let branches = &result.outputs[&quartiles].as_ref().unwrap().branches;
    assert_eq!(branches.len(), 5);
    for j in 0..5 {
        assert_eq!(
            branches[&vec![0, j]],
            vec![Value::Number(f64::from(j) * 2.0); 5]
        );
    }
}
