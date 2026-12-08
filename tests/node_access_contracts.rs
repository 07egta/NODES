//! Access contracts are explicit product behavior, not claims of GH equivalence.
use nodes::data_tree::MATCH_PARAM;
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::node_access::{
    InputAccess as A, for_input, supports_item_matching, uses_list_access, uses_ordinal_matching,
};

#[test]
fn mathematical_list_ports_and_scalar_settings_are_distinguished() {
    let cases: &[(NodeKind, &[A])] = &[
        (NodeKind::Average, &[A::List]),
        (NodeKind::SetUnion, &[A::List, A::List]),
        (NodeKind::EvaluateDomain, &[A::List, A::List]),
        (NodeKind::DomainEndpoint, &[A::List, A::FirstItem]),
        (
            NodeKind::MatrixMultiply,
            &[A::List, A::List, A::FirstItem, A::FirstItem, A::FirstItem],
        ),
        (NodeKind::LinearSolve, &[A::List, A::List, A::FirstItem]),
        (NodeKind::ClosestPoint, &[A::List, A::List]),
    ];
    for &(kind, expected) in cases {
        assert_eq!(kind.spec().inputs.len(), expected.len(), "{kind:?}");
        assert!(uses_list_access(kind), "{kind:?}");
        assert!(!supports_item_matching(kind), "{kind:?}");
        for (index, access) in expected.iter().copied().enumerate() {
            assert_eq!(for_input(kind, index), Some(access), "{kind:?}/{index}");
        }
    }
}

#[test]
fn curve_and_generation_ports_describe_their_actual_adapters() {
    let cases: &[(NodeKind, &[A])] = &[
        (
            NodeKind::CurveWeightedNurbs,
            &[A::List, A::List, A::List, A::FirstItem, A::FirstItem],
        ),
        (NodeKind::CurvePolyline, &[A::List, A::FirstItem]),
        (NodeKind::CurveShatter, &[A::List, A::List, A::FirstItem]),
        (NodeKind::Voronoi2d, &[A::List, A::FirstItem, A::FirstItem]),
        (
            NodeKind::PowerDiagram2d,
            &[A::List, A::List, A::FirstItem, A::FirstItem],
        ),
        (
            NodeKind::LloydRelax2d,
            &[A::List, A::FirstItem, A::FirstItem, A::FirstItem],
        ),
        (NodeKind::MultiAttractor, &[A::List, A::List]),
        (NodeKind::PointArray, &[A::List, A::SingleItem]),
        (NodeKind::MeshConstruct, &[A::List, A::List]),
    ];
    for &(kind, expected) in cases {
        assert_eq!(kind.spec().inputs.len(), expected.len(), "{kind:?}");
        assert!(uses_list_access(kind), "{kind:?}");
        assert!(!supports_item_matching(kind), "{kind:?}");
        for (index, access) in expected.iter().copied().enumerate() {
            assert_eq!(for_input(kind, index), Some(access), "{kind:?}/{index}");
        }
    }
}

#[test]
fn whole_tree_and_legacy_special_routes_keep_their_contracts() {
    assert_eq!(for_input(NodeKind::PartitionList, 0), Some(A::Tree));
    assert_eq!(for_input(NodeKind::PartitionList, 1), Some(A::FirstItem));
    assert_eq!(for_input(NodeKind::TreeItem, 0), Some(A::Tree));
    assert_eq!(for_input(NodeKind::TreeItem, 1), Some(A::List));
    assert_eq!(for_input(NodeKind::TreeItem, 2), Some(A::FirstItem));
    assert_eq!(for_input(NodeKind::UnflattenTree, 1), Some(A::Tree));
    assert_eq!(for_input(NodeKind::Output, 0), Some(A::Tree));
    assert_eq!(for_input(NodeKind::Loft, 0), Some(A::List));
    assert_eq!(for_input(NodeKind::Loft, 1), Some(A::FirstItem));
    assert_eq!(for_input(NodeKind::ImportMesh, 0), Some(A::FirstItem));
    assert_eq!(for_input(NodeKind::Script, 0), Some(A::Custom));
    for kind in [
        NodeKind::TreeItem,
        NodeKind::PartitionList,
        NodeKind::ImportMesh,
        NodeKind::Script,
        NodeKind::Cluster,
        NodeKind::Loft,
    ] {
        assert!(!supports_item_matching(kind), "{kind:?}");
    }
}

#[test]
fn catalog_ports_are_total_and_nonexistent_ports_are_not_invented() {
    for &kind in NodeKind::all() {
        for index in 0..kind.spec().inputs.len() {
            let access =
                for_input(kind, index).expect("every declared input needs access metadata");
            assert!(!access.label().is_empty());
            assert!(!access.description().is_empty());
        }
        assert_eq!(for_input(kind, kind.spec().inputs.len()), None, "{kind:?}");
        if uses_list_access(kind) {
            assert!(!supports_item_matching(kind), "{kind:?}");
        }
    }
}

#[test]
fn only_new_families_default_to_ordinal_matching() {
    for kind in [
        NodeKind::Add,
        NodeKind::Circle,
        NodeKind::Series,
        NodeKind::Remap,
        NodeKind::Loft,
        NodeKind::Script,
        NodeKind::Cluster,
        NodeKind::ImportMesh,
    ] {
        assert!(!uses_ordinal_matching(kind), "legacy {kind:?}");
    }
    for kind in [
        NodeKind::Lerp,
        NodeKind::SetUnion,
        NodeKind::CurveWeightedNurbs,
        NodeKind::CurveEvaluate,
        NodeKind::Voronoi2d,
        NodeKind::MeshConstruct,
        NodeKind::MeshArea,
        NodeKind::PlaneSurface,
        NodeKind::BrepUnion,
        NodeKind::RepeatData,
    ] {
        assert!(uses_ordinal_matching(kind), "new {kind:?}");
    }
    assert!(supports_item_matching(NodeKind::Add));
    assert!(supports_item_matching(NodeKind::Lerp));
    assert!(supports_item_matching(NodeKind::CurveEvaluate));
    assert!(supports_item_matching(NodeKind::BrepUnion));
}

fn branched_inputs() -> (Graph, NodeId, NodeId) {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Series, [0., 100.]).unwrap();
    graph.node_mut(a).unwrap().params.extend([
        ("start".into(), 1.),
        ("step".into(), 1.),
        ("count".into(), 2.),
    ]);
    graph.node_mut(b).unwrap().params.extend([
        ("start".into(), 10.),
        ("step".into(), 10.),
        ("count".into(), 2.),
    ]);
    let graft_a = graph.add(NodeKind::Graft, [200., 0.]).unwrap();
    let graft_b = graph.add(NodeKind::Graft, [200., 100.]).unwrap();
    graph.connect(a, graft_a, "geometry").unwrap();
    graph.connect(b, graft_b, "geometry").unwrap();
    let rename_b = graph.add(NodeKind::PathMapper, [400., 100.]).unwrap();
    graph.connect(graft_b, rename_b, "tree").unwrap();
    graph.node_mut(rename_b).unwrap().script = "{A;B}->{9;B}".into();
    (graph, graft_a, rename_b)
}
fn output(graph: &Graph, node: NodeId) -> Tree {
    Evaluator::default()
        .evaluate(graph, &|| false)
        .outputs
        .remove(&node)
        .unwrap()
        .unwrap()
}
fn numbers(v: &[f64]) -> Vec<Value> {
    v.iter().copied().map(Value::Number).collect()
}

#[test]
fn new_list_and_item_nodes_match_disjoint_branch_paths_ordinally() {
    let (mut graph, a, b) = branched_inputs();
    let union = graph.add(NodeKind::SetUnion, [600., 0.]).unwrap();
    graph.connect(a, union, "list").unwrap();
    graph.connect(b, union, "other").unwrap();
    let result = output(&graph, union);
    assert_eq!(
        result.branches,
        [
            (vec![0, 0], numbers(&[1., 10.])),
            (vec![0, 1], numbers(&[2., 20.])),
        ]
        .into()
    );
    let lerp = graph.add(NodeKind::Lerp, [600., 100.]).unwrap();
    graph.connect(a, lerp, "a").unwrap();
    graph.connect(b, lerp, "b").unwrap();
    graph.node_mut(lerp).unwrap().params.insert("t".into(), 0.5);
    assert_eq!(
        output(&graph, lerp).branches,
        [(vec![0, 0], numbers(&[5.5])), (vec![0, 1], numbers(&[11.])),].into()
    );
}

#[test]
fn legacy_item_paths_remain_unchanged_until_matching_is_selected() {
    let (mut graph, a, b) = branched_inputs();
    let sum = graph.add(NodeKind::Add, [600., 0.]).unwrap();
    graph.connect(a, sum, "a").unwrap();
    graph.connect(b, sum, "b").unwrap();
    let legacy = output(&graph, sum);
    assert_eq!(legacy.branches.len(), 4);
    assert_eq!(legacy.item_count(), 0);
    graph
        .node_mut(sum)
        .unwrap()
        .params
        .insert(MATCH_PARAM.into(), 0.);
    assert_eq!(
        output(&graph, sum).branches,
        [(vec![0, 0], numbers(&[11.])), (vec![0, 1], numbers(&[22.])),].into()
    );
}


// Public GH1 component descriptions inform these fixtures; no Rhino runtime
// oracle is claimed. GH2-specific Weave rules remain a separate contract.
mod stream_routing_compatibility {
    use super::{for_input, numbers, A, Evaluator, Graph, NodeId, NodeKind, Tree, Value};
    use nodes::gh_sets::{run_list, run_tree};
    use serde_json::Value as Json;

    fn fixture() -> Json {
        serde_json::from_str(include_str!("fixtures/stream-routing-contracts.json"))
            .expect("valid stream-routing fixture")
    }

    fn number_values(value: &Json) -> Vec<f64> {
        value
            .as_array()
            .expect("number array")
            .iter()
            .map(|v| v.as_f64().expect("finite JSON number"))
            .collect()
    }

    fn tree_from_fixture(value: &Json) -> Tree {
        let branches = value["branches"]
            .as_array()
            .expect("tree branches")
            .iter()
            .map(|branch| {
                let path = branch["path"]
                    .as_array()
                    .expect("path")
                    .iter()
                    .map(|v| v.as_u64().expect("nonnegative path index") as u32)
                    .collect::<Vec<_>>();
                (path, numbers(&number_values(&branch["values"])))
            })
            .collect();
        Tree { branches }
    }

    fn number_tree(values: &[f64]) -> Tree {
        Tree {
            branches: [(vec![0], numbers(values))].into(),
        }
    }

    fn setting_tree(value: f64) -> Tree {
        number_tree(&[value])
    }

    fn baked(graph: &mut Graph, tree: &Tree) -> NodeId {
        let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        graph.bake_node(id, tree).unwrap();
        id
    }

    fn evaluate(graph: &Graph, node: NodeId) -> Result<Tree, String> {
        let mut result = Evaluator::default().evaluate(graph, &|| false);
        result
            .outputs
            .remove(&node)
            .expect("the target node has an evaluator output")
    }

    fn input_keys(kind: NodeKind) -> Vec<&'static str> {
        kind.spec().inputs.iter().map(|input| input.key).collect()
    }

    fn weave_graph(pattern: &[f64], a: &[f64], b: &[f64]) -> (Graph, NodeId) {
        let mut graph = Graph::default();
        let pattern_id = baked(&mut graph, &number_tree(pattern));
        let a_id = baked(&mut graph, &number_tree(a));
        let b_id = baked(&mut graph, &number_tree(b));
        let weave = graph.add(NodeKind::SetWeave, [300., 0.]).unwrap();
        graph.connect(pattern_id, weave, "pattern").unwrap();
        graph.connect(a_id, weave, "a").unwrap();
        graph.connect(b_id, weave, "b").unwrap();
        (graph, weave)
    }

    fn filter_graph(
        gate: f64,
        a: Option<&Tree>,
        b: Option<&Tree>,
    ) -> (Graph, NodeId) {
        let mut graph = Graph::default();
        let filter = graph.add(NodeKind::StreamFilter, [300., 0.]).unwrap();
        graph
            .node_mut(filter)
            .unwrap()
            .params
            .insert("gate".into(), gate);
        if let Some(tree) = a {
            let source = baked(&mut graph, tree);
            graph.connect(source, filter, "a").unwrap();
        }
        if let Some(tree) = b {
            let source = baked(&mut graph, tree);
            graph.connect(source, filter, "b").unwrap();
        }
        (graph, filter)
    }

    fn stream_gate_graph(
        gate: f64,
        output: f64,
        data: Option<&Tree>,
    ) -> (Graph, NodeId) {
        let mut graph = Graph::default();
        let stream_gate = graph.add(NodeKind::StreamGate, [300., 0.]).unwrap();
        graph.node_mut(stream_gate).unwrap().params.extend([
            ("gate".into(), gate),
            ("output".into(), output),
        ]);
        if let Some(tree) = data {
            let source = baked(&mut graph, tree);
            graph.connect(source, stream_gate, "data").unwrap();
        }
        (graph, stream_gate)
    }

    #[test]
    fn weave_uses_pattern_a_b_order_and_repeats_over_unequal_streams() {
        let fixture = fixture();
        assert_eq!(
            input_keys(NodeKind::SetWeave),
            fixture["weave"]["port_order"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect::<Vec<_>>()
        );
        for index in 0..3 {
            assert_eq!(for_input(NodeKind::SetWeave, index), Some(A::List));
        }

        for case in fixture["weave"]["cases"].as_array().unwrap() {
            let pattern = numbers(&number_values(&case["pattern"]));
            let a = numbers(&number_values(&case["a"]));
            let b = numbers(&number_values(&case["b"]));
            let expected = numbers(&number_values(&case["expected"]));
            let actual = run_list(
                NodeKind::SetWeave,
                &[pattern.as_slice(), a.as_slice(), b.as_slice()],
                &|| false,
            )
            .unwrap_or_else(|error| panic!("{}: {error}", case["id"]));
            assert_eq!(actual, expected, "{}", case["id"]);
        }

        for case in fixture["weave"]["invalid_cases"].as_array().unwrap() {
            let pattern = numbers(&number_values(&case["pattern"]));
            let a = numbers(&number_values(&case["a"]));
            let b = numbers(&number_values(&case["b"]));
            let error = run_list(
                NodeKind::SetWeave,
                &[pattern.as_slice(), a.as_slice(), b.as_slice()],
                &|| false,
            )
            .unwrap_err();
            assert!(
                error.contains(case["error_contains"].as_str().unwrap()),
                "{}: {error}",
                case["id"]
            );
        }

        // The graph adapter must retain the declared Pattern/A/B port order.
        let (graph, weave) = weave_graph(&[1., 0.], &[1., 2.], &[10., 20.]);
        let actual = evaluate(&graph, weave).unwrap();
        assert_eq!(
            actual.branches.values().flatten().cloned().collect::<Vec<_>>(),
            numbers(&[10., 1., 20., 2.])
        );
    }

    #[test]
    fn stream_filter_and_gate_preserve_complete_tree_topology() {
        let fixture = fixture();
        let a = tree_from_fixture(&fixture["trees"]["a"]);
        let b = tree_from_fixture(&fixture["trees"]["b"]);

        assert_eq!(
            input_keys(NodeKind::StreamFilter),
            fixture["stream_filter"]["port_order"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            input_keys(NodeKind::StreamGate),
            fixture["stream_gate"]["port_order"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect::<Vec<_>>()
        );
        for index in 0..3 {
            assert_eq!(for_input(NodeKind::StreamFilter, index), Some(A::Tree));
            assert_eq!(for_input(NodeKind::StreamGate, index), Some(A::Tree));
        }

        for case in fixture["stream_filter"]["cases"].as_array().unwrap() {
            let expected = match case["expected_tree"].as_str().unwrap() {
                "a" => a.clone(),
                "b" => b.clone(),
                other => panic!("unknown expected tree {other}"),
            };
            let (graph, filter) = filter_graph(
                case["gate"].as_f64().unwrap(),
                Some(&a),
                Some(&b),
            );
            assert_eq!(evaluate(&graph, filter), Ok(expected), "{}", case["id"]);
        }

        for case in fixture["stream_gate"]["cases"].as_array().unwrap() {
            let expected = match case["expected_tree"].as_str().unwrap() {
                "a" => a.clone(),
                "empty" => Tree::default(),
                other => panic!("unknown expected tree {other}"),
            };
            let (graph, stream_gate) = stream_gate_graph(
                case["gate"].as_f64().unwrap(),
                case["output"].as_f64().unwrap(),
                Some(&a),
            );
            assert_eq!(
                evaluate(&graph, stream_gate),
                Ok(expected),
                "{}",
                case["id"]
            );
        }
    }

    #[test]
    fn missing_required_wires_and_invalid_gate_indices_fail_closed() {
        let fixture = fixture();
        let a = tree_from_fixture(&fixture["trees"]["a"]);
        let b = tree_from_fixture(&fixture["trees"]["b"]);

        // A missing wire is not the same as a connected tree with an empty branch.
        let mut graph = Graph::default();
        let pattern = baked(&mut graph, &number_tree(&[0., 1.]));
        let stream_a = baked(&mut graph, &number_tree(&[1., 2.]));
        let weave = graph.add(NodeKind::SetWeave, [300., 0.]).unwrap();
        graph.connect(pattern, weave, "pattern").unwrap();
        graph.connect(stream_a, weave, "a").unwrap();
        let missing_b = evaluate(&graph, weave).unwrap_err();
        assert!(
            missing_b.contains(
                fixture["weave"]["missing_required_wire"]["error_contains"]
                    .as_str()
                    .unwrap()
            ),
            "{missing_b}"
        );

        let filter_case = &fixture["stream_filter"]["missing_selected_wire"];
        let (graph, filter) = filter_graph(
            filter_case["gate"].as_f64().unwrap(),
            Some(&a),
            None,
        );
        let missing_selected = evaluate(&graph, filter).unwrap_err();
        assert!(
            missing_selected.contains(filter_case["error_contains"].as_str().unwrap()),
            "{missing_selected}"
        );

        let gate_case = &fixture["stream_gate"]["missing_data_wire"];
        let (graph, stream_gate) = stream_gate_graph(
            gate_case["gate"].as_f64().unwrap(),
            gate_case["output"].as_f64().unwrap(),
            None,
        );
        let missing_data = evaluate(&graph, stream_gate).unwrap_err();
        assert!(
            missing_data.contains(gate_case["error_contains"].as_str().unwrap()),
            "{missing_data}"
        );

        let filter_graph = Graph::default();
        let filter_id = filter_graph
            .clone()
            .add(NodeKind::StreamFilter, [0., 0.])
            .unwrap();
        let filter_node = {
            let mut graph = filter_graph;
            // The node is immutable for direct adapter tests; keep the graph alive.
            graph.node(filter_id).unwrap().clone()
        };
        for gate in fixture["stream_filter"]["invalid_gates"]
            .as_array()
            .unwrap()
        {
            let error = run_tree(
                &filter_node,
                &[setting_tree(gate.as_f64().unwrap()), a.clone(), b.clone()],
                &|| false,
            )
            .unwrap_err();
            assert!(error.contains("設定"), "{error}");
        }

        let stream_gate_graph = Graph::default();
        let stream_gate_id = stream_gate_graph
            .clone()
            .add(NodeKind::StreamGate, [0., 0.])
            .unwrap();
        let stream_gate_node = {
            let mut graph = stream_gate_graph;
            graph.node(stream_gate_id).unwrap().clone()
        };
        for index in fixture["stream_gate"]["invalid_indices"]
            .as_array()
            .unwrap()
        {
            let index = index.as_f64().unwrap();
            for (gate, output) in [(index, 2.), (2., index)] {
                let error = run_tree(
                    &stream_gate_node,
                    &[
                        setting_tree(gate),
                        a.clone(),
                        setting_tree(output),
                    ],
                    &|| false,
                )
                .unwrap_err();
                assert!(error.contains("設定"), "{error}");
            }
        }
    }
}
