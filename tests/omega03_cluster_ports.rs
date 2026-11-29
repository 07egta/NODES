//! Regressions for BUG ZERO Ω03: a reserved cluster port is not necessarily real.
use nodes::cluster::{self, ClusterDef, ClusterPort};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Tree, Value};

#[test]
fn nonexistent_cluster_port_cannot_be_connected_or_silently_evaluated() {
    let mut inner = Graph::default();
    let number = inner.add(NodeKind::Number, [0., 0.]).unwrap();
    let mut graph = Graph::default();
    graph.clusters.push(ClusterDef {
        id: 1,
        name: "one input".into(),
        graph: inner,
        inputs: vec![ClusterPort {
            node: number,
            key: "value".into(),
            label: "value".into(),
            additional_targets: vec![],
        }],
        output: number,
    });
    let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let instance = cluster::instantiate(&mut graph, 1, [100., 0.]).unwrap();
    graph.connect(source, instance, "in0").unwrap();
    let before = graph.clone();
    assert!(graph.connect(source, instance, "in1").is_err());
    assert_eq!(graph, before);
    let mut evaluator = Evaluator::default();
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&instance],
        Ok(Tree::single(Value::Number(1.)))
    );

    // Simulate a hand-edited or older persisted graph bypassing Graph::connect.
    graph
        .node_mut(instance)
        .unwrap()
        .inputs
        .insert("in7".into(), source);
    assert!(graph.validate().is_err());
    assert!(evaluator.evaluate(&graph, &|| false).outputs[&instance].is_err());
    graph.disconnect(instance, "in7");
    graph.validate().unwrap();
    assert_eq!(
        evaluator.evaluate(&graph, &|| false).outputs[&instance],
        Ok(Tree::single(Value::Number(1.)))
    );
}
