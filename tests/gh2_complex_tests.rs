//! Omega20: graph-level complex adapter regression tests.
use nodes::{
    engine::Evaluator,
    gh2_complex,
    model::{Graph, NodeKind as K, Value},
    node_access::{InputAccess, for_input},
    persistence::decode_project,
};

#[test]
fn complex_sample_roundtrip_and_cache() {
    let project = decode_project(include_bytes!("../examples/gh2-complex.morph")).unwrap();
    let encoded = serde_json::to_vec(&project).unwrap();
    let decoded = decode_project(&encoded).unwrap();
    assert_eq!(project, decoded);
    let mut eval = Evaluator::default();
    let first = eval.evaluate(&decoded.graph, &|| false);
    assert_eq!(
        first.outputs[&2].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(25.), Value::Number(0.)]
    );
    assert_eq!(
        first.outputs[&3].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(25.)]
    );
    let cached = eval.evaluate(&decoded.graph, &|| false);
    assert_eq!(cached.outputs, first.outputs);
    assert_eq!(cached.computed, 0);
}

#[test]
fn polar_and_arithmetic_have_independent_expected_values() {
    let run = |kind, lists: &[&[Value]]| gh2_complex::run_list(kind, lists, &|| false);
    let a = [Value::Number(3.), Value::Number(4.)];
    let b = [Value::Number(2.), Value::Number(-1.)];
    assert_eq!(
        run(K::Gh2ComplexMultiply, &[&a, &b]).unwrap(),
        vec![Value::Number(10.), Value::Number(5.)]
    );
    assert_eq!(
        run(K::Gh2ComplexAdd, &[&a, &b]).unwrap(),
        vec![Value::Number(5.), Value::Number(3.)]
    );
    assert_eq!(run(K::Gh2ComplexMagnitude, &[&a]).unwrap(), vec![Value::Number(5.)]);
    assert_eq!(run(K::Gh2ComplexReal, &[&a]).unwrap(), vec![Value::Number(3.)]);
    assert_eq!(run(K::Gh2ComplexImaginary, &[&a]).unwrap(), vec![Value::Number(4.)]);
    let polar = run(
        K::Gh2ComplexPolar,
        &[&[Value::Number(2.)], &[Value::Number(std::f64::consts::FRAC_PI_2)]],
    )
    .unwrap();
    assert!(polar[0].number().unwrap().abs() < 1e-14);
    assert!((polar[1].number().unwrap() - 2.).abs() < 1e-14);
    let phase = run(K::Gh2ComplexArgument, &[&b]).unwrap();
    assert!((phase[0].number().unwrap() + 0.4636476090008061).abs() < 1e-14);
}

#[test]
fn invalid_pairs_and_cancel_are_not_silently_accepted() {
    let run = |kind, lists: &[&[Value]]| gh2_complex::run_list(kind, lists, &|| false);
    assert!(run(K::Gh2ComplexConjugate, &[&[]]).is_err());
    assert!(run(K::Gh2ComplexReal, &[&[Value::Number(1.)]]).is_err());
    assert!(run(K::Gh2ComplexReal, &[&[Value::Number(f64::NAN), Value::Number(0.)]]).is_err());
    assert!(run(K::Gh2ComplexArgument, &[&[Value::Number(0.), Value::Number(0.)]]).is_err());
    let huge = [Value::Number(f64::MAX), Value::Number(f64::MAX)];
    assert!(run(K::Gh2ComplexMultiply, &[&huge, &huge]).is_err());
    assert!(gh2_complex::run_list(K::Gh2ComplexReal, &[&huge], &|| true).is_err());
}

#[test]
fn branch_matching_preserves_grafted_paths() {
    let mut graph = Graph::default();
    let range = graph.add(K::GhRange, [0., 0.]).unwrap();
    let params = &mut graph.node_mut(range).unwrap().params;
    params.insert("start".into(), 1.);
    params.insert("end".into(), 3.);
    params.insert("steps".into(), 2.);
    let graft = graph.add(K::Graft, [0., 0.]).unwrap();
    graph.connect(range, graft, "geometry").unwrap();
    let picker = graph.add(K::Gh2ComplexPicker, [0., 0.]).unwrap();
    graph.connect(graft, picker, "real").unwrap();
    let real = graph.add(K::Gh2ComplexReal, [0., 0.]).unwrap();
    graph.connect(picker, real, "z").unwrap();
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    let tree = ev.outputs[&real].as_ref().unwrap();
    assert_eq!(tree.branches.len(), 3);
    for j in 0..3 {
        assert_eq!(tree.branches[&vec![0, j]], vec![Value::Number(f64::from(j) + 1.)]);
    }
    assert_eq!(for_input(K::Gh2ComplexPicker, 0), Some(InputAccess::SingleItem));
    assert_eq!(for_input(K::Gh2ComplexMultiply, 1), Some(InputAccess::List));

    graph.connect(range, picker, "real").unwrap();
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    assert!(ev.outputs[&picker].is_err());
}
