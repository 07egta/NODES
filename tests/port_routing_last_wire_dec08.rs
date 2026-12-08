//! Exact endpoint routing through last-wire removal and reattachment.
//! Exercise the existing tagged adapter, not a second/native evaluator.

use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::Project;

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn check(
    evaluator: &mut PortEvaluator,
    doc: &PortProject,
    requested: &[PortRef],
    expected: &[(PortRef, f64)],
    absent: &[PortRef],
) {
    // Check the incremental path and a fresh reference against literal values,
    // not merely against each other (both could otherwise misroute equally).
    let mut fresh = PortEvaluator::default();
    for engine in [evaluator, &mut fresh] {
        let result = engine.evaluate_safe(doc, requested, &|| false).unwrap();
        assert!(!result.cancelled);
        for &(port, number) in expected {
            assert_eq!(
                result.outputs.get(&port),
                Some(&Ok(Tree::single(Value::Number(number)))),
                "wrong value or tree at {port:?}"
            );
            assert!(result.timings.contains_key(&port));
        }
        for port in absent {
            assert!(!result.outputs.contains_key(port), "stale output {port:?}");
            assert!(!result.timings.contains_key(port), "stale timing {port:?}");
        }
    }
}

fn routing_lifecycle(first_id: Option<NodeId>) {
    let mut graph = Graph::default();
    if let Some(id) = first_id {
        graph.next_id = id;
    }
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let other = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    for (id, values) in [(point, [3., 17., 29.]), (other, [71., -11., 43.])] {
        for (key, value) in ["x", "y", "z"].into_iter().zip(values) {
            graph.node_mut(id).unwrap().params.insert(key.into(), value);
        }
    }
    let left = graph.add(NodeKind::Subtract, [0., 0.]).unwrap();
    let right = graph.add(NodeKind::Subtract, [0., 0.]).unwrap();
    let cross = graph.add(NodeKind::Subtract, [0., 0.]).unwrap();
    graph
        .node_mut(left)
        .unwrap()
        .params
        .insert("a".into(), 101.);

    let x = endpoint(point, X_PORT);
    let y = endpoint(point, Y_PORT);
    let z = endpoint(point, Z_PORT);
    let other_x = endpoint(other, X_PORT);
    let other_y = endpoint(other, Y_PORT);
    let other_z = endpoint(other, Z_PORT);
    let l = PortRef::primary(left);
    let r = PortRef::primary(right);
    let c = PortRef::primary(cross);
    let mut doc = PortProject::from_legacy(Project::new("endpoint lifecycle", graph)).unwrap();

    // Noncommutative consumers detect a/b swaps; two producers with the same
    // numeric PortId detect accidental lookup by port alone.
    for (source, target, key) in [
        (x, left, "a"),
        (y, left, "b"),
        (y, right, "a"),
        (x, right, "b"),
        (other_x, cross, "a"),
        (x, cross, "b"),
    ] {
        doc.connect(source, target, key).unwrap();
    }
    let mut evaluator = PortEvaluator::default();
    let initial = [
        (x, 3.),
        (y, 17.),
        (other_x, 71.),
        (l, -14.),
        (r, 14.),
        (c, 68.),
    ];
    check(&mut evaluator, &doc, &[], &initial, &[z, other_y, other_z]);
    // Delete just one of three X branches. The other two must still resolve X.
    assert!(
        doc.replace_input_wire(Some(x), None, left, "a")
            .unwrap()
    );
    check(
        &mut evaluator,
        &doc,
        &[],
        &[
            (x, 3.),
            (y, 17.),
            (other_x, 71.),
            (l, 84.),
            (r, 14.),
            (c, 68.),
        ],
        &[z, other_y, other_z],
    );
    assert!(
        doc.replace_input_wire(Some(x), Some(y), right, "b")
            .unwrap()
    );
    assert!(
        doc.replace_input_wire(Some(x), Some(y), cross, "b")
            .unwrap()
    );

    // X is no longer connected. Its old cache entry must not appear as a
    // published output. A different producer's X remains connected.
    let detached = [(y, 17.), (other_x, 71.), (l, 84.), (r, 0.), (c, 54.)];
    let wires = doc.wires.clone();
    check(
        &mut evaluator,
        &doc,
        &[],
        &detached,
        &[x, z, other_y, other_z],
    );
    check(
        &mut evaluator,
        &doc,
        &[z, x, z],
        &[
            (x, 3.),
            (y, 17.),
            (z, 29.),
            (other_x, 71.),
            (l, 84.),
            (r, 0.),
            (c, 54.),
        ],
        &[other_y, other_z],
    );
    check(
        &mut evaluator,
        &doc,
        &[],
        &detached,
        &[x, z, other_y, other_z],
    );
    assert_eq!(doc.wires, wires);

    // Edit the disconnected producer, inspect it, then reconnect it. A
    // previously cached X must never be substituted for the new value.
    doc.project
        .graph
        .node_mut(point)
        .unwrap()
        .params
        .insert("x".into(), 41.);
    check(
        &mut evaluator,
        &doc,
        &[x],
        &[
            (x, 41.),
            (y, 17.),
            (other_x, 71.),
            (l, 84.),
            (r, 0.),
            (c, 54.),
        ],
        &[z, other_y, other_z],
    );
    assert_eq!(doc.wires, wires);
    assert!(
        doc.replace_input_wire(None, Some(x), left, "a")
            .unwrap()
    );
    check(
        &mut evaluator,
        &doc,
        &[],
        &[
            (x, 41.),
            (y, 17.),
            (other_x, 71.),
            (l, 24.),
            (r, 0.),
            (c, 54.),
        ],
        &[z, other_y, other_z],
    );
}

#[test]
fn last_wire_lifecycle_with_stable_runtime_ids() {
    routing_lifecycle(None);
}

#[test]
fn last_wire_lifecycle_with_sequential_runtime_ids() {
    // Existing documented fallback for historical high authored IDs. Adding
    // and removing requested axes changes the transient sequential ID layout.
    routing_lifecycle(Some((1_u64 << 63) + 1));
}
