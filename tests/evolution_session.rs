use nodes::{
    engine::Evaluator,
    model::NodeKind,
    optimization_nodes::evolution_session::{EvolutionRequest, apply_genes},
    persistence::Project,
};
use std::sync::atomic::AtomicBool;

#[test]
fn saved_graph_keeps_legacy_port_order_and_defaults_the_method_to_genetic() {
    let project: Project = serde_json::from_str(include_str!(
        "../examples/optimization/02-evolution-session.morph"
    ))
    .unwrap();
    project.validate().unwrap();
    let keys: Vec<_> = NodeKind::OptEvolution
        .spec()
        .inputs
        .iter()
        .map(|input| input.key)
        .collect();
    assert_eq!(
        keys,
        vec![
            "lower",
            "upper",
            "population",
            "generations",
            "seed",
            "maximize",
            "time_ms",
            "method"
        ]
    );
    assert!(!project.graph.node(2).unwrap().params.contains_key("method"));
    let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
    let request = EvolutionRequest::prepare(project.graph.node(2).unwrap(), &evaluation).unwrap();
    let genes = request.run(1, &AtomicBool::new(false), |_| {}).unwrap();
    assert!((genes[0] - 3.).abs() < 0.5);
}

#[test]
fn saved_graph_with_unsupported_interactive_method_is_rejected_explicitly() {
    let mut project: Project = serde_json::from_str(include_str!(
        "../examples/optimization/02-evolution-session.morph"
    ))
    .unwrap();
    project
        .graph
        .node_mut(2)
        .unwrap()
        .params
        .insert("method".into(), 1.);
    let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
    let error = EvolutionRequest::prepare(project.graph.node(2).unwrap(), &evaluation)
        .err()
        .expect("non-genetic interactive method must be rejected");
    assert!(error.contains("遺伝的解法"), "{error}");
}

#[test]
fn editable_session_example_adopts_and_round_trips() {
    let mut project: Project = serde_json::from_str(include_str!(
        "../examples/optimization/02-evolution-session.morph"
    ))
    .unwrap();
    project.validate().unwrap();
    let evaluation = Evaluator::default().evaluate(&project.graph, &|| false);
    let request = EvolutionRequest::prepare(project.graph.node(2).unwrap(), &evaluation).unwrap();
    let genes = request.run(1, &AtomicBool::new(false), |_| {}).unwrap();
    assert!((genes[0] - 3.).abs() < 0.5);
    assert_eq!(
        evaluation.outputs[&2].as_ref().unwrap().branches[&vec![0]][0]
            .number()
            .unwrap(),
        genes[0]
    );
    apply_genes(&mut project.graph, &[3], &genes).unwrap();
    let encoded = serde_json::to_string(&project).unwrap();
    let decoded: Project = serde_json::from_str(&encoded).unwrap();
    decoded.validate().unwrap();
    assert_eq!(decoded.graph.node(3).unwrap().params["value"], genes[0]);
}
