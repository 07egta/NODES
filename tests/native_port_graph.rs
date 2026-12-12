use nodes::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::graph::{
    ExtraOutputs, InputReplacement, MAX_EXTRA_OUTPUTS, MAX_INPUT_EDITS, MAX_PORT_WIRES, PortGraph,
    PortGraphError, PortGraphParts, PortTrees,
};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, OutputPort, PortProject, PortRef, Wire, X_PORT, Y_PORT,
    Z_PORT,
};
use nodes::persistence::Project;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

#[test]
fn legacy_primary_graph_round_trip_keeps_metadata_and_ids() {
    let mut legacy = Graph::default();
    let a = add(&mut legacy, NodeKind::Number);
    let b = add(&mut legacy, NodeKind::Add);
    legacy.connect(a, b, "a").unwrap();
    legacy.connect(a, b, "b").unwrap();
    legacy.node_mut(b).unwrap().name = "sum".into();
    let native = legacy.clone().into_port_graph().unwrap();
    assert!(native.metadata().nodes.iter().all(|n| n.inputs.is_empty()));
    assert_eq!(native.incoming(b, "a").unwrap(), [PortRef::primary(a)]);
    assert_eq!(native.to_legacy().unwrap(), legacy);
    assert_eq!(
        PortGraph::from_parts(native.clone().into_parts()).unwrap(),
        native
    );
}

#[test]
fn xyz_and_dispatch_have_distinct_stable_endpoints() {
    let mut legacy = Graph::default();
    let p = add(&mut legacy, NodeKind::Point);
    let d = add(&mut legacy, NodeKind::SetDispatch);
    let target = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    let sources = [
        endpoint(p, Z_PORT),
        endpoint(d, DISPATCH_B_PORT),
        endpoint(p, X_PORT),
        endpoint(d, DISPATCH_A_PORT),
        endpoint(p, Y_PORT),
    ];
    for source in sources {
        native.connect(source, target, "a").unwrap();
    }
    assert_eq!(native.incoming(target, "a").unwrap(), sources);
    assert_eq!(
        native.to_legacy(),
        Err(PortGraphError::NotLegacyRepresentable)
    );
    assert_eq!(
        native
            .outputs(p)
            .unwrap()
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        [0, X_PORT, Y_PORT, Z_PORT]
    );
}

#[test]
fn arbitrary_declared_output_ids_are_not_socket_indices() {
    let mut legacy = Graph::default();
    let source = add(&mut legacy, NodeKind::Number);
    let target = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    let ports: Vec<_> = (0..12)
        .map(|i| OutputPort {
            id: u32::MAX - i * 10,
            label: "Additional",
            kind: DataType::Number,
        })
        .collect();
    native.declare_outputs(source, &ports).unwrap();
    for port in &ports {
        native
            .connect(endpoint(source, port.id), target, "a")
            .unwrap();
    }
    let before = native.clone();
    assert!(matches!(
        native.declare_outputs(source, &ports[..1]),
        Err(PortGraphError::DuplicateOutput(_))
    ));
    assert_eq!(native, before);
    assert_eq!(native.outputs(source).unwrap().len(), 13);
    let expected: Vec<_> = ports.iter().map(|p| endpoint(source, p.id)).collect();
    assert_eq!(native.incoming(target, "a").unwrap(), expected);
    assert_eq!(
        PortGraph::from_parts(native.clone().into_parts()).unwrap(),
        native
    );
    assert_eq!(
        native.to_legacy(),
        Err(PortGraphError::NotLegacyRepresentable)
    );
}

#[test]
fn ordered_edits_are_atomic_and_compare_full_endpoints() {
    let mut legacy = Graph::default();
    let p = add(&mut legacy, NodeKind::Point);
    let q = add(&mut legacy, NodeKind::Number);
    let target = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    let x = endpoint(p, X_PORT);
    let y = endpoint(p, Y_PORT);
    let z = endpoint(p, Z_PORT);
    let n = PortRef::primary(q);
    native.connect(x, target, "a").unwrap();
    native.connect(n, target, "b").unwrap();
    native.connect(y, target, "a").unwrap();
    let before = native.clone();
    assert!(matches!(
        native.connect(x, target, "a"),
        Err(PortGraphError::DuplicateWire(_))
    ));
    assert!(matches!(
        native.reconnect(y, x, target, "a"),
        Err(PortGraphError::DuplicateWire(_))
    ));
    assert_eq!(
        native.replace_inputs(target, "a", &[y, x], &[z]),
        Err(PortGraphError::StaleInput)
    );
    assert_eq!(native, before);
    assert!(native.reconnect(x, z, target, "a").unwrap());
    assert_eq!(native.incoming(target, "a").unwrap(), [z, y]);
    assert!(
        native
            .replace_inputs(target, "a", &[z, y], &[y, z])
            .unwrap()
    );
    assert!(!native.reconnect(y, y, target, "a").unwrap());
    assert!(native.disconnect(y, target, "a").unwrap());
    assert!(!native.disconnect(y, target, "a").unwrap());
    assert_eq!(native.incoming(target, "a").unwrap(), [z]);
    assert_eq!(native.incoming(target, "b").unwrap(), [n]);
    assert!(native.replace_inputs(target, "a", &[z], &[]).unwrap());
    assert!(native.incoming(target, "a").unwrap().is_empty());
}

#[test]
fn rejects_invalid_ports_types_nodes_and_cycles_without_mutation() {
    let mut legacy = Graph::default();
    let p = add(&mut legacy, NodeKind::Point);
    let a = add(&mut legacy, NodeKind::Add);
    let b = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    native.connect(endpoint(p, X_PORT), a, "a").unwrap();
    native.connect(PortRef::primary(a), b, "a").unwrap();
    let before = native.clone();
    assert!(matches!(
        native.connect(PortRef::primary(p), a, "b"),
        Err(PortGraphError::TypeMismatch { .. })
    ));
    assert!(matches!(
        native.connect(endpoint(p, 999), a, "b"),
        Err(PortGraphError::UnknownOutput(_))
    ));
    assert!(matches!(
        native.connect(PortRef::primary(a), b, "unknown"),
        Err(PortGraphError::UnknownInput { .. })
    ));
    assert!(matches!(
        native.connect(PortRef::primary(u64::MAX), b, "b"),
        Err(PortGraphError::UnknownNode(_))
    ));
    assert_eq!(
        native.connect(PortRef::primary(b), a, "a"),
        Err(PortGraphError::Cycle)
    );
    assert_eq!(
        native.reconnect(endpoint(p, X_PORT), PortRef::primary(a), a, "a"),
        Err(PortGraphError::Cycle)
    );
    assert_eq!(native, before);
    let order = native.topological_order().unwrap();
    assert_eq!(order, [p, a, b]);
}

#[test]
fn hidden_remote_fan_in_dependencies_reject_cycles() {
    let mut legacy = Graph::default();
    let sender = add(&mut legacy, NodeKind::RemoteSend);
    let receiver = add(&mut legacy, NodeKind::RemoteReceive);
    let a = add(&mut legacy, NodeKind::Add);
    let number = add(&mut legacy, NodeKind::Number);
    for id in [sender, receiver] {
        legacy.node_mut(id).unwrap().script = "channel".into();
    }
    let mut native = legacy.into_port_graph().unwrap();
    native
        .connect(PortRef::primary(number), sender, "value")
        .unwrap();
    native.connect(PortRef::primary(receiver), a, "a").unwrap();
    let before = native.clone();
    assert_eq!(
        native.connect(PortRef::primary(a), sender, "value"),
        Err(PortGraphError::Cycle)
    );
    assert_eq!(native, before);
}

#[test]
fn constructor_rejects_ambiguous_or_duplicate_connections() {
    let mut legacy = Graph::default();
    let a = add(&mut legacy, NodeKind::Number);
    let b = add(&mut legacy, NodeKind::Add);
    legacy.connect(a, b, "a").unwrap();
    let wire = Wire {
        from: PortRef::primary(a),
        to: b,
        input: "a".into(),
    };
    assert_eq!(
        PortGraph::from_parts(PortGraphParts {
            metadata: legacy.clone(),
            wires: vec![wire.clone()],
            extra_outputs: ExtraOutputs::new(),
            dynamic_outputs: Default::default(),
        }),
        Err(PortGraphError::EmbeddedWires)
    );
    legacy.disconnect(b, "a");
    assert!(matches!(
        PortGraph::from_parts(PortGraphParts {
            metadata: legacy,
            wires: vec![wire.clone(), wire],
            extra_outputs: ExtraOutputs::new(),
            dynamic_outputs: Default::default(),
        }),
        Err(PortGraphError::DuplicateWire(_))
    ));
}

#[test]
fn primary_only_fan_in_cannot_be_silently_downgraded() {
    let mut legacy = Graph::default();
    let a = add(&mut legacy, NodeKind::Number);
    let b = add(&mut legacy, NodeKind::Number);
    let c = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    for id in [a, b] {
        native.connect(PortRef::primary(id), c, "a").unwrap();
    }
    assert_eq!(
        native.to_legacy(),
        Err(PortGraphError::NotLegacyRepresentable)
    );
    native.disconnect(PortRef::primary(a), c, "a").unwrap();
    assert_eq!(native.to_legacy().unwrap().node(c).unwrap().inputs["a"], b);
}

#[test]
fn tagged_graph_uses_the_same_wire_contract() {
    let mut legacy = Graph::default();
    let point = add(&mut legacy, NodeKind::Point);
    let target = add(&mut legacy, NodeKind::Add);
    let mut tagged = PortProject::from_legacy(Project::new("tagged", legacy)).unwrap();
    tagged
        .connect(endpoint(point, Z_PORT), target, "a")
        .unwrap();
    let native = PortGraph::try_from(&tagged).unwrap();
    assert_eq!(native.wires(), tagged.wires.as_slice());
    assert_eq!(native.metadata(), &tagged.project.graph);
    assert_eq!(
        native.incoming(target, "a").unwrap(),
        [endpoint(point, Z_PORT)]
    );
}

#[test]
fn baked_nodes_keep_restoration_links_but_reject_live_input_edits() {
    let mut legacy = Graph::default();
    let source = add(&mut legacy, NodeKind::Number);
    let fixed = add(&mut legacy, NodeKind::Add);
    let dispatch = add(&mut legacy, NodeKind::SetDispatch);
    let target = add(&mut legacy, NodeKind::Add);
    legacy.connect(source, fixed, "a").unwrap();
    let value = Tree::single(Value::Number(3.));
    legacy.bake_node(fixed, &value).unwrap();
    legacy.bake_node(dispatch, &value).unwrap();
    let mut native = legacy.clone().into_port_graph().unwrap();
    assert_eq!(native.to_legacy().unwrap(), legacy);
    let before = native.clone();
    assert_eq!(
        native.connect(PortRef::primary(source), fixed, "a"),
        Err(PortGraphError::BakedTarget(fixed))
    );
    let named = endpoint(dispatch, DISPATCH_A_PORT);
    assert_eq!(
        native.connect(named, target, "a"),
        Err(PortGraphError::BakedOutput(named))
    );
    assert_eq!(native, before);
    native
        .connect(PortRef::primary(fixed), target, "a")
        .unwrap();
}

#[test]
fn canonical_aliases_do_not_create_parallel_input_identities() {
    let mut legacy = Graph::default();
    let point = add(&mut legacy, NodeKind::Point);
    let target = add(&mut legacy, NodeKind::ClosestPoint);
    let mut native = legacy.into_port_graph().unwrap();
    let primary = PortRef::primary(point);
    native.connect(primary, target, "points").unwrap();
    assert_eq!(native.wires()[0].input, "candidates");
    assert_eq!(native.incoming(target, "points").unwrap(), [primary]);
    assert!(matches!(
        native.connect(primary, target, "candidates"),
        Err(PortGraphError::DuplicateWire(_))
    ));
    let mut parts = native.into_parts();
    parts.wires[0].input = "points".into();
    assert!(matches!(
        PortGraph::from_parts(parts),
        Err(PortGraphError::UnknownInput { .. })
    ));
}

#[test]
fn sparse_high_node_ids_and_output_ids_keep_exact_identity() {
    let mut legacy = Graph {
        next_id: u64::MAX - 10,
        ..Graph::default()
    };
    let point = add(&mut legacy, NodeKind::Point);
    let target = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    let port = endpoint(point, Z_PORT);
    native.connect(port, target, "a").unwrap();
    native.connect(port, target, "b").unwrap();
    assert_eq!(native.topological_order().unwrap(), [point, target]);
    assert_eq!(native.output_type(port).unwrap(), DataType::Number);
    assert_eq!(native.outgoing(port).count(), 2);
    assert_eq!(native.metadata().next_id, target + 1);
    assert_eq!(
        native.reconnect(endpoint(point, X_PORT), port, target, "a"),
        Err(PortGraphError::MissingWire)
    );
}

#[test]
fn model_limits_fail_before_replacing_existing_connections() {
    let mut legacy = Graph::default();
    let a = add(&mut legacy, NodeKind::Number);
    let b = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    let primary = PortRef::primary(a);
    native.connect(primary, b, "a").unwrap();
    let before = native.clone();
    let too_many = vec![primary; MAX_PORT_WIRES + 1];
    assert_eq!(
        native.replace_inputs(b, "a", &[primary], &too_many),
        Err(PortGraphError::WireLimit)
    );
    let declarations = vec![
        OutputPort {
            id: 100,
            label: "extra",
            kind: DataType::Number,
        };
        MAX_EXTRA_OUTPUTS + 1
    ];
    assert_eq!(
        native.declare_outputs(a, &declarations),
        Err(PortGraphError::OutputLimit)
    );
    assert_eq!(native, before);
}

#[test]
fn duplicate_remote_senders_remain_diagnostic_not_a_false_cycle() {
    let mut legacy = Graph::default();
    let sender = add(&mut legacy, NodeKind::RemoteSend);
    let duplicate = add(&mut legacy, NodeKind::RemoteSend);
    let receiver = add(&mut legacy, NodeKind::RemoteReceive);
    for id in [sender, duplicate, receiver] {
        legacy.node_mut(id).unwrap().script = "channel".into();
    }
    let mut native = legacy.into_port_graph().unwrap();
    native
        .connect(PortRef::primary(receiver), sender, "value")
        .unwrap();
    let mut parts = native.into_parts();
    parts.metadata.node_mut(duplicate).unwrap().script = "different".into();
    assert_eq!(PortGraph::from_parts(parts), Err(PortGraphError::Cycle));
}

#[test]
fn batch_rewire_validates_only_the_final_graph() {
    let mut legacy = Graph::default();
    let a = add(&mut legacy, NodeKind::Add);
    let b = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    let a_port = PortRef::primary(a);
    let b_port = PortRef::primary(b);
    native.connect(a_port, b, "a").unwrap();
    let before = native.clone();
    assert_eq!(native.connect(b_port, a, "a"), Err(PortGraphError::Cycle));
    assert_eq!(native, before);
    assert!(
        native
            .replace_inputs_batch(&[
                InputReplacement {
                    to: a,
                    input: "a",
                    expected: &[],
                    next: &[b_port],
                },
                InputReplacement {
                    to: b,
                    input: "a",
                    expected: &[a_port],
                    next: &[],
                },
            ])
            .unwrap()
    );
    assert_eq!(native.incoming(a, "a").unwrap(), [b_port]);
    assert!(native.incoming(b, "a").unwrap().is_empty());
    assert_eq!(native.topological_order().unwrap(), [b, a]);
}

#[test]
fn batch_stale_or_invalid_edit_rolls_back_every_input() {
    let mut legacy = Graph::default();
    let point = add(&mut legacy, NodeKind::Point);
    let a = add(&mut legacy, NodeKind::Add);
    let b = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    let x = endpoint(point, X_PORT);
    let y = endpoint(point, Y_PORT);
    native.connect(x, a, "a").unwrap();
    native.connect(y, b, "b").unwrap();
    let before = native.clone();
    let first = InputReplacement {
        to: a,
        input: "a",
        expected: &[x],
        next: &[y],
    };
    assert_eq!(
        native.replace_inputs_batch(&[
            first,
            InputReplacement {
                to: b,
                input: "b",
                expected: &[x],
                next: &[],
            },
        ]),
        Err(PortGraphError::StaleInput)
    );
    assert!(matches!(
        native.replace_inputs_batch(&[
            first,
            InputReplacement {
                to: b,
                input: "b",
                expected: &[y],
                next: &[PortRef::primary(point)],
            },
        ]),
        Err(PortGraphError::TypeMismatch { .. })
    ));
    assert_eq!(native, before);
    assert!(!native.replace_inputs_batch(&[]).unwrap());
    assert_eq!(native, before);
}

#[test]
fn batch_rejects_alias_duplicates_and_bounds_edit_count() {
    let mut legacy = Graph::default();
    let point = add(&mut legacy, NodeKind::Point);
    let target = add(&mut legacy, NodeKind::ClosestPoint);
    let mut native = legacy.into_port_graph().unwrap();
    let source = PortRef::primary(point);
    let before = native.clone();
    let edit = InputReplacement {
        to: target,
        input: "points",
        expected: &[],
        next: &[source],
    };
    assert_eq!(
        native.replace_inputs_batch(&[
            edit,
            InputReplacement {
                input: "candidates",
                ..edit
            },
        ]),
        Err(PortGraphError::DuplicateInputEdit {
            node: target,
            key: "candidates".into(),
        })
    );
    assert_eq!(
        native.replace_inputs_batch(&vec![edit; MAX_INPUT_EDITS + 1]),
        Err(PortGraphError::EditLimit)
    );
    assert_eq!(native, before);
}

#[test]
fn batch_preserves_unchanged_wire_order_and_appends_new_inputs_in_request_order() {
    let mut legacy = Graph::default();
    let p = add(&mut legacy, NodeKind::Point);
    let a = add(&mut legacy, NodeKind::Add);
    let b = add(&mut legacy, NodeKind::Add);
    let c = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    let x = endpoint(p, X_PORT);
    let y = endpoint(p, Y_PORT);
    let z = endpoint(p, Z_PORT);
    native.connect(x, a, "a").unwrap();
    native.connect(y, b, "a").unwrap();
    native.connect(z, b, "a").unwrap();
    let original = native.wires().to_vec();
    assert!(
        native
            .replace_inputs_batch(&[
                InputReplacement {
                    to: b,
                    input: "a",
                    expected: &[y, z],
                    next: &[y, z],
                },
                InputReplacement {
                    to: c,
                    input: "b",
                    expected: &[],
                    next: &[z, x],
                },
                InputReplacement {
                    to: a,
                    input: "b",
                    expected: &[],
                    next: &[y],
                },
            ])
            .unwrap()
    );
    assert_eq!(&native.wires()[..original.len()], original.as_slice());
    assert_eq!(native.incoming(c, "b").unwrap(), [z, x]);
    assert_eq!(native.incoming(a, "b").unwrap(), [y]);
    assert_eq!(
        native.wires()[original.len()..]
            .iter()
            .map(|wire| wire.to)
            .collect::<Vec<_>>(),
        [c, c, a]
    );
}

#[test]
fn native_node_lifecycle_cleans_edges_and_declarations_without_reusing_ids() {
    let mut native = Graph::default().into_port_graph().unwrap();
    let source = native.add_node(NodeKind::Number, [0., 0.]).unwrap();
    let point = native.add_node(NodeKind::Point, [0., 0.]).unwrap();
    let target = native.add_node(NodeKind::Add, [0., 0.]).unwrap();
    let extra = OutputPort {
        id: 77,
        label: "extra",
        kind: DataType::Number,
    };
    native.declare_outputs(source, &[extra]).unwrap();
    native.connect(endpoint(source, 77), target, "a").unwrap();
    native
        .connect(endpoint(point, X_PORT), target, "a")
        .unwrap();
    native
        .connect(PortRef::primary(source), target, "b")
        .unwrap();
    let before = native.clone();
    assert!(native.add_node(NodeKind::Number, [f32::NAN, 0.]).is_err());
    assert_eq!(native, before);
    assert_eq!(
        native.remove_nodes(&[source, u64::MAX].into_iter().collect()),
        Err(PortGraphError::UnknownNode(u64::MAX))
    );
    assert_eq!(native, before);
    assert!(
        native
            .remove_nodes(&[source].into_iter().collect())
            .unwrap()
    );
    assert!(native.metadata().node(source).is_none());
    assert!(!native.extra_outputs().contains_key(&source));
    assert_eq!(
        native.incoming(target, "a").unwrap(),
        [endpoint(point, X_PORT)]
    );
    assert!(native.incoming(target, "b").unwrap().is_empty());
    assert!(native.add_node(NodeKind::Number, [0., 0.]).unwrap() > target);
}

#[test]
fn native_removal_and_rename_reject_newly_active_remote_cycles() {
    let mut legacy = Graph::default();
    let sender = add(&mut legacy, NodeKind::RemoteSend);
    let duplicate = add(&mut legacy, NodeKind::RemoteSend);
    let receiver = add(&mut legacy, NodeKind::RemoteReceive);
    for id in [sender, duplicate, receiver] {
        legacy.node_mut(id).unwrap().script = "channel".into();
    }
    let mut native = legacy.into_port_graph().unwrap();
    let source = PortRef::primary(receiver);
    native.connect(source, sender, "value").unwrap();
    let before = native.clone();
    assert_eq!(
        native.remove_nodes(&[duplicate].into_iter().collect()),
        Err(PortGraphError::Cycle)
    );
    assert_eq!(native, before);
    assert_eq!(
        native.set_remote_channel(duplicate, "different"),
        Err(PortGraphError::Cycle)
    );
    assert_eq!(native, before);
    assert!(!native.set_remote_channel(duplicate, "channel").unwrap());
    assert!(native.disconnect(source, sender, "value").unwrap());
    assert!(native.set_remote_channel(duplicate, "different").unwrap());
    assert!(
        native
            .remove_nodes(&[duplicate].into_iter().collect())
            .unwrap()
    );
}

#[test]
fn tagged_snapshot_rejects_unknown_format_and_version() {
    let tagged = PortProject::from_legacy(Project::new("tagged", Graph::default())).unwrap();
    for (key, value) in [
        ("format", serde_json::json!("foreign-port-graph")),
        ("schema_version", serde_json::json!(999)),
    ] {
        let mut raw = serde_json::to_value(&tagged).unwrap();
        raw[key] = value;
        let malformed: PortProject = serde_json::from_value(raw).unwrap();
        assert_eq!(
            PortGraph::try_from(&malformed),
            Err(PortGraphError::InvalidTaggedFormat)
        );
    }
}

#[test]
fn tagged_snapshot_checks_wire_bound_before_migration() {
    let mut legacy = Graph::default();
    let a = add(&mut legacy, NodeKind::Number);
    let b = add(&mut legacy, NodeKind::Add);
    let mut tagged = PortProject::from_legacy(Project::new("tagged", legacy)).unwrap();
    tagged.wires = vec![
        Wire {
            from: PortRef::primary(a),
            to: b,
            input: "a".into(),
        };
        MAX_PORT_WIRES + 1
    ];
    assert_eq!(PortGraph::try_from(&tagged), Err(PortGraphError::WireLimit));
}

#[test]
fn borrowed_connection_index_keeps_exact_fan_in_and_aliases() {
    let mut legacy = Graph {
        next_id: u64::MAX - 10,
        ..Graph::default()
    };
    let p = add(&mut legacy, NodeKind::Point);
    let q = add(&mut legacy, NodeKind::Point);
    let target = add(&mut legacy, NodeKind::ClosestPoint);
    let sum = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    let a = PortRef::primary(p);
    let b = PortRef::primary(q);
    let x = endpoint(p, X_PORT);
    let y = endpoint(p, Y_PORT);
    native.connect(b, target, "points").unwrap();
    native.connect(x, sum, "a").unwrap();
    native.connect(a, target, "candidates").unwrap();
    native.connect(y, sum, "a").unwrap();
    native.connect(x, sum, "b").unwrap();

    {
        let index = native.connection_index();
        assert_eq!(index.node(p).unwrap().id, p);
        assert!(index.node(0).is_none());
        assert_eq!(index.incoming(target, "points").unwrap(), &[b, a]);
        assert_eq!(index.incoming(sum, "a").unwrap(), &[x, y]);
        assert!(index.incoming(target, "queries").unwrap().is_empty());
        assert_eq!(
            index.outgoing(x),
            native.outgoing(x).collect::<Vec<_>>().as_slice()
        );
        assert!(index.outgoing(endpoint(p, Z_PORT)).is_empty());
        assert!(matches!(
            index.incoming(sum, "missing"),
            Err(PortGraphError::UnknownInput { .. })
        ));
        assert_eq!(index.incoming(0, "a"), Err(PortGraphError::UnknownNode(0)));
    }

    native.disconnect(x, sum, "a").unwrap();
    let index = native.connection_index();
    assert_eq!(index.incoming(sum, "a").unwrap(), &[y]);
    assert_eq!(index.outgoing(x).len(), 1);
    assert_eq!(index.outgoing(x)[0].input, "b");
}

#[test]
fn typed_port_tree_payloads_preserve_independent_sparse_and_empty_branches() {
    let mut legacy = Graph::default();
    let p = add(&mut legacy, NodeKind::Point);
    let dispatch = add(&mut legacy, NodeKind::SetDispatch);
    let target = add(&mut legacy, NodeKind::Add);
    let closest = add(&mut legacy, NodeKind::ClosestPoint);
    let native = legacy.into_port_graph().unwrap();
    assert_eq!(
        native.input_spec(target, "a").unwrap().kind,
        DataType::Number
    );
    assert_eq!(
        native.input_spec(closest, "candidates").unwrap().key,
        native.input_spec(closest, "points").unwrap().key
    );
    assert!(matches!(
        native.input_spec(target, "not-an-input"),
        Err(PortGraphError::UnknownInput { .. })
    ));
    let x = endpoint(p, X_PORT);
    let y = endpoint(p, Y_PORT);
    let a = endpoint(dispatch, DISPATCH_A_PORT);
    let b = endpoint(dispatch, DISPATCH_B_PORT);
    let sparse = Tree {
        branches: [
            (vec![2, 7], vec![Value::Number(3.), Value::Number(1.)]),
            (vec![9], Vec::new()),
        ]
        .into_iter()
        .collect(),
    };
    let mut trees = PortTrees::from([
        (x, sparse.clone()),
        (y, Tree::single(Value::Number(-4.))),
        (a, Tree::default()),
        (b, Tree::single(Value::Point([1., 2., 3.]))),
    ]);
    let before = trees.clone();
    native.validate_output_trees(&trees).unwrap();
    assert_eq!(trees, before);
    assert_eq!(trees[&x], sparse);
    assert!(trees[&a].branches.is_empty());
    assert!(!trees.contains_key(&endpoint(p, Z_PORT)));
    trees.insert(x, Tree::single(Value::Point([1., 2., 3.])));
    assert_eq!(
        native.validate_output_trees(&trees),
        Err(PortGraphError::OutputValueTypeMismatch {
            source: x,
            actual: DataType::Point,
            expected: DataType::Number,
        })
    );
    let unknown = endpoint(p, 999);
    assert_eq!(
        native.validate_output_tree(unknown, &Tree::default()),
        Err(PortGraphError::UnknownOutput(unknown))
    );
}

#[test]
fn dynamic_output_reordering_and_growth_preserve_identity_and_connections() {
    let mut legacy = Graph::default();
    let source = add(&mut legacy, NodeKind::Number);
    let target = add(&mut legacy, NodeKind::Add);
    let mut native = legacy.into_port_graph().unwrap();
    let a = OutputPort {
        id: 42,
        label: "A",
        kind: DataType::Number,
    };
    let b = OutputPort {
        id: u32::MAX,
        label: "B",
        kind: DataType::Number,
    };
    let c = OutputPort {
        id: 99,
        label: "C",
        kind: DataType::Point,
    };
    let renamed = OutputPort {
        label: "Renamed",
        ..a
    };
    native.declare_outputs(source, &[a, b]).unwrap();
    native.connect(endpoint(source, b.id), target, "a").unwrap();
    native.connect(endpoint(source, a.id), target, "a").unwrap();
    let wires = native.wires().to_vec();
    assert!(
        native
            .replace_extra_outputs(source, &[a, b], &[b, c, renamed])
            .unwrap()
    );
    assert_eq!(native.wires(), wires.as_slice());
    assert_eq!(
        native.incoming(target, "a").unwrap(),
        [endpoint(source, b.id), endpoint(source, a.id)]
    );
    assert_eq!(&native.outputs(source).unwrap()[1..], &[b, c, renamed]);
    let before = native.clone();
    assert_eq!(
        native.replace_extra_outputs(source, &[a, b], &[a, b]),
        Err(PortGraphError::StaleOutputs)
    );
    assert_eq!(
        native.replace_extra_outputs(source, &[b, c, renamed], &[b, renamed]),
        Err(PortGraphError::OutputRemoval(endpoint(source, c.id)))
    );
    let changed = OutputPort {
        kind: DataType::Point,
        ..renamed
    };
    assert_eq!(
        native.replace_extra_outputs(source, &[b, c, renamed], &[b, c, changed]),
        Err(PortGraphError::OutputTypeChanged(endpoint(source, a.id)))
    );
    assert_eq!(
        native.replace_extra_outputs(source, &[b, c, renamed], &[b, c, renamed, b]),
        Err(PortGraphError::DuplicateOutput(endpoint(source, b.id)))
    );
    assert_eq!(native, before);
    assert!(
        !native
            .replace_extra_outputs(source, &[b, c, renamed], &[b, c, renamed])
            .unwrap()
    );
    assert_eq!(
        PortGraph::from_parts(native.clone().into_parts()).unwrap(),
        native
    );
}
