//! Literal endpoint IDs and distinct numeric values are independent of the catalog.
//! This tests the tagged adapter contract, not unmerged native PortGraph APIs.
use nodes::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::session::PortSession;
use nodes::multi_port::{PortEvaluation, PortEvaluator, PortProject, PortRef, declared_outputs};
use nodes::persistence::Project;
use std::collections::{BTreeMap, BTreeSet};

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn xyz(graph: &mut Graph, node: NodeId, values: [f64; 3]) {
    let node = graph.node_mut(node).unwrap();
    for (axis, value) in ["x", "y", "z"].into_iter().zip(values) {
        node.params.insert(axis.into(), value);
    }
}

fn tree(values: &[f64]) -> Tree {
    let items = values.iter().copied().map(Value::Number).collect();
    Tree {
        branches: BTreeMap::from([(vec![0], items)]),
    }
}

fn numbers(result: &PortEvaluation, source: PortRef) -> Vec<f64> {
    result.outputs[&source]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .map(|value| value.number().unwrap())
        .collect()
}

#[test]
fn catalog_has_unique_scoped_ids_and_literal_builtin_contracts() {
    for &kind in NodeKind::all() {
        let ports = declared_outputs(kind);
        let ids: BTreeSet<_> = ports.iter().map(|port| port.id).collect();
        assert_eq!(ids.len(), ports.len(), "{kind:?}: duplicate output ID");
        let actual: BTreeMap<_, _> = ports.iter().map(|port| (port.id, port.kind)).collect();
        assert_eq!(actual.get(&0), Some(&kind.spec().output), "{kind:?}");
        let regenerated = declared_outputs(kind);
        assert_eq!(regenerated, ports, "{kind:?}: regenerated catalog");
        let mut expected = BTreeMap::from([(0, kind.spec().output)]);
        if kind.spec().output == DataType::Point {
            expected.extend([
                (1, DataType::Number),
                (2, DataType::Number),
                (3, DataType::Number),
            ]);
        }
        if kind == NodeKind::SetDispatch {
            expected.extend([(1, DataType::Any), (2, DataType::Any)]);
        }
        // Main added a stable V output to SurfaceDomain (its primary is U).
        if kind == NodeKind::SurfaceDomain {
            expected.insert(1, DataType::Number);
        }
        assert_eq!(actual, expected, "{kind:?}");
    }

    for kind in [NodeKind::Point, NodeKind::ConstructVector] {
        let primary = declared_outputs(kind)
            .into_iter()
            .find(|port| port.id == 0)
            .unwrap();
        assert_eq!((primary.id, primary.kind), (0, DataType::Point));
    }
    let primary = declared_outputs(NodeKind::SetDispatch)
        .into_iter()
        .find(|port| port.id == 0)
        .unwrap();
    assert_eq!((primary.id, primary.kind), (0, DataType::Any));
}

#[test]
fn renamed_reordered_presentation_and_regenerated_document_keep_exact_routes() {
    let mut graph = Graph::default();
    let point = add(&mut graph, NodeKind::Point);
    let vector = add(&mut graph, NodeKind::ConstructVector);
    let list = add(&mut graph, NodeKind::Number);
    let pattern = add(&mut graph, NodeKind::Number);
    let dispatch = add(&mut graph, NodeKind::SetDispatch);
    xyz(&mut graph, point, [11., -17., 23.]);
    xyz(&mut graph, vector, [31., 37., -41.]);
    graph.bake_node(list, &tree(&[51., 53., 59., 61.])).unwrap();
    graph.bake_node(pattern, &tree(&[1., 0.])).unwrap();

    // Use literal IDs and asymmetric values, never catalog positions or labels.
    let selections: [(NodeId, u32, &[f64]); 8] = [
        (point, 1, &[11.]),
        (point, 2, &[-17.]),
        (point, 3, &[23.]),
        (vector, 1, &[31.]),
        (vector, 2, &[37.]),
        (vector, 3, &[-41.]),
        (dispatch, 1, &[51., 59.]),
        (dispatch, 2, &[53., 61.]),
    ];
    let routes: Vec<_> = selections
        .into_iter()
        .map(|(node, port, expected)| {
            (
                endpoint(node, port),
                add(&mut graph, NodeKind::Reroute),
                expected,
            )
        })
        .collect();
    let mut doc = PortProject::from_legacy(Project::new("port identity", graph)).unwrap();
    doc.connect(PortRef::primary(list), dispatch, "list")
        .unwrap();
    doc.connect(PortRef::primary(pattern), dispatch, "pattern")
        .unwrap();
    let mut session = PortSession::open_tagged(&doc.encode().unwrap()).unwrap();

    // Synthetic presentation change: these are copied public descriptors,
    // not a claim that the current desktop supports custom output labels.
    for &(source, sink, _) in &routes {
        let kind = doc.project.graph.node(source.node).unwrap().kind;
        let mut displayed = declared_outputs(kind);
        displayed.reverse();
        for port in &mut displayed {
            port.label = "同名";
        }
        let selected = displayed.iter().find(|port| port.id == source.port);
        let gesture = session
            .begin_wire(endpoint(source.node, selected.unwrap().id))
            .unwrap();
        assert!(session.finish_wire(gesture, sink, "value").unwrap());
    }

    let mut renamed = session.document().clone();
    let before = renamed.wires.clone();
    let mut evaluator = PortEvaluator::default();
    let initial = evaluator.evaluate(&renamed, &[], &|| false).unwrap();
    for &(source, sink, expected) in &routes {
        assert_eq!(numbers(&initial, source).as_slice(), expected);
        let downstream = numbers(&initial, PortRef::primary(sink));
        assert_eq!(downstream.as_slice(), expected);
        let wired = before
            .iter()
            .any(|wire| wire.from == source && wire.to == sink && wire.input == "value");
        assert!(wired);
    }

    for node in &mut renamed.project.graph.nodes {
        node.name = "同じ表示名".into();
    }
    renamed.project.graph.nodes.reverse();
    assert_eq!(renamed.wires, before);
    renamed.wires.reverse();
    let regenerated = PortProject::decode(&renamed.encode().unwrap()).unwrap();
    assert_eq!(regenerated.wires, renamed.wires);
    let mut requested: Vec<_> = routes.iter().map(|(source, _, _)| *source).collect();
    requested.reverse();
    let result = evaluator
        .evaluate(&regenerated, &requested, &|| false)
        .unwrap();
    for (source, sink, expected) in routes {
        assert_eq!(numbers(&result, source).as_slice(), expected);
        let downstream = numbers(&result, PortRef::primary(sink));
        assert_eq!(downstream.as_slice(), expected);
    }
}

#[test]
fn delete_and_recreate_never_retargets_a_stale_endpoint() {
    let mut graph = Graph::default();
    let original = add(&mut graph, NodeKind::Point);
    let sink = add(&mut graph, NodeKind::Reroute);
    xyz(&mut graph, original, [2., 3., 5.]);
    let old = endpoint(original, 3);
    let mut doc = PortProject::from_legacy(Project::new("regeneration", graph)).unwrap();
    doc.connect(old, sink, "value").unwrap();
    let mut session = PortSession::open_tagged(&doc.encode().unwrap()).unwrap();
    let stale = session.begin_wire(old).unwrap();

    doc.project.graph.remove(original);
    let replacement = add(&mut doc.project.graph, NodeKind::Point);
    xyz(&mut doc.project.graph, replacement, [7., 11., 13.]);
    assert_ne!(original, replacement);
    let new = endpoint(replacement, 3);
    assert_eq!(doc.wires[0].from, old);
    let error = doc.validate().unwrap_err();
    assert!(error.contains("unknown source node"));
    assert!(doc.encode().is_err());

    let changed = doc.replace_input_wire(Some(old), Some(new), sink, "value");
    assert!(changed.unwrap());
    let before = doc.clone();
    let bad = doc.connect(endpoint(replacement, 99), sink, "value");
    assert!(bad.is_err());
    assert_eq!(doc, before);
    session.reopen_tagged(&doc.encode().unwrap()).unwrap();
    assert!(session.finish_wire(stale, sink, "value").is_err());
    assert_eq!(session.document().wires[0].from, new);
    let result = PortEvaluator::default()
        .evaluate(session.document(), &[], &|| false)
        .unwrap();
    assert_eq!(numbers(&result, PortRef::primary(sink)), vec![13.]);
}
