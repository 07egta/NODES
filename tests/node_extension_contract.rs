use nodes::cluster;
use nodes::engine::Evaluator;
use nodes::extension_contract::{
    ContractInput, PackageContract, audit_registry, import_checked, inspect_package, verify_package,
};
use nodes::model::{DataType, Graph, NodeKind, Tree, Value};
use nodes::node_package::{Manifest, Package};
use nodes::persistence::{Project, decode_project, encode_normal_copy};
use std::collections::BTreeMap;
use std::process::Command;

fn package() -> Package {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph
        .node_mut(id)
        .unwrap()
        .params
        .insert("value".into(), 17.);
    let instance = cluster::group_nodes(&mut graph, &[id], "Number part").unwrap();
    let root = graph.node(instance).unwrap().cluster.unwrap();
    let part = cluster::export_part(&graph, root).unwrap();
    Package::from_part(
        Manifest {
            id: "example.number".into(),
            version: "1.0.0".into(),
            title: "数値部品".into(),
            author: "Example".into(),
            description: "Independent contract fixture".into(),
            license: "MIT".into(),
            tags: vec![],
        },
        part.as_bytes(),
    )
    .unwrap()
}

// Fixed reviewed oracle; never generated from inspect_package.
fn expected() -> PackageContract {
    PackageContract {
        schema_version: 1,
        package_id: "example.number".into(),
        package_version: "1.0.0".into(),
        inputs: vec![ContractInput {
            key: "in0".into(),
            kind: DataType::Number,
            target_access: "Item".into(),
            default_bits: Some("4031000000000000".into()), // 17.0
        }],
        output: DataType::Number,
    }
}

#[test]
fn explicit_registration_and_project_roundtrip_keep_the_value() {
    let pkg = package();
    assert_eq!(inspect_package(&pkg).unwrap(), expected());
    let mut graph = Graph::default();
    let root = import_checked(&pkg, &expected(), &mut graph).unwrap();
    let instance = cluster::instantiate(&mut graph, root, [0., 0.]).unwrap();
    let project = Project::new("契約", graph);
    let bytes = encode_normal_copy(&project).unwrap();
    let loaded = decode_project(&bytes).unwrap();
    let result = Evaluator::default().evaluate(&loaded.graph, &|| false);
    let tree = result.outputs[&instance].as_ref().unwrap();
    assert_eq!(tree.item_count(), 1);
    assert_eq!(tree.branches[&vec![0]], vec![Value::Number(17.)]);
}

#[test]
fn bad_contracts_and_unknown_fields_do_not_register() {
    let pkg = package();
    let mut graph = Graph::default();
    graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let before = graph.clone();
    let mut bad = expected();
    bad.inputs[0].kind = DataType::Mesh;
    assert!(import_checked(&pkg, &bad, &mut graph).is_err());
    assert_eq!(graph, before);
    let mut bad = expected();
    bad.inputs[0].default_bits = Some("0000000000000000".into());
    assert!(import_checked(&pkg, &bad, &mut graph).is_err());
    assert_eq!(graph, before);
    let mut bad = expected();
    bad.inputs[0].key = "in1".into();
    assert!(import_checked(&pkg, &bad, &mut graph).is_err());
    let mut bad = expected();
    bad.inputs[0].target_access = "Tree".into();
    assert!(import_checked(&pkg, &bad, &mut graph).is_err());
    let mut bad = expected();
    bad.output = DataType::Point;
    assert!(import_checked(&pkg, &bad, &mut graph).is_err());
    let mut bad = expected();
    bad.package_version = "1.0.1".into();
    assert!(import_checked(&pkg, &bad, &mut graph).is_err());
    let mut bad = expected();
    bad.package_id = "example.other".into();
    assert!(verify_package(&pkg, &bad).is_err());
    assert_eq!(graph, before);
    let mut json = serde_json::to_value(expected()).unwrap();
    json["native_plugin"] = "untrusted.dll".into();
    assert!(serde_json::from_value::<PackageContract>(json).is_err());
}

#[test]
fn disabled_and_out_of_range_package_interfaces_are_unresolved() {
    let pkg = package();
    let mut part = cluster::parse_part(pkg.part_bytes()).unwrap();
    part.clusters[0].graph.nodes[0].off = true;
    let bytes = serde_json::to_vec(&part).unwrap();
    let disabled = Package::from_part(pkg.info().manifest.clone(), &bytes).unwrap();
    assert!(inspect_package(&disabled).is_err());
    part.clusters[0].graph.nodes[0].off = false;
    part.clusters[0].graph.nodes[0]
        .params
        .insert("value".into(), 1e9);
    let bytes = serde_json::to_vec(&part).unwrap();
    let invalid = Package::from_part(pkg.info().manifest.clone(), &bytes).unwrap();
    assert!(inspect_package(&invalid).is_err());
}

#[test]
fn compiled_registry_and_legacy_signatures_are_distinct() {
    let report = audit_registry();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.legacy_ui_aliases.len(), 4);
    assert!(!report.evaluation_performed);
    let cases: &[(&str, NodeKind, &[&str])] = &[
        (
            "implicit_schwarz_p",
            NodeKind::ImplicitSchwarzP,
            &["extent", "cell", "band", "resolution"],
        ),
        (
            "implicit_schwarz_d",
            NodeKind::ImplicitSchwarzD,
            &["extent", "cell", "band", "resolution"],
        ),
        (
            "implicit_smooth_union",
            NodeKind::ImplicitSmoothUnion,
            &[
                "extent",
                "radius_a",
                "radius_b",
                "separation",
                "smoothness",
                "resolution",
            ],
        ),
        (
            "opt_pareto_indices",
            NodeKind::OptParetoIndices,
            &["a", "b", "time_ms"],
        ),
        (
            "scientific_pareto_indices",
            NodeKind::ScientificParetoIndices,
            &["objectives", "cols"],
        ),
    ];
    for &(saved, kind, keys) in cases {
        assert_eq!(
            serde_json::from_value::<NodeKind>(serde_json::json!(saved)).unwrap(),
            kind
        );
        assert_eq!(
            kind.spec().inputs.iter().map(|p| p.key).collect::<Vec<_>>(),
            keys
        );
        assert_eq!(serde_json::to_value(kind).unwrap(), saved);
    }
    assert!(NodeKind::library().contains(&NodeKind::ImplicitSmoothDifference));
    assert!(NodeKind::library().contains(&NodeKind::ImplicitSmoothIntersection));
    assert_ne!(
        NodeKind::TpmsLattice.spec().inputs.len(),
        NodeKind::ImplicitSchwarzP.spec().inputs.len()
    );
    assert_ne!(
        NodeKind::ImplicitBlend.spec().inputs.len(),
        NodeKind::ImplicitSmoothUnion.spec().inputs.len()
    );
}

#[test]
fn legacy_implicit_outputs_survive_project_roundtrip() {
    let mut graph = Graph::default();
    let kinds = [
        NodeKind::ImplicitSchwarzP,
        NodeKind::ImplicitSchwarzD,
        NodeKind::ImplicitSmoothUnion,
    ];
    let mut ids = Vec::new();
    for kind in kinds {
        let id = graph.add(kind, [0., 0.]).unwrap();
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert("resolution".into(), 12.);
        ids.push(id);
    }
    let mut evaluator = Evaluator::default();
    let before = evaluator.evaluate(&graph, &|| false);
    let bytes = encode_normal_copy(&Project::new("Legacy", graph)).unwrap();
    let loaded = decode_project(&bytes).unwrap();
    let after = Evaluator::default().evaluate(&loaded.graph, &|| false);
    for (id, kind) in ids.into_iter().zip(kinds) {
        assert_eq!(loaded.graph.node(id).unwrap().kind, kind);
        let a = before.outputs[&id].as_ref().unwrap();
        let b = after.outputs[&id].as_ref().unwrap();
        assert_eq!(a.item_count(), 1);
        let Value::Mesh(mesh) = &a.branches.values().next().unwrap()[0] else {
            panic!("expected mesh");
        };
        assert!(!mesh.vertices.is_empty());
        assert!(!mesh.triangles.is_empty());
        assert_eq!(a, b);
    }
}

fn list(path: Vec<u32>, numbers: &[f64]) -> Tree {
    Tree {
        branches: BTreeMap::from([(
            path,
            numbers.iter().copied().map(Value::Number).collect(),
        )]),
    }
}

#[test]
fn pareto_layouts_keep_independent_saved_ports_and_expected_indices() {
    // Rows: (1,4), (2,2), (4,1), (3,3), (2,2), (5,5).
    // 3 and 5 are dominated; both equal nondominated rows survive.
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let row_major = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let old = graph.add(NodeKind::OptParetoIndices, [0., 0.]).unwrap();
    let new = graph
        .add(NodeKind::ScientificParetoIndices, [0., 0.])
        .unwrap();
    graph.connect(a, old, "a").unwrap();
    graph.connect(b, old, "b").unwrap();
    graph.connect(row_major, new, "objectives").unwrap();
    graph
        .node_mut(old)
        .unwrap()
        .params
        .insert("time_ms".into(), 2000.);
    let bytes = encode_normal_copy(&Project::new("Pareto", graph)).unwrap();
    let loaded = decode_project(&bytes).unwrap();
    let graph = loaded.graph;
    assert_eq!(graph.node(old).unwrap().kind, NodeKind::OptParetoIndices);
    assert_eq!(
        graph.node(new).unwrap().kind,
        NodeKind::ScientificParetoIndices
    );
    let mut outputs = BTreeMap::from([
        (a, Ok(list(vec![0], &[1., 2., 4., 3., 2., 5.]))),
        (b, Ok(list(vec![0], &[4., 2., 1., 3., 2., 5.]))),
        (
            row_major,
            Ok(list(
                vec![0],
                &[1., 4., 2., 2., 4., 1., 3., 3., 2., 2., 5., 5.],
            )),
        ),
    ]);
    let expected = list(vec![0], &[0., 1., 2., 4.]);
    for id in [old, new] {
        assert_eq!(
            cluster::evaluate_any(&graph, graph.node(id).unwrap(), &outputs, &|| false).unwrap(),
            expected
        );
    }
    outputs.insert(b, Ok(list(vec![2], &[4., 2., 1., 3., 2., 5.])));
    assert!(
        cluster::evaluate_any(&graph, graph.node(old).unwrap(), &outputs, &|| false).is_err()
    );
    outputs.insert(row_major, Ok(list(vec![0], &[1., 4., 2.])));
    assert!(
        cluster::evaluate_any(&graph, graph.node(new).unwrap(), &outputs, &|| false).is_err()
    );
}

#[test]
fn registry_cli_reports_json_and_usage_failure() {
    let exe = env!("CARGO_BIN_EXE_nodes-contract-audit");
    let output = Command::new(exe).arg("registry").output().unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["ok"], output.status.success());
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["evaluation_performed"], false);
    assert_eq!(
        report["report"]["legacy_ui_aliases"]["opt_pareto_indices"],
        "scientific_pareto_indices"
    );
    assert!(output.status.success(), "{report}");
    let output = Command::new(exe).arg("unsupported").output().unwrap();
    let error: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(error["ok"], false);
    assert!(error["error"].is_string());
}
