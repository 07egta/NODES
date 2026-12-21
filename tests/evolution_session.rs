use nodes::{
    engine::Evaluator,
    model::{Graph, NodeKind},
    optimization_nodes::evolution_session::{EvolutionRequest, apply_genes},
    persistence::{self, Project},
};
use std::{
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::{SystemTime, UNIX_EPOCH},
};

struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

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
fn nsga_multiline_script_saves_reopens_and_reevaluates() {
    let mut graph = Graph::default();
    let method = graph.add(NodeKind::Number, [0., 60.]).unwrap();
    let lower = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let upper = graph.add(NodeKind::Number, [0., 120.]).unwrap();
    let evolution = graph.add(NodeKind::OptEvolution, [300., 0.]).unwrap();
    graph
        .node_mut(method)
        .unwrap()
        .params
        .insert("value".into(), 2.);
    graph
        .node_mut(lower)
        .unwrap()
        .params
        .insert("value".into(), -4.);
    graph
        .node_mut(upper)
        .unwrap()
        .params
        .insert("value".into(), 4.);
    let script = "(x - 1)^2 + y^2\n(x - 3)^2 + y^2";
    {
        let node = graph.node_mut(evolution).unwrap();
        node.script = script.into();
        node.params.insert("population".into(), 32.);
        node.params.insert("generations".into(), 40.);
        node.params.insert("seed".into(), 7.);
        node.params.insert("time_ms".into(), 2000.);
    }
    graph.connect(method, evolution, "method").unwrap();
    graph.connect(lower, evolution, "lower").unwrap();
    graph.connect(upper, evolution, "upper").unwrap();
    let project = Project::new("NSGA multiline", graph);
    project.validate().unwrap();
    let first = Evaluator::default().evaluate(&project.graph, &|| false);
    let first_tree = first.outputs[&evolution].as_ref().unwrap();
    assert!(!first_tree.branches.is_empty());
    assert!(first_tree.item_count() > 0);

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "nodes-nsga-multiline-{}-{stamp}.morph",
        std::process::id()
    ));
    let _cleanup = Cleanup(path.clone());
    persistence::save(&path, &project).unwrap();
    let reopened = persistence::load(&path).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened.graph.node(evolution).unwrap().script, script);
    assert_eq!(
        reopened.graph.node(evolution).unwrap().inputs.get("method"),
        Some(&method)
    );
    let second = Evaluator::default().evaluate(&reopened.graph, &|| false);
    assert_eq!(
        first.outputs[&evolution].as_ref().unwrap(),
        second.outputs[&evolution].as_ref().unwrap()
    );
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
