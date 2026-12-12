use nodes::model::{DataType, Graph, NodeId, NodeKind};
use nodes::multi_port::graph::{DynamicOutputStatus, MAX_EXTRA_OUTPUTS, PortGraph, PortGraphError};
use nodes::multi_port::{OutputPort, PortRef, Wire, X_PORT};
use std::collections::BTreeSet;

fn fixture() -> (PortGraph, NodeId, NodeId, NodeId) {
    let mut legacy = Graph::default();
    let source = legacy.add(NodeKind::Number, [0., 0.]).unwrap();
    let target = legacy.add(NodeKind::Add, [0., 0.]).unwrap();
    let other = legacy.add(NodeKind::Add, [0., 0.]).unwrap();
    (legacy.into_port_graph().unwrap(), source, target, other)
}

fn port(id: u32, label: &'static str) -> OutputPort {
    OutputPort {
        id,
        label,
        kind: DataType::Number,
    }
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

#[test]
fn remove_middle_port_preserves_exact_fan_in_and_fan_out() {
    let (mut graph, source, target, other) = fixture();
    let a = port(7, "A");
    let b = port(42, "B");
    let c = port(u32::MAX, "C");
    let pa = endpoint(source, a.id);
    let pb = endpoint(source, b.id);
    let pc = endpoint(source, c.id);
    graph
        .edit_dynamic_outputs(source, &[], &[a, b, c], &[])
        .unwrap();
    graph.connect(pc, target, "a").unwrap();
    graph.connect(pb, target, "a").unwrap();
    graph.connect(pa, target, "a").unwrap();
    graph.connect(pb, other, "b").unwrap();
    graph.connect(pa, other, "a").unwrap();
    let before = graph.clone();
    let affected = vec![
        Wire {
            from: pb,
            to: target,
            input: "a".into(),
        },
        Wire {
            from: pb,
            to: other,
            input: "b".into(),
        },
    ];
    assert_eq!(
        graph.edit_dynamic_outputs(source, &[a, b, c], &[c, a], &[]),
        Err(PortGraphError::StaleRemovedWires(affected.clone()))
    );
    assert_eq!(graph, before);
    let edit = graph
        .edit_dynamic_outputs(source, &[a, b, c], &[c, a], &affected)
        .unwrap();
    assert!(edit.changed);
    assert_eq!(edit.retired, [pb]);
    assert_eq!(edit.disconnected, affected);
    assert_eq!(graph.incoming(target, "a").unwrap(), [pc, pa]);
    assert_eq!(graph.incoming(other, "a").unwrap(), [pa]);
    assert!(graph.incoming(other, "b").unwrap().is_empty());
    assert_eq!(&graph.outputs(source).unwrap()[1..], &[c, a]);
    assert_eq!(
        graph.dynamic_output_status(pb),
        Some(DynamicOutputStatus::Retired)
    );
    assert_eq!(
        graph.output_type(pb),
        Err(PortGraphError::RetiredOutput(pb))
    );
    assert_eq!(
        graph.connect(pb, other, "b"),
        Err(PortGraphError::RetiredOutput(pb))
    );
    assert_eq!(
        graph.reconnect(pb, pa, other, "b"),
        Err(PortGraphError::RetiredOutput(pb))
    );
    let readded = port(99, "B");
    graph
        .edit_dynamic_outputs(source, &[c, a], &[c, readded, a], &[])
        .unwrap();
    assert!(graph.incoming(other, "b").unwrap().is_empty());
    assert_eq!(graph.incoming(target, "a").unwrap(), [pc, pa]);
}

#[test]
fn stale_confirmation_and_invalid_edits_are_atomic() {
    let (mut graph, source, target, other) = fixture();
    let a = port(7, "A");
    let b = port(42, "B");
    graph
        .edit_dynamic_outputs(source, &[], &[a, b], &[])
        .unwrap();
    graph.connect(endpoint(source, a.id), target, "a").unwrap();
    let confirmation = graph.wires().to_vec();
    graph.connect(endpoint(source, a.id), other, "b").unwrap();
    let current = graph.clone();
    assert_eq!(
        graph.edit_dynamic_outputs(source, &[a, b], &[b], &confirmation),
        Err(PortGraphError::StaleRemovedWires(graph.wires().to_vec()))
    );
    assert_eq!(
        graph.edit_dynamic_outputs(source, &[b, a], &[b], &[]),
        Err(PortGraphError::StaleOutputs)
    );
    assert_eq!(
        graph.edit_dynamic_outputs(source, &[a, b], &[a, b, a], &[]),
        Err(PortGraphError::DuplicateOutput(endpoint(source, a.id)))
    );
    let changed = OutputPort {
        kind: DataType::Point,
        ..a
    };
    assert_eq!(
        graph.edit_dynamic_outputs(source, &[a, b], &[changed, b], &[]),
        Err(PortGraphError::OutputTypeChanged(endpoint(source, a.id)))
    );
    assert_eq!(graph, current);
}

#[test]
fn retired_id_is_rejected_by_all_declaration_paths_and_handoff() {
    let (mut graph, source, target, _) = fixture();
    let a = port(7, "A");
    let pa = endpoint(source, a.id);
    graph.edit_dynamic_outputs(source, &[], &[a], &[]).unwrap();
    let snapshot = graph.clone().into_parts();
    graph.edit_dynamic_outputs(source, &[a], &[], &[]).unwrap();
    let retired = graph.clone().into_parts();
    let before = graph.clone();
    assert_eq!(
        graph.edit_dynamic_outputs(source, &[], &[a], &[]),
        Err(PortGraphError::RetiredOutput(pa))
    );
    assert_eq!(
        graph.declare_outputs(source, &[a]),
        Err(PortGraphError::RetiredOutput(pa))
    );
    assert_eq!(
        graph.replace_extra_outputs(source, &[], &[a]),
        Err(PortGraphError::RetiredOutput(pa))
    );
    assert_eq!(
        graph.to_legacy(),
        Err(PortGraphError::NotLegacyRepresentable)
    );
    assert_eq!(graph, before);
    assert_eq!(PortGraph::from_parts(retired.clone()).unwrap(), graph);
    // Whole-model snapshots can restore a specific historical identity, not
    // silently attach its former wires to a different output.
    assert_eq!(
        PortGraph::from_parts(snapshot)
            .unwrap()
            .dynamic_output_status(pa),
        Some(DynamicOutputStatus::Active)
    );
    let mut corrupt = retired.clone();
    corrupt.extra_outputs.insert(source, vec![a]);
    assert_eq!(
        PortGraph::from_parts(corrupt),
        Err(PortGraphError::RetiredOutput(pa))
    );
    let mut dangling = retired;
    dangling.wires.push(Wire {
        from: pa,
        to: target,
        input: "a".into(),
    });
    assert_eq!(
        PortGraph::from_parts(dangling),
        Err(PortGraphError::RetiredOutput(pa))
    );
}

#[test]
fn fixed_ids_and_fixed_extra_descriptors_are_not_dynamic() {
    let mut legacy = Graph::default();
    let source = legacy.add(NodeKind::Point, [0., 0.]).unwrap();
    let mut graph = legacy.into_port_graph().unwrap();
    let fixed = port(100, "Fixed");
    let dynamic = port(101, "Dynamic");
    let builtins = graph.outputs(source).unwrap();
    graph.declare_outputs(source, &[fixed]).unwrap();
    graph
        .edit_dynamic_outputs(source, &[fixed], &[fixed, dynamic], &[])
        .unwrap();
    let before = graph.clone();
    for id in [0, X_PORT] {
        assert_eq!(
            graph.edit_dynamic_outputs(
                source,
                &[fixed, dynamic],
                &[fixed, dynamic, port(id, "Invalid")],
                &[]
            ),
            Err(PortGraphError::FixedOutput(endpoint(source, id)))
        );
    }
    assert_eq!(
        graph.edit_dynamic_outputs(source, &[fixed, dynamic], &[dynamic], &[]),
        Err(PortGraphError::FixedOutput(endpoint(source, fixed.id)))
    );
    assert_eq!(graph, before);
    graph
        .edit_dynamic_outputs(source, &[fixed, dynamic], &[fixed], &[])
        .unwrap();
    assert_eq!(&graph.outputs(source).unwrap()[..builtins.len()], &builtins);
}

#[test]
fn lifetime_limit_and_node_removal_preserve_identity_safety() {
    let (mut graph, source, _, _) = fixture();
    let a = port(1, "A");
    graph.edit_dynamic_outputs(source, &[], &[a], &[]).unwrap();
    graph.edit_dynamic_outputs(source, &[a], &[], &[]).unwrap();
    let too_many = vec![port(2, "B"); MAX_EXTRA_OUTPUTS];
    let before = graph.clone();
    assert_eq!(
        graph.edit_dynamic_outputs(source, &[], &too_many, &[]),
        Err(PortGraphError::OutputLimit)
    );
    assert_eq!(
        graph.declare_outputs(source, &too_many),
        Err(PortGraphError::OutputLimit)
    );
    assert_eq!(graph, before);
    graph.remove_nodes(&BTreeSet::from([source])).unwrap();
    assert_eq!(graph.dynamic_output_status(endpoint(source, a.id)), None);
    let next = graph.add_node(NodeKind::Number, [0., 0.]).unwrap();
    assert_ne!(source, next);
    graph.edit_dynamic_outputs(next, &[], &[a], &[]).unwrap();
    assert_eq!(
        graph.dynamic_output_status(endpoint(next, a.id)),
        Some(DynamicOutputStatus::Active)
    );
}

#[test]
fn fresh_id_allocator_and_invalid_ledger_are_independent_of_display_order() {
    let (mut graph, source, target, _) = fixture();
    let a = port(1, "Same");
    let b = port(u32::MAX, "Same");
    assert_eq!(graph.next_dynamic_output_id(source).unwrap(), 1);
    graph
        .edit_dynamic_outputs(source, &[], &[a, b], &[])
        .unwrap();
    graph.connect(endpoint(source, b.id), target, "a").unwrap();
    let wires = graph.wires().to_vec();
    let renamed = OutputPort {
        label: "Renamed",
        ..b
    };
    graph
        .edit_dynamic_outputs(source, &[a, b], &[renamed, a], &[])
        .unwrap();
    assert_eq!(graph.wires(), wires.as_slice());
    assert!(
        !graph
            .edit_dynamic_outputs(source, &[renamed, a], &[renamed, a], &[])
            .unwrap()
            .changed
    );
    graph
        .edit_dynamic_outputs(source, &[renamed, a], &[renamed], &[])
        .unwrap();
    assert_eq!(graph.next_dynamic_output_id(source).unwrap(), 2);
    let missing = endpoint(source, 3);
    assert_eq!(
        graph.output_type(missing),
        Err(PortGraphError::UnknownOutput(missing))
    );
    let mut invalid = graph.clone().into_parts();
    invalid
        .dynamic_outputs
        .insert(missing, DynamicOutputStatus::Active);
    assert_eq!(
        PortGraph::from_parts(invalid),
        Err(PortGraphError::InvalidDynamicOutput(missing))
    );
    let primary = PortRef::primary(source);
    let mut invalid = graph.clone().into_parts();
    invalid
        .dynamic_outputs
        .insert(primary, DynamicOutputStatus::Retired);
    assert_eq!(
        PortGraph::from_parts(invalid),
        Err(PortGraphError::FixedOutput(primary))
    );
    assert_eq!(graph.wires(), wires.as_slice());
}
