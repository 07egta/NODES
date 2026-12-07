use nodes::cluster::{self, ClusterDef, ClusterPort, ClusterTarget};
use nodes::engine::Evaluator;
use nodes::function_graph::{
    ArgumentDefault, FunctionCall, FunctionDefinition, FunctionInput, FunctionLibrary,
    FunctionOutput, FunctionRef, MAX_FUNCTION_BYTES,
};
use nodes::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use std::collections::BTreeMap;

fn reference(minor: u32) -> FunctionRef {
    FunctionRef {
        id: "test.arithmetic".into(),
        major: 1,
        minor,
    }
}

fn number(value: f64) -> Tree {
    Tree::single(Value::Number(value))
}

fn port(node: NodeId, key: &str) -> ClusterPort {
    ClusterPort {
        node,
        key: key.into(),
        label: key.into(),
        additional_targets: Vec::new(),
    }
}

fn input(
    name: &str,
    slot: usize,
    kind: DataType,
    default: Option<ArgumentDefault>,
) -> FunctionInput {
    FunctionInput {
        name: name.into(),
        slot,
        kind,
        default,
    }
}

fn output(name: &str, node: NodeId, kind: DataType) -> FunctionOutput {
    FunctionOutput {
        name: name.into(),
        node,
        kind,
    }
}

fn arithmetic() -> (Graph, Vec<FunctionInput>, Vec<FunctionOutput>) {
    let mut inner = Graph::default();
    let add = inner.add(NodeKind::Add, [0., 0.]).unwrap();
    let mul = inner.add(NodeKind::Multiply, [200., 0.]).unwrap();
    let mut ports = vec![port(add, "a"), port(add, "b")];
    for exposed in &mut ports {
        exposed.additional_targets.push(ClusterTarget {
            node: mul,
            key: exposed.key.clone(),
        });
    }
    let graph = Graph {
        clusters: vec![ClusterDef {
            id: 7,
            name: "Arithmetic".into(),
            graph: inner,
            inputs: ports,
            output: add,
        }],
        ..Graph::default()
    };
    let inputs = vec![
        input("x", 0, DataType::Number, None),
        input("y", 1, DataType::Number, Some(ArgumentDefault::Number(3.))),
    ];
    let outputs = vec![
        output("sum", add, DataType::Number),
        output("product", mul, DataType::Number),
    ];
    (graph, inputs, outputs)
}

fn call(minor: u32, arguments: BTreeMap<String, Tree>) -> FunctionCall {
    FunctionCall {
        target: reference(minor),
        arguments,
    }
}

#[test]
fn named_arguments_multiple_outputs_snapshot_and_exact_version() {
    let (mut graph, inputs, outputs) = arithmetic();
    let before = graph.clone();
    let def = FunctionDefinition::from_cluster(&graph, 7, reference(0), inputs, outputs).unwrap();
    assert_eq!(graph, before);
    // Source edits do not change the captured definition.
    graph.clusters[0].graph.nodes[0].off = true;
    let mut library = FunctionLibrary::default();
    library.register(def.clone()).unwrap();
    assert!(library.register(def.clone()).is_err());
    let first = library
        .invoke(call(0, BTreeMap::from([("x".into(), number(4.))])), &|| {
            false
        })
        .unwrap();
    assert_eq!(first["sum"], number(7.));
    assert_eq!(first["product"], number(12.));
    let second = library
        .invoke(
            call(
                0,
                BTreeMap::from([("y".into(), number(5.)), ("x".into(), number(2.))]),
            ),
            &|| false,
        )
        .unwrap();
    assert_eq!(second["sum"], number(7.));
    assert_eq!(second["product"], number(10.));
    assert!(library.invoke(call(1, BTreeMap::new()), &|| false).is_err());
    assert!(def.invoke(call(1, BTreeMap::new()), &|| false).is_err());
}

#[test]
fn required_unknown_wrong_type_nonfinite_and_cancelled_calls_are_atomic() {
    let (graph, inputs, outputs) = arithmetic();
    let def = FunctionDefinition::from_cluster(&graph, 7, reference(0), inputs, outputs).unwrap();
    for args in [
        BTreeMap::new(),
        BTreeMap::from([("z".into(), number(1.))]),
        BTreeMap::from([("x".into(), Tree::single(Value::Point([1., 2., 3.])))]),
        BTreeMap::from([("x".into(), number(f64::NAN))]),
    ] {
        assert!(def.invoke(call(0, args), &|| false).is_err());
    }
    let args = BTreeMap::from([("x".into(), number(4.))]);
    assert!(def.invoke(call(0, args.clone()), &|| true).is_err());
    let checks = std::cell::Cell::new(0);
    let stopped = def.invoke(call(0, args.clone()), &|| {
        checks.set(checks.get() + 1);
        checks.get() > 7
    });
    assert!(stopped.is_err());
    assert_eq!(
        def.invoke(call(0, args), &|| false).unwrap()["product"],
        number(12.)
    );
}

#[test]
fn function_package_roundtrip_and_legacy_morph_remain_separate() {
    let (mut graph, inputs, outputs) = arithmetic();
    let x = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let y = graph.add(NodeKind::Number, [0., 100.]).unwrap();
    graph.node_mut(x).unwrap().params.insert("value".into(), 4.);
    graph.node_mut(y).unwrap().params.insert("value".into(), 3.);
    let instance = cluster::instantiate(&mut graph, 7, [200., 0.]).unwrap();
    graph.connect(x, instance, "in0").unwrap();
    graph.connect(y, instance, "in1").unwrap();

    let def = FunctionDefinition::from_cluster(&graph, 7, reference(0), inputs, outputs).unwrap();
    let encoded = def.encode().unwrap();
    let loaded = FunctionDefinition::decode(&encoded).unwrap();
    assert_eq!(loaded.encode().unwrap(), encoded);
    let result = loaded
        .invoke(call(0, BTreeMap::from([("x".into(), number(4.))])), &|| {
            false
        })
        .unwrap();
    assert_eq!(result["sum"], number(7.));
    assert_eq!(result["product"], number(12.));

    let project = Project::new("legacy", graph);
    let bytes = persistence::encode_normal_copy(&project).unwrap();
    let loaded_project = persistence::decode_project(&bytes).unwrap();
    let legacy = Evaluator::default().evaluate(&loaded_project.graph, &|| false);
    assert_eq!(legacy.outputs[&instance].as_ref().unwrap(), &result["sum"]);
    assert!(persistence::decode_project(&encoded).is_err());

    let mut malformed: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    malformed["schema_version"] = 2.into();
    assert!(FunctionDefinition::decode(&serde_json::to_vec(&malformed).unwrap()).is_err());
    assert!(FunctionDefinition::decode(&vec![0; MAX_FUNCTION_BYTES + 1]).is_err());
}

#[test]
fn incompatible_bindings_are_rejected_before_execution() {
    let (graph, inputs, outputs) = arithmetic();
    let validate = |inputs, outputs| {
        FunctionDefinition::from_cluster(&graph, 7, reference(0), inputs, outputs)
    };
    let mut bad = inputs.clone();
    bad[1].name = bad[0].name.clone();
    assert!(validate(bad, outputs.clone()).is_err());
    let mut bad = inputs.clone();
    bad[1].slot = 0;
    assert!(validate(bad, outputs.clone()).is_err());
    let mut bad = inputs.clone();
    bad[0].slot = 8;
    assert!(validate(bad, outputs.clone()).is_err());
    let mut bad = inputs.clone();
    bad[0].kind = DataType::Any; // Any cannot promise a numeric-only fan-out.
    assert!(validate(bad, outputs.clone()).is_err());
    let mut bad = inputs.clone();
    bad[1].default = Some(ArgumentDefault::Point([0.; 3]));
    assert!(validate(bad, outputs.clone()).is_err());
    let mut bad = inputs.clone();
    bad[1].default = Some(ArgumentDefault::Number(f64::INFINITY));
    assert!(validate(bad, outputs.clone()).is_err());
    let mut bad = inputs.clone();
    bad[1].default = Some(ArgumentDefault::Number(1e9));
    assert!(validate(bad, outputs.clone()).is_err());
    let mut bad_outputs = outputs.clone();
    bad_outputs[1].kind = DataType::Point;
    assert!(validate(inputs.clone(), bad_outputs).is_err());
    let mut bad_outputs = outputs.clone();
    bad_outputs[1].node = NodeId::MAX;
    assert!(validate(inputs.clone(), bad_outputs).is_err());
    let mut bad_outputs = outputs.clone();
    bad_outputs[1].node = bad_outputs[0].node;
    assert!(validate(inputs, bad_outputs).is_err());
}

#[test]
fn tree_paths_empty_branches_explicit_empty_default_and_dynamic_output_type() {
    let mut inner = Graph::default();
    let reroute = inner.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let graph = Graph {
        clusters: vec![ClusterDef {
            id: 7,
            name: "Identity".into(),
            graph: inner,
            inputs: vec![port(reroute, "value")],
            output: reroute,
        }],
        ..Graph::default()
    };
    let inputs = vec![input(
        "x",
        0,
        DataType::Any,
        Some(ArgumentDefault::EmptyTree),
    )];
    let def = FunctionDefinition::from_cluster(
        &graph,
        7,
        reference(0),
        inputs.clone(),
        vec![output("value", reroute, DataType::Any)],
    )
    .unwrap();
    let tree = Tree {
        branches: BTreeMap::from([
            (
                vec![3, 7],
                vec![Value::Number(2.), Value::Point([1., 2., 3.])],
            ),
            (vec![8], Vec::new()),
        ]),
    };
    let result = def
        .invoke(
            call(0, BTreeMap::from([("x".into(), tree.clone())])),
            &|| false,
        )
        .unwrap();
    assert_eq!(result["value"], tree);
    assert_eq!(
        def.invoke(call(0, BTreeMap::new()), &|| false).unwrap()["value"],
        Tree::default()
    );
    let narrowed = FunctionDefinition::from_cluster(
        &graph,
        7,
        reference(0),
        inputs,
        vec![output("value", reroute, DataType::Number)],
    )
    .unwrap();
    assert!(
        narrowed
            .invoke(call(0, BTreeMap::from([("x".into(), tree)])), &|| false)
            .is_err()
    );
}

#[test]
fn nested_definition_types_and_cycles_use_existing_cluster_validation() {
    let (mut graph, _, _) = arithmetic();
    let mut inner = Graph::default();
    let instance = inner.add(NodeKind::Cluster, [0., 0.]).unwrap();
    inner.node_mut(instance).unwrap().cluster = Some(7);
    graph.clusters.push(ClusterDef {
        id: 8,
        name: "Nested".into(),
        graph: inner,
        inputs: vec![port(instance, "in0"), port(instance, "in1")],
        output: instance,
    });
    let inputs = vec![
        input("x", 0, DataType::Number, None),
        input("y", 1, DataType::Number, Some(ArgumentDefault::Number(3.))),
    ];
    let outputs = vec![output("sum", instance, DataType::Number)];
    let def =
        FunctionDefinition::from_cluster(&graph, 8, reference(0), inputs.clone(), outputs.clone())
            .unwrap();
    assert_eq!(
        def.invoke(call(0, BTreeMap::from([("x".into(), number(4.))])), &|| {
            false
        })
        .unwrap()["sum"],
        number(7.)
    );
    let mut bad = inputs.clone();
    bad[0].kind = DataType::Point;
    assert!(
        FunctionDefinition::from_cluster(&graph, 8, reference(0), bad, outputs.clone()).is_err()
    );
    let inner = &mut graph.clusters[0].graph;
    let cyclic = inner.add(NodeKind::Cluster, [400., 0.]).unwrap();
    inner.node_mut(cyclic).unwrap().cluster = Some(8);
    assert!(FunctionDefinition::from_cluster(&graph, 8, reference(0), inputs, outputs).is_err());
}

#[test]
fn minor_upgrade_is_explicit_and_preserves_names_types_defaults() {
    let (mut graph, mut inputs, mut outputs) = arithmetic();
    let old =
        FunctionDefinition::from_cluster(&graph, 7, reference(0), inputs.clone(), outputs.clone())
            .unwrap();
    // Reordering the declaration does not change the name-to-slot contract.
    inputs.reverse();
    outputs.reverse();
    let new =
        FunctionDefinition::from_cluster(&graph, 7, reference(1), inputs.clone(), outputs.clone())
            .unwrap();
    new.check_compatible_upgrade_from(&old).unwrap();

    let extra = graph.clusters[0]
        .graph
        .add(NodeKind::Reroute, [400., 0.])
        .unwrap();
    graph.clusters[0].inputs.push(port(extra, "value"));
    inputs.push(input(
        "extra",
        2,
        DataType::Any,
        Some(ArgumentDefault::EmptyTree),
    ));
    outputs.push(output("extra", extra, DataType::Any));
    let extended =
        FunctionDefinition::from_cluster(&graph, 7, reference(2), inputs.clone(), outputs.clone())
            .unwrap();
    extended.check_compatible_upgrade_from(&old).unwrap();
    let mut required = inputs.clone();
    required.last_mut().unwrap().default = None;
    let breaking =
        FunctionDefinition::from_cluster(&graph, 7, reference(2), required, outputs.clone())
            .unwrap();
    assert!(breaking.check_compatible_upgrade_from(&old).is_err());
    let mut changed_default = inputs.clone();
    changed_default
        .iter_mut()
        .find(|arg| arg.name == "y")
        .unwrap()
        .default = Some(ArgumentDefault::Number(4.));
    let breaking =
        FunctionDefinition::from_cluster(&graph, 7, reference(2), changed_default, outputs.clone())
            .unwrap();
    assert!(breaking.check_compatible_upgrade_from(&old).is_err());
    outputs.retain(|result| result.name != "product");
    let breaking =
        FunctionDefinition::from_cluster(&graph, 7, reference(2), inputs, outputs).unwrap();
    assert!(breaking.check_compatible_upgrade_from(&old).is_err());

    // Compatible does not mean automatic: both versions remain independently callable.
    let mut library = FunctionLibrary::default();
    library.register(old).unwrap();
    library.register(new).unwrap();
    for minor in [0, 1] {
        assert_eq!(
            library
                .invoke(
                    call(minor, BTreeMap::from([("x".into(), number(4.))])),
                    &|| false
                )
                .unwrap()["sum"],
            number(7.)
        );
    }
}

#[test]
fn an_explicit_empty_argument_does_not_fall_back_to_a_nonempty_default() {
    let mut inner = Graph::default();
    let reroute = inner.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let graph = Graph {
        clusters: vec![ClusterDef {
            id: 7,
            name: "Identity".into(),
            graph: inner,
            inputs: vec![port(reroute, "value")],
            output: reroute,
        }],
        ..Graph::default()
    };
    let def = FunctionDefinition::from_cluster(
        &graph,
        7,
        reference(0),
        vec![input(
            "x",
            0,
            DataType::Point,
            Some(ArgumentDefault::Point([1., 2., 3.])),
        )],
        vec![output("value", reroute, DataType::Point)],
    )
    .unwrap();
    let loaded = FunctionDefinition::decode(&def.encode().unwrap()).unwrap();
    assert_eq!(
        loaded.invoke(call(0, BTreeMap::new()), &|| false).unwrap()["value"],
        Tree::single(Value::Point([1., 2., 3.]))
    );
    assert_eq!(
        loaded
            .invoke(
                call(0, BTreeMap::from([("x".into(), Tree::default())])),
                &|| false,
            )
            .unwrap()["value"],
        Tree::default()
    );
}

#[test]
fn a_failed_secondary_result_reports_internal_node_and_no_partial_map() {
    let (mut graph, inputs, mut outputs) = arithmetic();
    let root = &mut graph.clusters[0];
    let divide = root.graph.add(NodeKind::Divide, [400., 0.]).unwrap();
    for exposed in &mut root.inputs {
        exposed.additional_targets.push(ClusterTarget {
            node: divide,
            key: exposed.key.clone(),
        });
    }
    outputs.push(output("quotient", divide, DataType::Number));
    let def = FunctionDefinition::from_cluster(&graph, 7, reference(0), inputs, outputs).unwrap();
    let invalid = call(
        0,
        BTreeMap::from([("x".into(), number(4.)), ("y".into(), number(0.))]),
    );
    let error = def.invoke(invalid, &|| false).unwrap_err();
    assert!(error.contains("Arithmetic") && error.contains(&format!("ID {divide}")));
    let ok = def
        .invoke(call(0, BTreeMap::from([("x".into(), number(6.))])), &|| {
            false
        })
        .unwrap();
    assert_eq!(ok["sum"], number(9.));
    assert_eq!(ok["quotient"], number(2.));
}

#[test]
fn lazy_function_branch_checks_contract_without_invoking_the_other_graph() {
    let (mut graph, inputs, outputs) = arithmetic();
    let mut library = FunctionLibrary::default();
    library
        .register(
            FunctionDefinition::from_cluster(
                &graph,
                7,
                reference(0),
                inputs.clone(),
                outputs.clone(),
            )
            .unwrap(),
        )
        .unwrap();
    let mul = graph.clusters[0]
        .graph
        .nodes
        .iter_mut()
        .find(|node| node.kind == NodeKind::Multiply)
        .unwrap();
    mul.kind = NodeKind::Divide;
    let mut reversed = outputs.clone();
    reversed.reverse();
    library
        .register(
            FunctionDefinition::from_cluster(
                &graph,
                7,
                reference(1),
                inputs.clone(),
                reversed,
            )
            .unwrap(),
        )
        .unwrap();

    let good = library
        .invoke_if(
            &number(1.),
            &reference(0),
            &reference(1),
            |selected, _| {
                assert_eq!(selected, &reference(0));
                Ok(BTreeMap::from([("x".into(), number(4.))]))
            },
            &|| false,
        )
        .unwrap();
    assert_eq!(good["sum"], number(7.));
    assert_eq!(good["product"], number(12.));

    let bad = library.invoke_if(
        &number(0.),
        &reference(0),
        &reference(1),
        |selected, _| {
            assert_eq!(selected, &reference(1));
            Ok(BTreeMap::from([
                ("x".into(), number(4.)),
                ("y".into(), number(0.)),
            ]))
        },
        &|| false,
    );
    assert!(bad.is_err());
    let recovered = library
        .invoke_if(
            &number(-1.),
            &reference(1),
            &reference(0),
            |selected, _| {
                assert_eq!(selected, &reference(1));
                Ok(BTreeMap::from([
                    ("x".into(), number(4.)),
                    ("y".into(), number(2.)),
                ]))
            },
            &|| false,
        )
        .unwrap();
    assert_eq!(recovered["product"], number(2.));

    library
        .register(
            FunctionDefinition::from_cluster(
                &graph,
                7,
                reference(2),
                inputs,
                vec![outputs[0].clone()],
            )
            .unwrap(),
        )
        .unwrap();
    assert!(
        library
            .invoke_if(
                &number(1.),
                &reference(0),
                &reference(2),
                |_, _| panic!("incompatible branch must not evaluate arguments"),
                &|| false,
            )
            .is_err()
    );
    for condition in [
        Tree::default(),
        number(f64::NAN),
        Tree::single(Value::Point([0., 0., 0.])),
    ] {
        assert!(
            library
                .invoke_if(
                    &condition,
                    &reference(0),
                    &reference(1),
                    |_, _| panic!("invalid condition must not evaluate arguments"),
                    &|| false,
                )
                .is_err()
        );
    }
    assert!(
        library
            .invoke_if(
                &number(1.),
                &reference(0),
                &reference(1),
                |_, _| panic!("cancelled branch must not evaluate arguments"),
                &|| true,
            )
            .is_err()
    );
}

#[test]
fn external_objective_contract_requires_one_finite_declared_number() {
    let (graph, inputs, outputs) = arithmetic();
    let mut library = FunctionLibrary::default();
    library
        .register(
            FunctionDefinition::from_cluster(&graph, 7, reference(0), inputs, outputs).unwrap(),
        )
        .unwrap();
    let args = || BTreeMap::from([("x".into(), number(4.))]);
    assert_eq!(
        library
            .invoke_scalar(call(0, args()), "product", &|| false)
            .unwrap(),
        12.
    );
    assert!(
        library
            .invoke_scalar(call(0, args()), "missing", &|| false)
            .is_err()
    );
    let list = Tree {
        branches: BTreeMap::from([(vec![0], vec![Value::Number(1.), Value::Number(2.)])]),
    };
    assert!(
        library
            .invoke_scalar(
                call(0, BTreeMap::from([("x".into(), list)])),
                "product",
                &|| false,
            )
            .is_err()
    );
    assert!(
        library
            .invoke_scalar(call(0, args()), "product", &|| true)
            .is_err()
    );
}
