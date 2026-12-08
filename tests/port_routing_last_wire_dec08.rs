//! Regression for the historical high-NodeId sequential adapter fallback.
//! Adding/removing requested endpoints shifts transient IDs in this mode.
//! Ordinary stable-ID fanout and last-wire tests are owned by other fixtures.

use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::Project;

fn check(
    evaluator: &mut PortEvaluator,
    doc: &PortProject,
    requested: &[PortRef],
    expected: &[(PortRef, f64)],
    absent: &[PortRef],
) {
    let warm = evaluator.evaluate_safe(doc, requested, &|| false).unwrap();
    let cold = PortEvaluator::default()
        .evaluate_safe(doc, requested, &|| false)
        .unwrap();
    assert!(!warm.cancelled && !cold.cancelled);
    assert_eq!(warm.outputs, cold.outputs);
    for &(port, number) in expected {
        assert_eq!(
            warm.outputs[&port].as_ref().unwrap(),
            &Tree::single(Value::Number(number)),
            "wrong value or tree at {port:?}"
        );
        assert!(warm.timings.contains_key(&port));
    }
    for port in absent {
        assert!(!warm.outputs.contains_key(port), "stale output {port:?}");
        assert!(!warm.timings.contains_key(port), "stale timing {port:?}");
    }
}

#[test]
fn sequential_adapter_ids_can_be_reused_without_cross_port_cache_aliases() {
    let mut graph = Graph::default();
    // The existing lowering deliberately falls back to sequential transient
    // IDs when historical authored IDs exceed its stable runtime namespace.
    graph.next_id = (1_u64 << 63) + 1;
    let p = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let q = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    for (id, values) in [(p, [3., 17., 29.]), (q, [71., -11., 43.])] {
        let node = graph.node_mut(id).unwrap();
        for (key, value) in ["x", "y", "z"].into_iter().zip(values) {
            node.params.insert(key.into(), value);
        }
    }
    let left = graph.add(NodeKind::Subtract, [0., 0.]).unwrap();
    let right = graph.add(NodeKind::Subtract, [0., 0.]).unwrap();
    let [x, y, z] = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: p, port });
    let [qx, qy, qz] = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: q, port });
    let l = PortRef::primary(left);
    let r = PortRef::primary(right);
    let mut doc = PortProject::from_legacy(Project::new("high ID routes", graph)).unwrap();
    for (source, target, key) in [
        (z, left, "a"),
        (qx, left, "b"),
        (qx, right, "a"),
        (z, right, "b"),
    ] {
        doc.connect(source, target, key).unwrap();
    }

    let mut evaluator = PortEvaluator::default();
    let base = [(z, 29.), (qx, 71.), (l, -42.), (r, 42.)];
    let unused = [x, y, qy, qz];
    check(&mut evaluator, &doc, &[], &base, &unused);
    let wires = doc.wires.clone();

    // Needed ports are sorted by full PortRef. Inserting X before Z shifts
    // both connected adapters; substituting Y reuses X's transient slot.
    // Releasing all requests shifts Z and Q.X back into earlier slots.
    for (request, value, absent) in [(x, 3., y), (y, 17., x), (x, 3., y)] {
        let expected = [(request, value), base[0], base[1], base[2], base[3]];
        check(
            &mut evaluator,
            &doc,
            &[request, request],
            &expected,
            &[absent, qy, qz],
        );
    }
    check(&mut evaluator, &doc, &[], &base, &unused);
    assert_eq!(doc.wires, wires);

    // Replace the last Z wire without dropping its sibling early. The same
    // sequential IDs now describe X and Q.X rather than Z and Q.X.
    let changed = doc
        .replace_input_wire(Some(z), Some(x), left, "a")
        .unwrap();
    assert!(changed);
    check(
        &mut evaluator,
        &doc,
        &[],
        &[(x, 3.), (z, 29.), (qx, 71.), (l, -68.), (r, 42.)],
        &[y, qy, qz],
    );
    let changed = doc
        .replace_input_wire(Some(z), Some(x), right, "b")
        .unwrap();
    assert!(changed);
    let changed = [(x, 3.), (qx, 71.), (l, -68.), (r, 68.)];
    check(&mut evaluator, &doc, &[], &changed, &[y, z, qy, qz]);

    // While Z is disconnected, edit it, inspect it, release, and reconnect.
    // A cached value of 29 must not be returned in the reused slot.
    doc.project
        .graph
        .node_mut(p)
        .unwrap()
        .params
        .insert("z".into(), 47.);
    check(
        &mut evaluator,
        &doc,
        &[z],
        &[(x, 3.), (z, 47.), (qx, 71.), (l, -68.), (r, 68.)],
        &[y, qy, qz],
    );
    check(&mut evaluator, &doc, &[], &changed, &[y, z, qy, qz]);
    let restored = doc
        .replace_input_wire(Some(x), Some(z), right, "b")
        .unwrap();
    assert!(restored);
    check(
        &mut evaluator,
        &doc,
        &[],
        &[(x, 3.), (z, 47.), (qx, 71.), (l, -68.), (r, 24.)],
        &[y, qy, qz],
    );
}
