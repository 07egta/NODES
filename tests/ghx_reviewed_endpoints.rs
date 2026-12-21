use nodes::ghx::endpoint_migration::{
    SourceEvidence, TargetBinding, bind_reviewed_wires, inspect_endpoints, plan_reviewed_wires,
};
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT,
};
use nodes::persistence::Project;
use std::collections::BTreeMap;

const SAMPLE: &str = include_str!("fixtures/ghx/reviewed-endpoints.ghx");

fn guid(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn numeric_tree(branches: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: branches
            .iter()
            .map(|(p, v)| (p.to_vec(), v.iter().copied().map(Value::Number).collect()))
            .collect(),
    }
}

#[test]
fn explicit_xyz_and_dispatch_bindings_survive_native_roundtrip() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    for (key, value) in ["x", "y", "z"].into_iter().zip([2., -7., 19.]) {
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    let list = graph.add(NodeKind::Number, [0., 150.]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0., 300.]).unwrap();
    graph
        .bake_node(
            list,
            &numeric_tree(&[(&[2, 3], &[10., 20., 30.]), (&[5], &[])]),
        )
        .unwrap();
    graph
        .bake_node(pattern, &numeric_tree(&[(&[0], &[1., 0.])]))
        .unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [280., 150.]).unwrap();
    let sinks: Vec<_> = (0..5)
        .map(|i| {
            graph
                .add(NodeKind::Reroute, [600., i as f32 * 120.])
                .unwrap()
        })
        .collect();
    let mut base = PortProject::from_legacy(Project::new("Reviewed GHX", graph)).unwrap();
    base.connect(PortRef::primary(list), dispatch, "list")
        .unwrap();
    base.connect(PortRef::primary(pattern), dispatch, "pattern")
        .unwrap();
    let before = base.encode().unwrap();

    let endpoints = [
        (11, point, X_PORT),
        (12, point, Y_PORT),
        (13, point, Z_PORT),
        (21, dispatch, DISPATCH_A_PORT),
        (22, dispatch, DISPATCH_B_PORT),
    ];
    let sources = endpoints
        .into_iter()
        .map(|(n, node, port)| (guid(n), PortRef { node, port }))
        .collect();
    let targets = sinks
        .iter()
        .enumerate()
        .map(|(i, &node)| {
            (
                guid(31 + i as u32),
                TargetBinding {
                    node,
                    input: "value".into(),
                },
            )
        })
        .collect();
    let (archive, project) =
        bind_reviewed_wires(SAMPLE.as_bytes(), &base, &sources, &targets).unwrap();
    assert_eq!(base.encode().unwrap(), before);
    assert_eq!(archive.inspection.source_xml, SAMPLE);
    assert_eq!(archive.inspection.summary.unmapped_objects, 4);
    assert_eq!(archive.wires.len(), 5);
    for (i, wire) in archive.wires.iter().enumerate() {
        assert_eq!(wire.source_guid, guid(endpoints[i].0));
        assert_eq!(wire.target_port_guid, guid(31 + i as u32));
        assert_eq!(wire.source_evidence, SourceEvidence::ArchivedPort);
        assert_eq!(wire.source_order, 0);
        assert!(wire.target_is_unambiguous);
    }
    let raw = serde_json::to_value(&archive).unwrap();
    let details = &raw["inspection"]["objects"][3]["details"];
    assert!(details.to_string().contains("{2;3}"));
    assert!(details.to_string().contains("{5}"));
    assert!(nodes::ghx::convert(SAMPLE.as_bytes()).is_err());

    let encoded = project.encode().unwrap();
    let reopened = PortProject::decode(&encoded).unwrap();
    assert_eq!(reopened.encode().unwrap(), encoded);
    assert_eq!(reopened.wires, project.wires);
    assert!(reopened.to_legacy().is_err());
    let out = PortEvaluator::default()
        .evaluate(&reopened, &[], &|| false)
        .unwrap();
    let read = |i: usize| out.outputs[&PortRef::primary(sinks[i])].as_ref().unwrap();
    for (i, expected) in [2., -7., 19.].into_iter().enumerate() {
        assert_eq!(
            read(i).branches.values().flatten().next().unwrap().number(),
            Ok(expected)
        );
    }
    for (i, expected) in [(3, vec![10., 30.]), (4, vec![20.])] {
        let values: Vec<_> = read(i).branches[&vec![2, 3]]
            .iter()
            .map(|value| value.number().unwrap())
            .collect();
        assert_eq!(values, expected);
        assert!(read(i).branches[&vec![5]].is_empty());
    }

    let mut same_wire = base.clone();
    assert!(
        same_wire
            .connect(sources[&guid(22)], dispatch, "side")
            .unwrap_err()
            .contains("node-level dependency cycle")
    );
    let mut self_side = targets.clone();
    self_side.insert(
        guid(35),
        TargetBinding {
            node: dispatch,
            input: "side".into(),
        },
    );
    let error = bind_reviewed_wires(SAMPLE.as_bytes(), &base, &sources, &self_side)
        .err()
        .expect("reviewed GHX binding accepted a new node-level cycle");
    assert!(error.contains("node-level dependency cycle"));
    assert_eq!(base.encode().unwrap(), before);

    // A saved document from before the node-level check may already contain
    // a distinct cycle, while its lowered typed graph is still evaluable.
    let mut historical = base.clone();
    let old_dispatch = historical
        .project
        .graph
        .add(NodeKind::SetDispatch, [0., 0.])
        .unwrap();
    historical.wires.push(nodes::multi_port::Wire {
        from: PortRef {
            node: old_dispatch,
            port: DISPATCH_A_PORT,
        },
        to: old_dispatch,
        input: "side".into(),
    });
    let historical_bytes = historical.encode().unwrap();
    let historical = PortProject::decode(&historical_bytes).unwrap();
    let (_, allowed) =
        bind_reviewed_wires(SAMPLE.as_bytes(), &historical, &sources, &targets).unwrap();
    let loaded = PortProject::decode(&allowed.encode().unwrap()).unwrap();
    assert_eq!(loaded.wires.len(), historical.wires.len() + targets.len());
    assert_eq!(loaded.wires[..historical.wires.len()], historical.wires);
    assert_eq!(loaded.wires.last().unwrap().from, sources[&guid(22)]);
    assert_eq!(loaded.wires.last().unwrap().to, sinks[4]);
    let new_cycle = bind_reviewed_wires(SAMPLE.as_bytes(), &historical, &sources, &self_side)
        .err()
        .expect("a preexisting loop authorized a new reviewed GHX cycle");
    assert!(new_cycle.contains("node-level dependency cycle"));
    assert_eq!(historical.encode().unwrap(), historical_bytes);

    let mut wrong = sources.clone();
    wrong.insert(guid(12), sources[&guid(11)]);
    assert!(
        bind_reviewed_wires(SAMPLE.as_bytes(), &base, &wrong, &targets)
            .unwrap_err()
            .contains("distinct GHX outputs")
    );
    let mut occupied = targets.clone();
    occupied.insert(
        guid(35),
        TargetBinding {
            node: dispatch,
            input: "list".into(),
        },
    );
    assert!(
        bind_reviewed_wires(SAMPLE.as_bytes(), &base, &sources, &occupied)
            .unwrap_err()
            .contains("occupied")
    );
    let mut invalid_output = sources.clone();
    invalid_output.insert(
        guid(22),
        PortRef {
            node: dispatch,
            port: u32::MAX,
        },
    );
    assert!(bind_reviewed_wires(SAMPLE.as_bytes(), &base, &invalid_output, &targets).is_err());
    let mut missing = sources;
    missing.remove(&guid(22));
    assert!(bind_reviewed_wires(SAMPLE.as_bytes(), &base, &missing, &targets).is_err());
    assert_eq!(base.encode().unwrap(), before);
}

#[test]
fn ordered_fan_in_stays_in_archive_and_is_not_silently_replaced() {
    let ordered = include_bytes!("fixtures/ghx/ordered.ghx");
    let reversed = include_bytes!("fixtures/ghx/reversed.ghx");
    let a = inspect_endpoints(ordered).unwrap();
    let b = inspect_endpoints(reversed).unwrap();
    assert_eq!(a.wires[0].target_port_guid, a.wires[1].target_port_guid);
    assert_eq!(a.wires[0].source_order, 0);
    assert_eq!(a.wires[1].source_order, 1);
    assert_eq!(a.wires[0].source_guid, b.wires[1].source_guid);
    assert_eq!(a.wires[1].source_guid, b.wires[0].source_guid);
    assert_eq!(a.inspection.source_xml.as_bytes(), ordered);
    assert_eq!(b.inspection.source_xml.as_bytes(), reversed);

    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let project = PortProject::from_legacy(Project::new("Unchanged", graph)).unwrap();
    let before = project.encode().unwrap();
    for sample in [ordered.as_slice(), reversed.as_slice()] {
        assert!(
            bind_reviewed_wires(sample, &project, &BTreeMap::new(), &BTreeMap::new())
                .unwrap_err()
                .contains("ordered fan-in")
        );
    }
    assert_eq!(project.encode().unwrap(), before);
}

#[test]
fn missing_or_unverified_source_cannot_be_bound_to_primary() {
    let source = format!(">{}</item>", guid(11));
    // Change only a source item, not the archived output identity.
    let anchor = format!("name=\"Source\" index=\"0\"{source}");
    let mut graph = Graph::default();
    let node = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let base = PortProject::from_legacy(Project::new("Unchanged", graph)).unwrap();
    for n in [4, 999] {
        let replacement = format!("name=\"Source\" index=\"0\">{}</item>", guid(n));
        let changed = SAMPLE.replace(&anchor, &replacement);
        assert_ne!(changed, SAMPLE);
        let report = inspect_endpoints(changed.as_bytes()).unwrap();
        assert!(matches!(
            report.wires[0].source_evidence,
            SourceEvidence::Missing | SourceEvidence::UnverifiedStandalone
        ));
        let sources = BTreeMap::from([(guid(n), PortRef::primary(node))]);
        assert!(
            bind_reviewed_wires(changed.as_bytes(), &base, &sources, &BTreeMap::new())
                .unwrap_err()
                .contains("unverified GHX source")
        );
    }
}

#[test]
fn mixed_component_direct_target_is_archived_but_not_connected() {
    let anchor = format!(
        "<item name=\"InstanceGuid\">{}</item><item name=\"Name\">Synthetic multi-input sink</item>",
        guid(3)
    );
    let replacement = format!(
        "{anchor}<item name=\"SourceCount\">1</item><item name=\"Source\" index=\"0\">{}</item>",
        guid(11)
    );
    let changed = SAMPLE.replace(
        &format!("<items count=\"2\">{anchor}"),
        &format!("<items count=\"4\">{replacement}"),
    );
    assert_ne!(changed, SAMPLE);
    let archive = inspect_endpoints(changed.as_bytes()).unwrap();
    let direct = archive
        .wires
        .iter()
        .find(|wire| wire.target_port_guid == guid(3))
        .unwrap();
    assert_eq!(direct.target_port_index, None);
    assert!(!direct.target_is_unambiguous);
    assert_eq!(archive.inspection.source_xml, changed);
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let base = PortProject::from_legacy(Project::new("Unchanged", graph)).unwrap();
    let before = base.encode().unwrap();
    assert!(
        bind_reviewed_wires(
            changed.as_bytes(),
            &base,
            &BTreeMap::new(),
            &BTreeMap::new(),
        )
        .unwrap_err()
        .contains("ambiguous GHX target")
    );
    assert_eq!(base.encode().unwrap(), before);
}

#[test]
fn ordered_plan_hands_off_both_source_orders_without_lowering() {
    let mut graph = Graph::default();
    let first = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let second = graph.add(NodeKind::Number, [0., 100.]).unwrap();
    let third = graph.add(NodeKind::Number, [0., 200.]).unwrap();
    let add = graph.add(NodeKind::Add, [200., 0.]).unwrap();
    let project = PortProject::from_legacy(Project::new("Ordered", graph)).unwrap();
    let before = project.encode().unwrap();
    let sources = BTreeMap::from([
        (
            "11111111-1111-1111-1111-111111111110".into(),
            PortRef::primary(first),
        ),
        (
            "11111111-1111-1111-1111-111111111111".into(),
            PortRef::primary(second),
        ),
        (
            "11111111-1111-1111-1111-111111111112".into(),
            PortRef::primary(third),
        ),
    ]);
    let targets = BTreeMap::from([
        (
            "33333333-3333-3333-3333-333333333333".into(),
            TargetBinding {
                node: add,
                input: "a".into(),
            },
        ),
        (
            "44444444-4444-4444-4444-444444444444".into(),
            TargetBinding {
                node: add,
                input: "b".into(),
            },
        ),
    ]);
    for (sample, expected) in [
        (
            include_bytes!("fixtures/ghx/ordered.ghx").as_slice(),
            [first, second],
        ),
        (
            include_bytes!("fixtures/ghx/reversed.ghx").as_slice(),
            [second, first],
        ),
    ] {
        let (_, wires) =
            plan_reviewed_wires(sample, &project.project.graph, &sources, &targets).unwrap();
        assert_eq!(wires.len(), 3);
        for (wire, node) in wires[..2].iter().zip(expected) {
            assert_eq!(wire.from, PortRef::primary(node));
            assert_eq!(wire.to, add);
            assert_eq!(wire.input, "a");
        }
        assert_eq!(wires[2].from, PortRef::primary(third));
        assert_eq!(wires[2].to, add);
        assert_eq!(wires[2].input, "b");
    }
    let fake_slider = include_str!("fixtures/ghx/ordered.ghx").replace(
        "<item name=\"Value\">2</item>",
        "<item name=\"Unknown\">2</item>",
    );
    assert_ne!(fake_slider, include_str!("fixtures/ghx/ordered.ghx"));
    let archive = inspect_endpoints(fake_slider.as_bytes()).unwrap();
    assert_eq!(
        archive.wires[0].source_evidence,
        SourceEvidence::UnverifiedStandalone
    );
    assert!(
        plan_reviewed_wires(
            fake_slider.as_bytes(),
            &project.project.graph,
            &sources,
            &targets,
        )
        .unwrap_err()
        .contains("unverified GHX source")
    );
    assert_eq!(project.encode().unwrap(), before);
}

#[test]
fn modern_parameter_class_ids_are_not_wire_instance_ids() {
    let archive = inspect_endpoints(SAMPLE.as_bytes()).unwrap();
    for (i, port) in [(3, 0), (4, 1)] {
        let wire = &archive.wires[i];
        assert_eq!(wire.source_port_index, Some(port));
        assert_eq!(wire.source_parameter_type_guid, Some(guid(201)));
        assert_ne!(wire.source_guid, guid(201));
        assert_eq!(archive.parameter_type_guids[&wire.source_guid], guid(201));
    }
    assert_eq!(archive.wires[0].source_parameter_type_guid, None);
    let ordered = inspect_endpoints(include_bytes!("fixtures/ghx/ordered.ghx")).unwrap();
    let number_type = "8ec86459-bf01-4409-baee-174d0d2b13d0";
    for wire in &ordered.wires {
        assert_eq!(
            wire.target_parameter_type_guid.as_deref(),
            Some(number_type)
        );
    }
    assert_eq!(
        ordered.parameter_type_guids["55555555-5555-5555-5555-555555555555"],
        number_type
    );

    let changed = SAMPLE.replace(
        &format!("name=\"Source\" index=\"0\">{}</item>", guid(22)),
        &format!("name=\"Source\" index=\"0\">{}</item>", guid(201)),
    );
    assert_ne!(changed, SAMPLE);
    let report = inspect_endpoints(changed.as_bytes()).unwrap();
    assert_eq!(report.wires[4].source_evidence, SourceEvidence::Missing);
    assert_eq!(report.wires[4].source_port_index, None);
    assert_eq!(report.wires[4].source_parameter_type_guid, None);

    // An input instance has class metadata but is not a valid source.
    let ordered_xml = include_str!("fixtures/ghx/ordered.ghx");
    let input_as_source = ordered_xml.replace(
        "name=\"Source\" index=\"0\">11111111-1111-1111-1111-111111111110</item>",
        "name=\"Source\" index=\"0\">33333333-3333-3333-3333-333333333333</item>",
    );
    assert_ne!(input_as_source, ordered_xml);
    let invalid = inspect_endpoints(input_as_source.as_bytes()).unwrap();
    assert_eq!(invalid.wires[0].source_evidence, SourceEvidence::Missing);
    assert_eq!(invalid.wires[0].source_parameter_type_guid, None);
    assert_eq!(
        invalid.wires[0].target_parameter_type_guid.as_deref(),
        Some(number_type)
    );
}

#[test]
fn malformed_modern_parameter_class_slots_are_not_guessed() {
    for index in ["0", "2", "-1"] {
        let changed = SAMPLE.replace(
            "name=\"OutputId\" index=\"1\"",
            &format!("name=\"OutputId\" index=\"{index}\""),
        );
        assert_ne!(changed, SAMPLE);
        assert!(inspect_endpoints(changed.as_bytes()).is_err());
    }
    let without_ids = SAMPLE.replace("name=\"OutputId\"", "name=\"UnrecognizedTypeId\"");
    let report = inspect_endpoints(without_ids.as_bytes()).unwrap();
    assert!(report.parameter_type_guids.is_empty());
    assert_eq!(report.wires[4].source_port_index, Some(1));
    assert_eq!(
        report.wires[4].source_evidence,
        SourceEvidence::ArchivedPort
    );
}

#[test]
fn external_speckle_archive_preserves_real_slider_and_unknown_component() {
    let bytes = include_bytes!("fixtures/ghx/external/speckle-sample.ghx");
    let archive = inspect_endpoints(bytes).unwrap();
    assert_eq!(archive.inspection.source_xml.as_bytes(), bytes);
    assert_eq!(archive.inspection.objects.len(), 3);
    assert_eq!(archive.wires.len(), 1);
    let wire = &archive.wires[0];
    assert_eq!(wire.source_guid, "fadc4348-0eb2-42b5-b744-04478b2a90ae");
    assert_eq!(wire.source_evidence, SourceEvidence::StandaloneSlider);
    assert_eq!(wire.source_port_index, None);
    assert_eq!(
        wire.target_port_guid,
        "d89ad114-fb4c-4bbc-9a0c-d0a430acdbe9"
    );
    assert_eq!(wire.target_port_index, Some(0));
    assert_eq!(wire.source_order, 0);
    let unknown = &archive.inspection.objects[2];
    assert_eq!(
        unknown.component_guid,
        "df2b93e2-052d-4be4-bc62-90dc1f169bf6"
    );
    assert!(unknown.candidate_node.is_none());
    assert_eq!(
        unknown.outputs[0].instance_guid,
        "95cec75f-9dc0-49c5-a502-c2445299cb1b"
    );
    assert_eq!(archive.inspection.objects[1].slider_value, Some(769.0));
    assert!(nodes::ghx::convert(bytes).is_err());
}

// The upstream McNeel repository does not declare a redistribution license.
// Supply the original authorized archive locally; it is not vendored or executed.
#[test]
#[ignore = "requires authorized original McNeel GHX fixture"]
fn external_mcneel_nonprimary_and_fan_in() {
    let path = std::env::var_os("NODES_GHX_REAL_FIXTURE").expect("set NODES_GHX_REAL_FIXTURE");
    let bytes = std::fs::read(path).unwrap();
    let archive = inspect_endpoints(&bytes).unwrap();
    assert_eq!(archive.inspection.source_xml.as_bytes(), bytes.as_slice());
    let wire = archive
        .wires
        .iter()
        .find(|wire| wire.target_port_guid == "ba06889b-4d39-41df-8934-40749aa35b74")
        .unwrap();
    assert_eq!(wire.source_guid, "87f088b8-9fab-44f9-8a55-3d834be81963");
    assert_eq!(wire.source_port_index, Some(1));
    assert_eq!(wire.source_evidence, SourceEvidence::ArchivedPort);
    assert_eq!(
        wire.source_parameter_type_guid.as_deref(),
        Some("08908df5-fa14-4982-9ab2-1aa0927566aa")
    );
    let fan_in: Vec<_> = archive
        .wires
        .iter()
        .filter(|wire| wire.target_port_guid == "3fbc2de0-5e73-4c06-86b4-5bb684400add")
        .map(|wire| (wire.source_order, wire.source_guid.as_str()))
        .collect();
    assert_eq!(
        fan_in,
        [
            (0, "29b901b1-2f21-4be4-81c5-4e8e80e219e3"),
            (1, "ba06889b-4d39-41df-8934-40749aa35b74"),
        ]
    );
    assert!(nodes::ghx::convert(&bytes).is_err());
}

#[test]
fn reviewed_secondary_fanin_preserves_authored_order_on_disk() {
    use nodes::multi_port::native_file::NativePortProject;
    use nodes::persistence::ports::native::{NativePortFile, save_copy};
    use std::{fs, path::PathBuf};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Scratch(std::env::temp_dir().join(format!(
        "nodes-ghx-secondary-{}-{nonce}",
        std::process::id()
    )));
    fs::create_dir(&dir.0).unwrap();

    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [100., 0.]).unwrap();
    let sinks: Vec<_> = (0..5)
        .map(|i| {
            graph
                .add(NodeKind::Reroute, [200., i as f32 * 30.])
                .unwrap()
        })
        .collect();
    let endpoint = |node, port| PortRef { node, port };
    let y = endpoint(point, Y_PORT);
    let rejected = endpoint(dispatch, DISPATCH_B_PORT);
    assert_eq!(y.port, rejected.port);
    assert_ne!(y.node, rejected.node);
    let source_bindings = BTreeMap::from([
        (guid(11), endpoint(point, X_PORT)),
        (guid(12), y),
        (guid(13), endpoint(point, Z_PORT)),
        (guid(21), endpoint(dispatch, DISPATCH_A_PORT)),
        (guid(22), rejected),
    ]);
    let target_bindings: BTreeMap<_, _> = sinks
        .iter()
        .enumerate()
        .map(|(i, &node)| {
            (
                guid(31 + i as u32),
                TargetBinding {
                    node,
                    input: "value".into(),
                },
            )
        })
        .collect();
    let prefix = format!(
        "<item name=\"InstanceGuid\">{}</item><item name=\"Name\">Input 4</item>",
        guid(35)
    );
    let anchor = format!(
        "<items count=\"4\">{prefix}<item name=\"SourceCount\">1</item><item name=\"Source\" index=\"0\">{}</item>",
        guid(22)
    );
    assert_eq!(SAMPLE.matches(&anchor).count(), 1);
    let fixture = |dispatch_index: usize, point_index: usize| {
        SAMPLE.replace(&anchor, &format!(
            "<items count=\"5\">{prefix}<item name=\"SourceCount\">2</item><item name=\"Source\" index=\"{dispatch_index}\">{}</item><item name=\"Source\" index=\"{point_index}\">{}</item>",
            guid(22), guid(12)
        ))
    };
    let untouched = dir.0.join("交換元.ghx");
    let independent = [
        endpoint(point, X_PORT),
        y,
        endpoint(point, Z_PORT),
        endpoint(dispatch, DISPATCH_A_PORT),
    ];
    let mut disk = Vec::new();
    for (case, indices, expected, order) in [
        ("正順", (1, 0), [y, rejected], [guid(12), guid(22)]),
        ("逆順", (0, 1), [rejected, y], [guid(22), guid(12)]),
    ] {
        let xml = fixture(indices.0, indices.1);
        fs::write(&untouched, &xml).unwrap();
        let original = fs::read(&untouched).unwrap();
        let (archive, plan) =
            plan_reviewed_wires(&original, &graph, &source_bindings, &target_bindings).unwrap();
        assert_eq!(archive.inspection.source_xml.as_bytes(), original);
        let fan: Vec<_> = archive
            .wires
            .iter()
            .filter(|wire| wire.target_port_guid == guid(35))
            .collect();
        assert_eq!(fan.len(), 2);
        for (i, wire) in fan.into_iter().enumerate() {
            assert_eq!((wire.source_order, wire.source_port_index), (i, Some(1)));
            assert_eq!(wire.source_evidence, SourceEvidence::ArchivedPort);
            assert_eq!(wire.source_guid, order[i]);
        }
        let mut project =
            NativePortProject::from_legacy(Project::new(case, graph.clone())).unwrap();
        for (node, expected) in sinks.iter().copied().zip(
            independent
                .into_iter()
                .map(|source| vec![source])
                .chain([expected.to_vec()]),
        ) {
            let refs: Vec<_> = plan
                .iter()
                .filter(|wire| wire.to == node && wire.input == "value")
                .map(|wire| wire.from)
                .collect();
            assert_eq!(refs, expected);
            assert!(
                project
                    .graph
                    .replace_inputs(node, "value", &[], &refs)
                    .unwrap()
            );
        }
        let path = dir.0.join(format!("{case}の複数出力.morph"));
        save_copy(&path, &project).unwrap();
        let bytes = fs::read(&path).unwrap();
        let mut reopened = NativePortFile::open(&path).unwrap();
        reopened.reload().unwrap();
        assert_eq!(reopened.document(), &project);
        assert_eq!(
            reopened
                .document()
                .graph
                .incoming(sinks[4], "value")
                .unwrap(),
            expected
        );
        for (node, source) in sinks.iter().copied().zip(independent) {
            assert_eq!(
                reopened.document().graph.incoming(node, "value").unwrap(),
                [source]
            );
        }
        assert!(
            PortProject::decode(&bytes).is_err(),
            "Single-source format must not flatten reviewed fan-in"
        );
        assert_eq!(fs::read(&untouched).unwrap(), original);
        disk.push((path, bytes));
    }
    let duplicate = fixture(0, 0);
    assert!(
        plan_reviewed_wires(
            duplicate.as_bytes(),
            &graph,
            &source_bindings,
            &target_bindings
        )
        .is_err()
    );
    let mut aliases = source_bindings;
    aliases.insert(guid(22), y);
    assert!(
        plan_reviewed_wires(fixture(1, 0).as_bytes(), &graph, &aliases, &target_bindings).is_err()
    );
    for (path, bytes) in disk {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}
