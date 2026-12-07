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
            Some(expected)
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
        bind_reviewed_wires(changed.as_bytes(), &base, &BTreeMap::new(), &BTreeMap::new())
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
    let fake_slider = include_str!("fixtures/ghx/ordered.ghx")
        .replace("<item name=\"Value\">2</item>", "<item name=\"Unknown\">2</item>");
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
