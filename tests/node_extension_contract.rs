use nodes::cluster;
use nodes::engine::Evaluator;
use nodes::extension_contract::{
    ContractInput, PackageContract, audit_registry, import_checked, inspect_package, verify_package,
};
use nodes::model::{DataType, Graph, NodeKind, Value};
use nodes::node_package::{Manifest, Package};
use nodes::persistence::{Project, decode_project, encode_normal_copy};

fn package() -> Package {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.node_mut(id).unwrap().params.insert("value".into(), 17.);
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
        graph.node_mut(id).unwrap().params.insert("resolution".into(), 12.);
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
