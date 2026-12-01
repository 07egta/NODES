//! A nonzero source range keeps its proportions, even below the former cutoff.
use nodes::{
    engine::Evaluator,
    gh_nodes,
    model::{Graph, NodeKind as K, Value},
    persistence::{Project, decode_project},
};

fn remap_list(input: &[f64], source: Option<[f64; 2]>, clamp: bool) -> Vec<f64> {
    let values: Vec<_> = input.iter().copied().map(Value::Number).collect();
    let [lo, hi] = source.unwrap_or([0., 1.]);
    let output = gh_nodes::run_list(
        K::Remap,
        &[
            &values,
            &[Value::Number(10.)],
            &[Value::Number(30.)],
            &[Value::Number(f64::from(u8::from(source.is_some())))],
            &[Value::Number(lo)],
            &[Value::Number(hi)],
            &[Value::Number(f64::from(u8::from(clamp)))],
        ],
        &|| false,
    )
    .unwrap();
    output.iter().map(|v| v.number().unwrap()).collect()
}

#[test]
fn auto_remap_of_tiny_series_survives_native_reload() {
    let mut graph = Graph::default();
    let series = graph.add(K::Series, [0., 0.]).unwrap();
    graph.node_mut(series).unwrap().params.extend([
        ("start".into(), 0.),
        ("step".into(), 2.5e-13),
        ("count".into(), 3.),
    ]);
    let remap = graph.add(K::Remap, [200., 0.]).unwrap();
    graph
        .node_mut(remap)
        .unwrap()
        .params
        .extend([("target_min".into(), 10.), ("target_max".into(), 30.)]);
    graph.connect(series, remap, "values").unwrap();

    let bytes = serde_json::to_vec(&Project::new("Remap", graph)).unwrap();
    let reloaded = decode_project(&bytes).unwrap();
    let output = Evaluator::default().evaluate(&reloaded.graph, &|| false);
    let tree = output.outputs[&remap].as_ref().unwrap();
    assert_eq!(
        tree.branches,
        [(
            vec![0],
            vec![Value::Number(10.), Value::Number(20.), Value::Number(30.)]
        )]
        .into()
    );
}

#[test]
fn explicit_tiny_descending_range_retains_clamp_and_extrapolation() {
    let step = 2.0_f64.powi(-44);
    let input = [3. * step, 2. * step, step, 0., -step];
    let source = Some([2. * step, 0.]);
    assert_eq!(remap_list(&input, source, false), [0., 10., 20., 30., 40.]);
    assert_eq!(remap_list(&input, source, true), [10., 10., 20., 30., 30.]);
}

#[test]
fn subnormal_nonzero_range_is_distinct_from_equal_endpoints() {
    let step = f64::from_bits(1);
    assert_eq!(
        remap_list(&[0., step, 2. * step], None, false),
        [10., 20., 30.]
    );
    assert_eq!(remap_list(&[step; 3], None, false), [20.; 3]);
    assert_eq!(
        remap_list(&[0., step, 2. * step], Some([-0., 0.]), true),
        [20.; 3]
    );
}
