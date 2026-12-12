use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{
    self, DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, PortProject, PortRef, X_PORT,
};
use nodes::persistence::Project;
use std::collections::BTreeMap;

fn tree(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(p, v)| (p.to_vec(), v.iter().copied().map(Value::Number).collect()))
            .collect(),
    }
}
fn path_bits(t: &Tree) -> BTreeMap<Vec<u32>, Vec<u64>> {
    t.branches
        .iter()
        .map(|(p, v)| {
            (
                p.clone(),
                v.iter().map(|x| x.number().unwrap().to_bits()).collect(),
            )
        })
        .collect()
}
#[test]
fn dispatch_axes_have_independent_sparse_outputs_and_ignore_the_legacy_side_wire() {
    let mut g = Graph::default();
    let list = g.add(NodeKind::Number, [0., 0.]).unwrap();
    let pattern = g.add(NodeKind::Number, [0., 180.]).unwrap();
    let side = g.add(NodeKind::Number, [0., 360.]).unwrap();
    let dispatch = g.add(NodeKind::SetDispatch, [280., 0.]).unwrap();
    let x_src = g.add(NodeKind::Point, [280., 360.]).unwrap();
    g.node_mut(x_src).unwrap().params.insert("x".into(), 91.);
    let a_sink = g.add(NodeKind::Reroute, [560., 0.]).unwrap();
    let b_sink = g.add(NodeKind::Reroute, [560., 180.]).unwrap();
    let x_sink = g.add(NodeKind::Reroute, [560., 360.]).unwrap();
    let p = &[2, 3];
    let empty = &[5];
    let q = &[9];
    g.bake_node(
        list,
        &tree(&[(p, &[10., 20., 30.]), (empty, &[]), (q, &[40., 50.])]),
    )
    .unwrap();
    g.bake_node(pattern, &tree(&[(&[0], &[1., 0.])])).unwrap();
    g.node_mut(side).unwrap().params.insert("value".into(), 0.);
    let mut doc = PortProject::from_legacy(Project::new("分岐の独立した出力", g)).unwrap();
    let [a, b] = [DISPATCH_A_PORT, DISPATCH_B_PORT].map(|port| PortRef {
        node: dispatch,
        port,
    });
    let x = PortRef {
        node: x_src,
        port: X_PORT,
    };
    assert_eq!(x.port, a.port);
    for (source, key) in [(list, "list"), (pattern, "pattern"), (side, "side")] {
        doc.connect(PortRef::primary(source), dispatch, key)
            .unwrap();
    }
    for (source, sink) in [(a, a_sink), (b, b_sink), (x, x_sink)] {
        doc.connect(source, sink, "value").unwrap();
    }
    let bytes = doc.encode().unwrap();
    let mut doc = PortProject::decode(&bytes).unwrap();
    assert_eq!(doc.encode().unwrap(), bytes);
    assert!(doc.to_legacy().is_err());
    assert!(doc.materialize_point_ports_for_legacy_copy().is_err());

    let mut evaluator = PortEvaluator::default();
    let expected_a = path_bits(&tree(&[(p, &[10., 30.]), (empty, &[]), (q, &[40.])]));
    let expected_b = path_bits(&tree(&[(p, &[20.]), (empty, &[]), (q, &[50.])]));
    let expected_x = path_bits(&Tree::single(Value::Number(91.)));
    let read =
        |out: &multi_port::PortEvaluation, port| path_bits(out.outputs[&port].as_ref().unwrap());
    for selector in [0., 1.] {
        doc.project
            .graph
            .node_mut(side)
            .unwrap()
            .params
            .insert("value".into(), selector);
        let out = evaluator.evaluate(&doc, &[], &|| false).unwrap();
        for (source, sink, expected) in [
            (a, a_sink, &expected_a),
            (b, b_sink, &expected_b),
            (x, x_sink, &expected_x),
        ] {
            assert_eq!(&read(&out, source), expected);
            assert_eq!(&read(&out, PortRef::primary(sink)), expected);
            if selector == 1. {
                assert!(out.timings[&source].cached);
                assert!(out.timings[&PortRef::primary(sink)].cached);
            }
        }
        assert_eq!(
            &read(&out, PortRef::primary(dispatch)),
            if selector == 0. {
                &expected_a
            } else {
                &expected_b
            }
        );
    }

    // Mute only the B consumer. Both authored wires and named producer
    // outputs must survive the persisted project; the mute is node-local.
    doc.project.graph.node_mut(b_sink).unwrap().off = true;
    let muted_bytes = doc.encode().unwrap();
    let mut loaded = PortProject::decode(&muted_bytes).unwrap();
    assert_eq!(loaded.encode().unwrap(), muted_bytes);
    assert_eq!(loaded.wires, doc.wires);
    assert!(loaded.project.graph.node(b_sink).unwrap().off);
    assert!(!loaded.project.graph.node(a_sink).unwrap().off);

    let mut fresh = PortEvaluator::default();
    let muted = fresh.evaluate(&loaded, &[], &|| false).unwrap();
    assert_eq!(read(&muted, PortRef::primary(a_sink)), expected_a);
    assert_eq!(read(&muted, b), expected_b);
    assert!(read(&muted, PortRef::primary(b_sink)).is_empty());

    loaded.project.graph.node_mut(b_sink).unwrap().off = false;
    let enabled = fresh.evaluate(&loaded, &[], &|| false).unwrap();
    assert_eq!(read(&enabled, PortRef::primary(a_sink)), expected_a);
    assert_eq!(read(&enabled, PortRef::primary(b_sink)), expected_b);
}
