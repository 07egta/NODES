use nodes::ai_plan::{self, PlanError, PlanPolicy, PlanProvider, PreparedPlan};
use nodes::graph_api;
use nodes::model::{Graph, NodeKind, Value};
use nodes::persistence::Project;
use serde_json::{Value as Json, json};

const ADD: &[u8] = include_bytes!("../examples/interop/ai-add.json");
const VASE: &[u8] = include_bytes!("../examples/interop/ai-vase.json");

struct Mock {
    response: Vec<u8>,
    captured: Option<Json>,
}

impl PlanProvider for Mock {
    fn generate(&mut self, context_json: &str) -> Result<Vec<u8>, String> {
        self.captured = Some(serde_json::from_str(context_json).map_err(|e| e.to_string())?);
        Ok(self.response.clone())
    }
}

fn prepare(project: &Project, edits: Json) -> Result<PreparedPlan, PlanError> {
    ai_plan::prepare(
        project,
        &serde_json::to_vec(&json!({"api_version":1,"edits":edits})).unwrap(),
        PlanPolicy::default(),
    )
}

fn error(result: Result<PreparedPlan, PlanError>) -> PlanError {
    match result {
        Ok(_) => panic!("invalid plan accepted"),
        Err(e) => e,
    }
}

fn add_project() -> Project {
    graph_api::build(&graph_api::parse_request(ADD).unwrap()).unwrap()
}

#[test]
fn mock_natural_language_builds_vase_without_mutating_until_approved() {
    let mut project = Project::new("非公開の作品名", Graph::default());
    let before = project.clone();
    let mut mock = Mock {
        response: VASE.to_vec(),
        captured: None,
    };
    let plan = ai_plan::propose(
        &project,
        "半径32、高さ104のねじれた花器を作成",
        &mut mock,
        PlanPolicy::default(),
    )
    .unwrap();
    assert_eq!(project, before);
    let ctx = mock.captured.as_ref().unwrap();
    assert_eq!(ctx["instruction"], "半径32、高さ104のねじれた花器を作成");
    assert_eq!(ctx["policy"]["allow_destructive"], false);
    assert!(
        ctx["catalog"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["kind"] == "vase")
    );
    assert!(!ctx.to_string().contains("非公開の作品名"));
    assert!(plan.diff().changed);
    assert!(!plan.diff().evaluation_performed);
    let vase = plan.aliases()["vase"];
    let output = plan.aliases()["output"];
    let twist = plan.aliases()["twist"];
    assert_eq!(
        plan.candidate().graph.node(vase).unwrap().params["radius"],
        32.0
    );
    assert_eq!(
        plan.candidate().graph.node(output).unwrap().inputs["geometry"],
        twist
    );
    plan.commit(&mut project).unwrap();
    assert_eq!(project.graph.nodes.len(), 3);
    let evaluated = graph_api::evaluate(&project.graph, &|| false).unwrap();
    let tree = evaluated.outputs[&output].as_ref().unwrap();
    assert!(tree.branches.values().any(|branch| !branch.is_empty()));
}

#[test]
fn partial_edit_retains_ids_and_unrelated_state() {
    let mut project = add_project();
    project.name = "保持する名前".into();
    project.pan = [15., 27.];
    let before = project.clone();
    let mut mock = Mock {
        response:
            br#"{"api_version":1,"edits":[{"op":"set","node":"0","input":"value","value":10}]}"#
                .to_vec(),
        captured: None,
    };
    let plan = ai_plan::propose(
        &project,
        "最初の値だけを10に変更",
        &mut mock,
        PlanPolicy::default(),
    )
    .unwrap();
    let ctx = mock.captured.unwrap();
    assert_eq!(ctx["nodes"][0]["id"], "0");
    assert_eq!(ctx["nodes"][2]["inputs"]["a"], "0");
    assert!(plan.aliases().is_empty());
    assert!(plan.diff().affected_after.contains(&2));
    plan.commit(&mut project).unwrap();
    assert_eq!(project.name, before.name);
    assert_eq!(project.pan, before.pan);
    assert_eq!(project.graph.next_id, before.graph.next_id);
    assert_eq!(project.graph.node(1), before.graph.node(1));
    assert_eq!(project.graph.node(2), before.graph.node(2));
    let evaluation = graph_api::evaluate(&project.graph, &|| false).unwrap();
    assert_eq!(
        evaluation.outputs[&2]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next(),
        Some(&Value::Number(15.0))
    );
}

#[test]
fn stale_and_signed_zero_plans_are_rejected_atomically() {
    let mut project = add_project();
    let p = prepare(
        &project,
        json!([{"op":"set","node":"0","input":"value","value":9}]),
    )
    .unwrap();
    project.pan[0] += 1.0;
    let changed = project.clone();
    assert_eq!(p.commit(&mut project).unwrap_err().code, "stale");
    assert_eq!(project, changed);

    project
        .graph
        .node_mut(0)
        .unwrap()
        .params
        .insert("value".into(), 0.0);
    let p = prepare(&project, json!([])).unwrap();
    project
        .graph
        .node_mut(0)
        .unwrap()
        .params
        .insert("value".into(), -0.0);
    assert_eq!(p.commit(&mut project).unwrap_err().code, "stale");
    assert_eq!(
        project.graph.node(0).unwrap().params["value"].to_bits(),
        (-0.0f64).to_bits()
    );
}

#[test]
fn unknown_kind_and_input_have_advisory_suggestions() {
    let project = add_project();
    let e = error(prepare(
        &project,
        json!([{"op":"add","alias":"v","kind":"vasee","position":[0,0]}]),
    ));
    assert_eq!(e.code, "unknown_kind");
    assert_eq!(e.edit_index, Some(0));
    assert!(e.suggestions.contains(&"vase".to_string()));
    let e = error(prepare(
        &project,
        json!([{"op":"set","node":"0","input":"valeu","value":2}]),
    ));
    assert_eq!(e.code, "unknown_input");
    assert!(e.suggestions.contains(&"value".to_string()));
    assert_eq!(project, add_project());
}

#[test]
fn dangerous_or_malformed_responses_fail_closed() {
    let project = add_project();
    for raw in [
        r#"{"api_version":2,"edits":[]}"#,
        r#"{"api_version":1,"edits":[],"allow_destructive":true}"#,
        r#"{"api_version":1,"edits":[],"edits":[]}"#,
        r#"{"api_version":1,"edits":[{"op":"execute","code":"anything"}]}"#,
        r#"{"api_version":1,"edits":[{"op":"add","alias":"s","kind":"script","position":[0,0]}]}"#,
        r#"{"api_version":1,"edits":[{"op":"add","alias":"s","kind":"exact_step_export","position":[0,0]}]}"#,
        "not JSON",
    ] {
        assert!(ai_plan::prepare(&project, raw.as_bytes(), PlanPolicy::default()).is_err());
    }
    let oversized = vec![b' '; ai_plan::MAX_PLAN_BYTES + 1];
    assert_eq!(
        error(ai_plan::prepare(
            &project,
            &oversized,
            PlanPolicy::default()
        ))
        .code,
        "limit"
    );
    let edits = vec![json!({"op":"move","node":"0","position":[0,0]}); ai_plan::MAX_PLAN_EDITS + 1];
    assert_eq!(error(prepare(&project, json!(edits))).code, "limit");
}

#[test]
fn invalid_references_types_parameters_and_cycles_do_not_change_project() {
    let project = add_project();
    let before = project.clone();
    let bad = [
        (
            json!([{"op":"set","node":"missing","input":"value","value":1}]),
            "unknown_node",
        ),
        (
            json!([{"op":"set","node":"0","input":"value","value":1e100}]),
            "parameter",
        ),
        (
            json!([{"op":"set","node":"2","input":"a","value":2}]),
            "wired_parameter",
        ),
        (
            json!([{"op":"add","alias":"p","kind":"point","position":[0,0]},
                {"op":"connect","from":"p","to":"0","input":"value"}]),
            "connection_type",
        ),
        (
            json!([{"op":"add","alias":"n","kind":"add","position":[0,0]},
                {"op":"connect","from":"n","to":"n","input":"a"}]),
            "invalid_graph",
        ),
        (
            json!([{"op":"add","alias":"a","kind":"number","position":[0,0]},
                {"op":"add","alias":"a","kind":"number","position":[10,10]}]),
            "duplicate_alias",
        ),
    ];
    for (edits, code) in bad {
        assert_eq!(error(prepare(&project, edits)).code, code);
        assert_eq!(project, before);
    }
}

#[test]
fn destructive_changes_require_host_policy_and_explicit_commit() {
    let mut project = add_project();
    let before = project.clone();
    let changes = json!([{"op":"connect","from":"1","to":"2","input":"a"}]);
    assert_eq!(error(prepare(&project, changes.clone())).code, "policy");
    assert_eq!(
        error(prepare(&project, json!([{"op":"remove","node":"0"}]))).code,
        "policy"
    );
    let bytes = serde_json::to_vec(&json!({"api_version":1,"edits":changes})).unwrap();
    let plan = ai_plan::prepare(
        &project,
        &bytes,
        PlanPolicy {
            allow_destructive: true,
            ..PlanPolicy::default()
        },
    )
    .unwrap();
    assert_eq!(project, before);
    assert!(plan.diff().changed);
    plan.commit(&mut project).unwrap();
    assert_eq!(project.graph.node(2).unwrap().inputs["a"], 1);
    assert_eq!(project.graph.node(0), before.graph.node(0));
}

#[test]
fn unsafe_base_and_bad_prompt_do_not_reach_provider() {
    let mut graph = Graph::default();
    graph.add(NodeKind::Script, [0., 0.]).unwrap();
    let project = Project::new("script", graph);
    let mut mock = Mock {
        response: ADD.to_vec(),
        captured: None,
    };
    assert_eq!(
        error(ai_plan::propose(
            &project,
            "test",
            &mut mock,
            PlanPolicy::default()
        ))
        .code,
        "unsafe_project"
    );
    assert!(mock.captured.is_none());
    let project = add_project();
    assert_eq!(
        error(ai_plan::propose(
            &project,
            " ",
            &mut mock,
            PlanPolicy::default()
        ))
        .code,
        "prompt"
    );
    assert!(mock.captured.is_none());
}

#[test]
fn provider_failure_does_not_echo_credentials_or_mutate() {
    struct Failing;
    impl PlanProvider for Failing {
        fn generate(&mut self, _: &str) -> Result<Vec<u8>, String> {
            Err("secret-token".into())
        }
    }
    let project = add_project();
    let e = error(ai_plan::propose(
        &project,
        "modify",
        &mut Failing,
        PlanPolicy::default(),
    ));
    assert_eq!(e.code, "provider");
    assert!(!e.to_string().contains("secret-token"));
    assert_eq!(project, add_project());
}

#[test]
fn host_selection_protects_unrelated_nodes_and_removal_side_effects() {
    let project = add_project();
    let policy = PlanPolicy {
        allow_destructive: true,
        editable_existing_ids: Some([0].into_iter().collect()),
    };
    let bytes = |edits: Json| serde_json::to_vec(&json!({"api_version":1,"edits":edits})).unwrap();
    for edits in [
        json!([{"op":"set","node":"1","input":"value","value":8}]),
        json!([{"op":"remove","node":"0"}]),
        json!([{"op":"connect","from":"1","to":"2","input":"a"}]),
    ] {
        let e = error(ai_plan::prepare(&project, &bytes(edits), policy.clone()));
        assert_eq!(e.code, "scope");
    }
    let mut mock = Mock {
        response: bytes(json!([
            {"op":"set","node":"0","input":"value","value":8},
            {"op":"add","alias":"next","kind":"add","position":[0,0]},
            {"op":"connect","from":"1","to":"next","input":"a"}
        ])),
        captured: None,
    };
    let plan = ai_plan::propose(&project, "選択した値を変更", &mut mock, policy).unwrap();
    assert_eq!(
        mock.captured.unwrap()["policy"]["editable_existing_ids"],
        json!(["0"])
    );
    assert_eq!(plan.request().edits.len(), 3);
    assert_eq!(plan.candidate().graph.node(0).unwrap().params["value"], 8.0);
    assert_eq!(plan.candidate().graph.node(1), project.graph.node(1));
    assert_eq!(plan.candidate().graph.node(2), project.graph.node(2));
    assert_eq!(
        plan.candidate()
            .graph
            .node(plan.aliases()["next"])
            .unwrap()
            .inputs["a"],
        1
    );
}
