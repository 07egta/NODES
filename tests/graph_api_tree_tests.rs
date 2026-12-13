use nodes::{
    data_tree::{MATCH_PARAM, PORT_PREFIX},
    graph_api::{self, Edit, Request},
    model::{Graph, NodeKind as K, Value},
    persistence::{self, Project},
};

#[test]
fn structured_api_configures_cross_matching_and_input_grafting() {
    let request = graph_api::parse_request(
        br#"{"api_version":1,"edits":[
      {"op":"add","alias":"left","kind":"series","position":[0,0]},
      {"op":"set","node":"left","input":"start","value":1},
      {"op":"set","node":"left","input":"step","value":1},
      {"op":"set","node":"left","input":"count","value":2},
      {"op":"add","alias":"right","kind":"series","position":[0,100]},
      {"op":"set","node":"right","input":"start","value":10},
      {"op":"set","node":"right","input":"step","value":10},
      {"op":"set","node":"right","input":"count","value":3},
      {"op":"add","alias":"sum","kind":"add","position":[200,0]},
      {"op":"connect","from":"left","to":"sum","input":"a"},
      {"op":"connect","from":"right","to":"sum","input":"b"},
      {"op":"set","node":"sum","input":"__data_matching","value":2},
      {"op":"set","node":"sum","input":"__tree_port:a","value":2}
    ]}"#,
    )
    .unwrap();
    let project = graph_api::build(&request).unwrap();
    let evaluation = graph_api::evaluate(&project.graph, &|| false).unwrap();
    let expected = [
        (
            vec![0, 0],
            vec![Value::Number(11.), Value::Number(21.), Value::Number(31.)],
        ),
        (
            vec![0, 1],
            vec![Value::Number(12.), Value::Number(22.), Value::Number(32.)],
        ),
    ]
    .into();
    assert_eq!(evaluation.outputs[&2].as_ref().unwrap().branches, expected);
    let reloaded = persistence::decode_project(&serde_json::to_vec(&project).unwrap()).unwrap();
    graph_api::validate_safe(&reloaded.graph).unwrap();
    assert_eq!(reloaded, project);
}

#[test]
fn invalid_reserved_tree_settings_are_rejected_atomically() {
    let mut graph = Graph::default();
    let id = graph.add(K::Add, [0.; 2]).unwrap();
    let before = graph.clone();
    for (key, value) in [
        (MATCH_PARAM, 3.),
        (MATCH_PARAM, 0.5),
        (MATCH_PARAM, f64::NAN),
        ("__tree_port:a", 6.),
        ("__wire:a", 3.),
        ("__wire:missing", 1.),
        ("__tree_port:a", f64::INFINITY),
        ("__tree_port:missing", 1.),
    ] {
        let request = Request {
            api_version: 1,
            edits: vec![Edit::Set {
                node: id.to_string(),
                input: key.into(),
                value,
            }],
        };
        assert!(
            graph_api::apply(&mut graph, &request).is_err(),
            "{key}={value}"
        );
        assert_eq!(graph, before);
    }
    let list = graph.add(K::Summation, [0.; 2]).unwrap();
    let before = graph.clone();
    let request = Request {
        api_version: 1,
        edits: vec![Edit::Set {
            node: list.to_string(),
            input: MATCH_PARAM.into(),
            value: 2.,
        }],
    };
    assert!(graph_api::apply(&mut graph, &request).is_err());
    assert_eq!(graph, before);
}

#[test]
fn legacy_port_transforms_migrate_and_conflicts_remain_explicit() {
    let mut graph = Graph::default();
    let id = graph.add(K::ClosestPoint, [0.; 2]).unwrap();
    let alias = format!("{PORT_PREFIX}points");
    let canonical = format!("{PORT_PREFIX}candidates");
    graph.node_mut(id).unwrap().params.insert(alias.clone(), 2.);
    let project = Project::new("old port transform", graph.clone());
    let decoded = persistence::decode_project(&serde_json::to_vec(&project).unwrap()).unwrap();
    assert_eq!(
        decoded.graph.node(id).unwrap().params.get(&canonical),
        Some(&2.)
    );
    assert!(!decoded.graph.node(id).unwrap().params.contains_key(&alias));
    graph.node_mut(id).unwrap().params.insert(canonical, 1.);
    let conflicting = Project::new("conflicting transforms", graph);
    assert!(
        persistence::decode_project(&serde_json::to_vec(&conflicting).unwrap())
            .unwrap_err()
            .contains("競合")
    );
}

// Bake tree topology regressions (PR 465)
mod bake_tree_topology_regressions {
    use nodes::data_tree::MAX_DEPTH;
    use nodes::engine::Evaluator;
    use nodes::model::{Graph, MAX_ITEMS, NodeId, NodeKind, Tree, Value};
    use nodes::persistence::{Project, decode_project};

    fn live_graph() -> (Graph, NodeId, NodeId, NodeId) {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 5.);
        let target = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let flatten = graph.add(NodeKind::Flatten, [0.; 2]).unwrap();
        graph.connect(source, target, "a").unwrap();
        graph.connect(target, flatten, "geometry").unwrap();
        (graph, source, target, flatten)
    }

    #[test]
    fn oversized_empty_paths_cannot_cut_the_live_wire_or_poison_the_saved_graph() {
        let (mut graph, _, target, flatten) = live_graph();
        let before = graph.clone();
        let malformed = Tree {
            branches: (0..=MAX_ITEMS as u32).map(|i| (vec![i], vec![])).collect(),
        };
        let refused = graph.bake_node(target, &malformed);
        let evaluated = Evaluator::default().evaluate(&graph, &|| false);
        let bytes = serde_json::to_vec(&Project::new("branch cap", graph.clone())).unwrap();
        let loaded = decode_project(&bytes);
        assert!(
            refused.is_err(),
            "unexpected bake={refused:?}; graph reload error={:?}; evaluator={:?}",
            loaded.as_ref().err(),
            evaluated.outputs[&target],
        );
        assert_eq!(graph, before);
        assert!(loaded.is_ok());
        assert_eq!(
            evaluated.outputs[&flatten],
            Ok(Tree::single(Value::Number(15.)))
        );
    }

    #[test]
    fn invalid_tree_paths_are_refused_before_any_changes_to_the_native_graph() {
        let (graph, _, target, flatten) = live_graph();
        let paths = [vec![], vec![i32::MAX as u32 + 1], vec![0; MAX_DEPTH + 1]];
        let mut unexpected = Vec::new();
        for path in paths {
            let mut candidate = graph.clone();
            let malformed = Tree {
                branches: [(path.clone(), vec![Value::Number(3.)])].into(),
            };
            if let Err(error) = candidate.bake_node(target, &malformed) {
                assert!(error.contains("パス"), "{error}");
                assert_eq!(candidate, graph);
            } else {
                let evaluated = Evaluator::default().evaluate(&candidate, &|| false);
                unexpected.push((path, evaluated.outputs[&flatten].clone()));
            }
        }
        assert!(
            unexpected.is_empty(),
            "invalid freezes reached graph: {unexpected:?}"
        );
    }

    #[test]
    fn valid_deep_frozen_tree_round_trips_with_empty_branch_and_saved_wires() {
        let (mut graph, source, target, _) = live_graph();
        let path = vec![i32::MAX as u32; MAX_DEPTH];
        let tree = Tree {
            branches: [(vec![2], vec![Value::Number(-0.)]), (path, vec![])].into(),
        };
        graph.bake_node(target, &tree).unwrap();
        let bytes = serde_json::to_vec(&Project::new("valid deep bake", graph)).unwrap();
        let mut reopened = decode_project(&bytes).unwrap().graph;
        let eval = Evaluator::default().evaluate(&reopened, &|| false);
        assert_eq!(eval.outputs[&target], Ok(tree));
        assert!(
            eval.outputs[&target].as_ref().unwrap().branches[&vec![2]][0]
                .number()
                .unwrap()
                .is_sign_negative()
        );
        reopened.unbake_node(target).unwrap();
        assert_eq!(
            reopened.node(target).unwrap().inputs.get("a"),
            Some(&source)
        );
    }
}

mod quaternion_coordinates {
    use super::*;
    use nodes::node_access::{self, InputAccess};

    #[test]
    fn quaternion_graph_rotates_a_point_and_preserves_ports_after_reopen() {
        let request =
            graph_api::parse_request(include_bytes!("../examples/interop/quaternion-slerp.json"))
                .unwrap();
        let mut graph = Graph::default();
        let aliases = graph_api::apply(&mut graph, &request).unwrap();
        let project = Project::new("四元数で点を回転", graph);
        let encoded = serde_json::to_vec(&project).unwrap();
        let reopened = persistence::decode_project(&encoded).unwrap();
        let evaluation = graph_api::evaluate(&reopened.graph, &|| false).unwrap();
        assert!(!evaluation.cancelled);
        assert!(evaluation.outputs.values().all(Result::is_ok));
        for (alias, expected) in [
            ("rotated", [5. * 2.0_f64.sqrt(), 5. * 2.0_f64.sqrt(), 0.]),
            ("angles", [45., 0., 0.]),
        ] {
            let tree = evaluation.outputs[&aliases[alias]].as_ref().unwrap();
            let values: Vec<_> = tree.branches.values().flatten().collect();
            let [Value::Point(actual)] = values.as_slice() else {
                panic!("unexpected graph output: {values:?}");
            };
            for (got, want) in actual.iter().zip(expected) {
                assert!((got - want).abs() < 1e-10);
            }
        }
    }

    #[test]
    fn quaternion_ports_have_exact_branch_cardinality_and_stable_ids() {
        let kind = K::QuaternionSlerp;
        assert_eq!(node_access::for_input(kind, 0), Some(InputAccess::List));
        assert_eq!(node_access::for_input(kind, 1), Some(InputAccess::List));
        assert_eq!(
            node_access::for_input(kind, 2),
            Some(InputAccess::SingleItem)
        );
        assert!(!node_access::supports_item_matching(kind));
        assert_eq!(
            serde_json::to_string(&kind).unwrap(),
            "\"quaternion_slerp\""
        );
        assert!(
            graph_api::catalog()
                .nodes
                .iter()
                .any(|node| node.kind == kind)
        );
    }
}
