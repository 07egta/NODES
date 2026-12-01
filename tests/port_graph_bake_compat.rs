use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, Wire, X_PORT};
use nodes::persistence::Project;

fn make() -> (PortProject, PortRef, PortRef, NodeId, NodeId) {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let fixed = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    let live = graph.add(NodeKind::Add, [0.; 2]).unwrap();
    graph
        .bake_node(point, &Tree::single(Value::Point([3., 7., 11.])))
        .unwrap();
    graph.connect(number, fixed, "a").unwrap();
    graph
        .bake_node(fixed, &Tree::single(Value::Number(77.)))
        .unwrap();
    assert!(
        graph
            .connect(number, fixed, "a")
            .unwrap_err()
            .contains("固定")
    );
    (
        PortProject::from_legacy(Project::new("frozen ports", graph)).unwrap(),
        PortRef::primary(number),
        PortRef {
            node: point,
            port: X_PORT,
        },
        fixed,
        live,
    )
}

#[test]
fn frozen_input_rewire_is_atomic_but_frozen_point_output_can_feed_a_live_node() {
    let (document, primary, x, frozen, live) = make();
    let mut doc = PortProject::decode(&document.encode().unwrap()).unwrap();
    assert_eq!(
        doc.to_legacy().unwrap().graph.node(frozen).unwrap().baked,
        document.project.graph.node(frozen).unwrap().baked
    );
    doc.connect(x, live, "a").unwrap();
    let before = doc.clone();
    for source in [primary, x] {
        let result = doc.connect(source, frozen, "a");
        assert!(
            result.as_ref().is_err_and(|error| error.contains("baked")),
            "got {result:?}"
        );
        assert_eq!(doc, before);
    }
    let doc = PortProject::decode(&doc.encode().unwrap()).unwrap();
    let eval = PortEvaluator::default()
        .evaluate(&doc, &[x], &|| false)
        .unwrap();
    for (port, expected) in [
        (x, 3.),
        (PortRef::primary(frozen), 77.),
        (PortRef::primary(live), 13.),
    ] {
        assert_eq!(
            eval.outputs[&port],
            Ok(Tree::single(Value::Number(expected)))
        );
    }
}

#[test]
fn previously_saved_frozen_wires_roundtrip_without_blocking_other_work() {
    let (base, primary, x, frozen, live) = make();
    // Older .morph inputs are still retained by legacy migration, even if
    // someone previously constructed a wire on an already baked node.
    let mut v1 = base.to_legacy().unwrap();
    v1.graph
        .node_mut(frozen)
        .unwrap()
        .inputs
        .insert("a".into(), primary.node);
    let v1_bytes = serde_json::to_vec(&v1).unwrap();
    let v1_migrated = PortProject::decode(&v1_bytes).unwrap();
    assert_eq!(v1_migrated.to_legacy().unwrap(), v1);

    for mut previous in [v1_migrated, {
        let mut v2 = base;
        v2.wires.push(Wire {
            from: x,
            to: frozen,
            input: "a".into(),
        });
        v2
    }] {
        // These are the old endpoint schema bytes, with no new flags or rewrite.
        let bytes = serde_json::to_vec(&previous).unwrap();
        let mut saved = PortProject::decode(&bytes).unwrap();
        assert_eq!(saved, previous);
        previous.connect(x, live, "a").unwrap();
        saved.connect(x, live, "a").unwrap();
        let saved = PortProject::decode(&saved.encode().unwrap()).unwrap();
        assert_eq!(saved, previous);
        let result = PortEvaluator::default()
            .evaluate(&saved, &[x], &|| false)
            .unwrap();
        assert_eq!(
            result.outputs[&PortRef::primary(frozen)],
            Ok(Tree::single(Value::Number(77.)))
        );
        assert_eq!(
            result.outputs[&PortRef::primary(live)],
            Ok(Tree::single(Value::Number(13.)))
        );
        assert_eq!(
            saved.wires.iter().filter(|wire| wire.to == frozen).count(),
            1
        );
    }
}
