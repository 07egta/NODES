//! Explicit output IDs and existing v1 execution/serialization contract.
use nodes::cluster::boundary::{ClusterBoundary, ClusterOutput};
use nodes::cluster::{self, ClusterDef, ClusterPort};
use nodes::engine::Evaluator;
use nodes::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{PRIMARY_PORT, PortRef};
use std::collections::BTreeMap;

fn fixture() -> (Graph, ClusterBoundary, NodeId, NodeId, NodeId, NodeId) {
    let mut inner = Graph::default();
    let add = inner.add(NodeKind::Add, [0., 0.]).unwrap();
    let multiply = inner.add(NodeKind::Multiply, [200., 0.]).unwrap();
    inner.connect(add, multiply, "a").unwrap();
    inner.node_mut(multiply).unwrap().params.insert("b".into(), 3.);
    let def = ClusterDef {
        id: 1,
        name: "Arithmetic".into(),
        graph: inner,
        inputs: ["a", "b"]
            .into_iter()
            .map(|key| ClusterPort {
                node: add,
                key: key.into(),
                label: key.into(),
                additional_targets: Vec::new(),
            })
            .collect(),
        output: multiply,
    };
    let mut boundary = ClusterBoundary::legacy(&def).unwrap();
    boundary.outputs.push(ClusterOutput {
        id: 17,
        label: "Sum".into(),
        kind: DataType::Number,
        source: PortRef::primary(add),
    });
    let mut graph = Graph::default();
    graph.clusters.push(def);
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Number, [0., 100.]).unwrap();
    let first = cluster::instantiate(&mut graph, 1, [200., 0.]).unwrap();
    let second = cluster::instantiate(&mut graph, 1, [200., 100.]).unwrap();
    graph.connect(a, first, "in0").unwrap();
    graph.connect(b, first, "in1").unwrap();
    graph.connect(b, second, "in0").unwrap();
    graph.node_mut(second).unwrap().params.insert("in1".into(), 5.);
    graph.validate().unwrap();
    (graph, boundary, a, b, first, second)
}

fn scalar(n: f64) -> Tree {
    Tree::single(Value::Number(n))
}

#[test]
fn output_ids_are_stable_and_instances_are_isolated() {
    let (graph, mut boundary, a, b, first, second) = fixture();
    let upstream = BTreeMap::from([(a, Ok(scalar(2.))), (b, Ok(scalar(4.)))]);
    let one = boundary.call(&graph, first, &upstream, &|| false).unwrap();
    assert_eq!(one[&PRIMARY_PORT], Ok(scalar(18.)));
    assert_eq!(one[&17], Ok(scalar(6.)));
    let two = boundary.call(&graph, second, &upstream, &|| false).unwrap();
    assert_eq!(two[&PRIMARY_PORT], Ok(scalar(27.)));
    assert_eq!(two[&17], Ok(scalar(9.)));
    boundary.outputs.reverse();
    assert_eq!(
        boundary.call(&graph, first, &upstream, &|| false).unwrap(),
        one
    );
}

#[test]
fn preserves_tree_paths_and_legacy_primary() {
    let (mut graph, boundary, a, b, first, _) = fixture();
    let tree = Tree {
        branches: BTreeMap::from([
            (vec![2, 1], vec![Value::Number(2.), Value::Number(4.)]),
            (vec![5, 0], vec![Value::Number(6.)]),
        ]),
    };
    let upstream = BTreeMap::from([(a, Ok(tree)), (b, Ok(scalar(1.)))]);
    let result = boundary.call(&graph, first, &upstream, &|| false).unwrap();
    let expected = Tree {
        branches: BTreeMap::from([
            (vec![2, 1], vec![Value::Number(3.), Value::Number(5.)]),
            (vec![5, 0], vec![Value::Number(7.)]),
        ]),
    };
    // Ordinary scalar broadcast must preserve the authored multi-branch input.
    assert_eq!(result[&17], Ok(expected));
    graph.node_mut(a).unwrap().params.insert("value".into(), 2.);
    graph.node_mut(b).unwrap().params.insert("value".into(), 1.);
    let eval = Evaluator::default().evaluate(&graph, &|| false);
    let scalar_upstream = BTreeMap::from([(a, Ok(scalar(2.))), (b, Ok(scalar(1.)))]);
    let scalar_result = boundary
        .call(&graph, first, &scalar_upstream, &|| false)
        .unwrap();
    assert_eq!(scalar_result[&PRIMARY_PORT], eval.outputs[&first]);
    assert_eq!(scalar_result[&PRIMARY_PORT], Ok(scalar(9.)));
}

#[test]
fn separate_descriptor_and_unchanged_v1_graph_round_trip() {
    let (graph, boundary, a, b, first, _) = fixture();
    let project = nodes::persistence::Project::new("Cluster", graph.clone());
    let bytes = serde_json::to_vec(&project).unwrap();
    let loaded = nodes::persistence::decode_project(&bytes).unwrap();
    assert_eq!(loaded.graph, graph);
    let manifest = serde_json::to_vec(&boundary).unwrap();
    let restored: ClusterBoundary = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(restored, boundary);
    let upstream = BTreeMap::from([(a, Ok(scalar(2.))), (b, Ok(scalar(4.)))]);
    assert_eq!(
        restored.call(&loaded.graph, first, &upstream, &|| false).unwrap()[&17],
        Ok(scalar(6.))
    );
}

#[test]
fn rejects_stale_ports_wrong_type_and_cancelled_calls() {
    let (graph, boundary, a, b, first, _) = fixture();
    let upstream = BTreeMap::from([(a, Ok(scalar(2.))), (b, Ok(scalar(4.)))]);
    assert!(boundary.call(&graph, first, &upstream, &|| true).is_err());
    assert!(boundary.call(&graph, a, &upstream, &|| false).is_err());
    assert!(boundary.call(&graph, first, &BTreeMap::new(), &|| false).is_err());
    let mut invalid = boundary.clone();
    invalid.outputs[1].id = PRIMARY_PORT;
    assert!(invalid.call(&graph, first, &upstream, &|| false).is_err());
    invalid = boundary.clone();
    invalid.outputs[1].source.node = u64::MAX;
    assert!(invalid.call(&graph, first, &upstream, &|| false).is_err());
    invalid = boundary.clone();
    invalid.outputs[1].source.port = 1;
    assert!(invalid.call(&graph, first, &upstream, &|| false).is_err());
    invalid = boundary.clone();
    invalid.outputs[1].kind = DataType::Point;
    assert!(invalid.call(&graph, first, &upstream, &|| false).is_err());
    assert!(boundary.call(&graph, first, &upstream, &|| false).is_ok());
}
