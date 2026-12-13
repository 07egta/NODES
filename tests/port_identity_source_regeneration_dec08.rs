//! Complement to the catalog/duplicate-ID audit: source state regeneration.
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::session::PortSession;
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, declared_outputs};
use nodes::persistence::Project;

fn port(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn numbers(doc: &PortProject, endpoints: &[PortRef]) -> Vec<Vec<f64>> {
    let result = PortEvaluator::default()
        .evaluate(doc, endpoints, &|| false)
        .unwrap();
    assert!(!result.cancelled);
    endpoints
        .iter()
        .map(|endpoint| {
            result.outputs[endpoint]
                .as_ref()
                .unwrap()
                .branches
                .values()
                .flatten()
                .map(|value| value.number().unwrap())
                .collect()
        })
        .collect()
}

#[test]
fn vector_bake_and_unbake_regenerate_values_without_reassigning_output_ids() {
    let mut graph = Graph::default();
    let vector = graph.add(NodeKind::ConstructVector, [0., 0.]).unwrap();
    let sinks = [0., 200., 400.].map(|y| graph.add(NodeKind::Reroute, [400., y]).unwrap());
    let set_live = |graph: &mut Graph, values: [f64; 3]| {
        let node = graph.node_mut(vector).unwrap();
        for (axis, value) in ["x", "y", "z"].into_iter().zip(values) {
            node.params.insert(axis.into(), value);
        }
    };
    set_live(&mut graph, [2., 7., 19.]);
    let mut doc = PortProject::from_legacy(Project::new("regeneration", graph)).unwrap();
    // Literal numeric IDs; never infer an ID from the descriptor position.
    let sources = [1, 2, 3].map(|id| port(vector, id));
    let consumers = sinks.map(PortRef::primary);
    for (source, sink) in sources.into_iter().zip(sinks) {
        doc.connect(source, sink, "value").unwrap();
    }
    let routes = doc.wires.clone();
    let assert_state = |doc: &PortProject, expected: [f64; 3]| {
        let reopened = PortProject::decode(&doc.encode().unwrap()).unwrap();
        assert_eq!(reopened.wires, routes);
        assert_eq!(reopened.project.graph.node(vector).unwrap().id, vector);
        let expected = expected.map(|value| vec![value]);
        assert_eq!(numbers(&reopened, &sources), expected);
        assert_eq!(numbers(&reopened, &consumers), expected);
    };
    assert_state(&doc, [2., 7., 19.]);

    doc.project
        .graph
        .bake_node(vector, &Tree::single(Value::Point([23., -29., 31.])))
        .unwrap();
    // Editing display metadata and regenerating a frozen source must not
    // remap the output identity, even with indistinguishable node labels.
    for node in &mut doc.project.graph.nodes {
        node.name = "同じ表示名".into();
    }
    doc.project.graph.nodes.reverse();
    set_live(&mut doc.project.graph, [41., 43., -47.]);
    assert_state(&doc, [23., -29., 31.]);
    doc.project.graph.unbake_node(vector).unwrap();
    assert_state(&doc, [41., 43., -47.]);
}

#[test]
fn frozen_dispatch_refuses_named_gestures_without_aliasing_the_primary() {
    let mut graph = Graph::default();
    let dispatch = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
    let list = graph.add(NodeKind::Number, [0., 200.]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0., 400.]).unwrap();
    let primary_sink = graph.add(NodeKind::Reroute, [400., 0.]).unwrap();
    let a_sink = graph.add(NodeKind::Reroute, [400., 200.]).unwrap();
    let b_sink = graph.add(NodeKind::Reroute, [400., 400.]).unwrap();
    let values = |items: &[f64]| Tree {
        branches: std::collections::BTreeMap::from([(
            vec![0],
            items.iter().copied().map(Value::Number).collect(),
        )]),
    };
    graph.bake_node(dispatch, &values(&[97.])).unwrap();
    graph
        .bake_node(list, &values(&[11., 23., 37., 53.]))
        .unwrap();
    graph.bake_node(pattern, &values(&[1., 0.])).unwrap();
    let project = Project::new("frozen Dispatch", graph);
    let mut doc = PortProject::from_legacy(project).unwrap();
    let primary = port(dispatch, 0);
    let a = port(dispatch, 1);
    let b = port(dispatch, 2);
    let mut declared = declared_outputs(NodeKind::SetDispatch);
    declared.sort_by_key(|output| output.id);
    assert_eq!(
        declared.iter().map(|output| output.id).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    doc.connect(primary, primary_sink, "value").unwrap();
    let bytes = doc.encode().unwrap();
    let mut session = PortSession::open_tagged(&bytes).unwrap();
    let lease = session.lease();
    for (source, sink) in [(a, a_sink), (b, b_sink)] {
        let error = session.begin_wire(source).err().expect("unavailable lane");
        assert!(error.contains("unbake"), "{error}");
        assert!(doc.connect(source, sink, "value").is_err());
        assert_eq!(doc.encode().unwrap(), bytes);
        assert!(
            PortEvaluator::default()
                .evaluate(&doc, &[source], &|| false)
                .is_err()
        );
    }
    assert!(session.lease_is_current(&lease));
    assert!(!session.can_undo());
    assert!(!session.can_redo());
    assert_eq!(session.encoded(), bytes.as_slice());
    let frozen_endpoints = [primary, PortRef::primary(primary_sink)];
    assert_eq!(
        numbers(session.document(), &frozen_endpoints),
        vec![vec![97.], vec![97.]]
    );

    // Regenerate the actual authored source, retaining its NodeId. A fresh
    // session must expose the original named IDs, never new row indices.
    doc.project.graph.unbake_node(dispatch).unwrap();
    doc.connect(PortRef::primary(list), dispatch, "list")
        .unwrap();
    doc.connect(PortRef::primary(pattern), dispatch, "pattern")
        .unwrap();
    session.reopen_tagged(&doc.encode().unwrap()).unwrap();
    assert!(!session.lease_is_current(&lease));
    let mut regenerated = declared_outputs(NodeKind::SetDispatch);
    regenerated.sort_by_key(|output| output.id);
    assert_eq!(regenerated, declared);
    for (source, sink) in [(b, b_sink), (a, a_sink)] {
        let gesture = session.begin_wire(source).unwrap();
        assert!(session.finish_wire(gesture, sink, "value").unwrap());
    }
    let reopened = PortProject::decode(session.encoded()).unwrap();
    let named_endpoints = [a, b, PortRef::primary(a_sink), PortRef::primary(b_sink)];
    assert_eq!(
        numbers(&reopened, &named_endpoints),
        vec![
            vec![11., 37.],
            vec![23., 53.],
            vec![11., 37.],
            vec![23., 53.]
        ]
    );
    for (source, sink) in [(primary, primary_sink), (a, a_sink), (b, b_sink)] {
        assert!(
            reopened
                .wires
                .iter()
                .any(|wire| { wire.from == source && wire.to == sink && wire.input == "value" })
        );
    }
}
