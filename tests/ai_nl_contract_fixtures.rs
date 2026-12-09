//! Offline hand-authored responses, never evidence of a real LLM run.
use nodes::graph_api;
use nodes::model::{DataType, Graph, Value};
use nodes::multi_port::{PRIMARY_PORT, PortEvaluator, PortProject, PortRef, declared_outputs};
use serde_json::Value as Json;
use std::collections::BTreeMap;

fn fixtures() -> Json {
    serde_json::from_str(include_str!("fixtures/ai-nl-contract/scenarios.json")).unwrap()
}

fn parse(raw: &Json) -> Result<graph_api::Request, String> {
    graph_api::parse_request(&serde_json::to_vec(raw).unwrap())
}

fn close(actual: f64, expected: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() < 1e-8,
        "{actual} != {expected}"
    );
}

fn check_points(values: &[Value], expected: &Json) {
    let expected = expected.as_array().unwrap();
    assert_eq!(values.len(), expected.len());
    for (value, point) in values.iter().zip(expected) {
        let Value::Point(actual) = value else {
            panic!("expected point, got {value:?}");
        };
        for (coordinate, expected) in actual.iter().zip(point.as_array().unwrap()) {
            close(*coordinate, expected.as_f64().unwrap());
        }
    }
}

fn check_vessel(values: &[Value], expected: &Json) {
    let [Value::Mesh(mesh)] = values else {
        panic!("expected one mesh, got {} values", values.len());
    };
    let height = expected["height"].as_f64().unwrap();
    let thickness = expected["thickness"].as_f64().unwrap();
    let segments = expected["segments"].as_u64().unwrap() as usize;
    let layers = expected["layers"].as_u64().unwrap() as usize;
    // Two walls with layers+1 rings, two floor centers, a joined rim.
    assert_eq!(mesh.vertices.len(), 2 * (layers + 1) * segments + 2);
    assert_eq!(mesh.triangles.len(), 4 * (layers + 1) * segments);
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    let mut rim = Vec::new();
    for p in &mesh.vertices {
        assert!(p.iter().all(|v| v.is_finite()));
        min_z = min_z.min(p[2]);
        max_z = max_z.max(p[2]);
        if (p[2] - height).abs() < 1e-8 {
            rim.push(p[0].hypot(p[1]));
        }
    }
    close(min_z, 0.);
    close(max_z, height);
    assert_eq!(rim.len(), 2 * segments);
    rim.sort_by(f64::total_cmp);
    let inner = rim[0];
    let outer = rim[segments];
    assert!(inner > 0.);
    close(outer - inner, thickness);
    close(outer, expected["rim_outer_radius"].as_f64().unwrap());
    for &radius in &rim[..segments] {
        close(radius, inner);
    }
    for &radius in &rim[segments..] {
        close(radius, outer);
    }
    let mut edges = BTreeMap::new();
    for &[a, b, c] in &mesh.triangles {
        assert!(a != b && b != c && c != a);
        assert!(
            [a, b, c]
                .iter()
                .all(|&i| (i as usize) < mesh.vertices.len())
        );
        for (x, y) in [(a, b), (b, c), (c, a)] {
            *edges.entry((x.min(y), x.max(y))).or_insert(0_u32) += 1;
        }
    }
    // A closed wall material boundary, not a claim of solid or print validity.
    assert!(edges.values().all(|&uses| uses == 2));
}

#[test]
fn mock_designs_use_registered_ports_and_evaluate_to_expected_geometry() {
    let fixture = fixtures();
    assert_eq!(fixture["source"], "hand_authored_mock");
    assert!(fixture["real_model"].is_null());
    for case in fixture["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        assert!(!case["prompt"].as_str().unwrap().is_empty());
        let request = parse(&case["request"]).unwrap_or_else(|e| panic!("{id}: {e}"));
        let mut graph = Graph::default();
        let aliases = graph_api::apply(&mut graph, &request).unwrap();
        let project = graph_api::build(&request).unwrap();
        assert_eq!(project.graph, graph);
        let catalog = graph_api::catalog();
        for node in &graph.nodes {
            assert!(catalog.nodes.iter().any(|info| info.kind == node.kind));
        }
        let ports = PortProject::from_legacy(project).unwrap();
        for wire in &ports.wires {
            let source = graph.node(wire.from.node).unwrap();
            let target = graph.node(wire.to).unwrap();
            assert_eq!(wire.from.port, PRIMARY_PORT);
            let output = declared_outputs(source.kind)
                .into_iter()
                .find(|p| p.id == wire.from.port)
                .unwrap();
            let input = target
                .kind
                .spec()
                .inputs
                .iter()
                .find(|p| p.key == wire.input)
                .unwrap();
            assert!(input.kind.accepts(output.kind), "{id}: {wire:?}");
        }
        let evaluation = graph_api::evaluate(&graph, &|| false).unwrap();
        assert!(!evaluation.cancelled, "{id}");
        for node in &graph.nodes {
            let tree = evaluation.outputs[&node.id]
                .as_ref()
                .unwrap_or_else(|e| panic!("{id}: node {}: {e}", node.id));
            let declared = node.kind.spec().output;
            for value in tree.branches.values().flatten() {
                assert!(declared.accepts(value.kind()), "{id}: node {}", node.id);
            }
        }
        let sink = aliases[case["sink"].as_str().unwrap()];
        let values: Vec<_> = evaluation.outputs[&sink]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .cloned()
            .collect();
        let expected = &case["expected"];
        if let Some(points) = expected.get("points") {
            check_points(&values, points);
        } else {
            check_vessel(&values, expected);
        }
    }
}

#[test]
fn upstream_parameter_changes_re_evaluate_all_three_designs() {
    let fixture = fixtures();
    for case in fixture["cases"].as_array().unwrap() {
        let mut graph = Graph::default();
        let aliases = graph_api::apply(&mut graph, &parse(&case["request"]).unwrap()).unwrap();
        let revision = &case["revision"];
        let control = aliases[revision["control"].as_str().unwrap()];
        let sink = aliases[case["sink"].as_str().unwrap()];
        let edit = serde_json::json!({
            "api_version": 1,
            "edits": [{
                "op": "set",
                "node": control.to_string(),
                "input": "value",
                "value": revision["value"]
            }]
        });
        graph_api::apply(&mut graph, &parse(&edit).unwrap()).unwrap();
        let evaluation = graph_api::evaluate(&graph, &|| false).unwrap();
        assert!(!evaluation.cancelled);
        assert!(evaluation.outputs.values().all(Result::is_ok));
        let values: Vec<_> = evaluation.outputs[&sink]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .cloned()
            .collect();
        let expected = &revision["expected"];
        if let Some(points) = expected.get("points") {
            check_points(&values, points);
        } else {
            check_vessel(&values, expected);
        }
    }
}

#[test]
fn explicit_named_port_fixture_uses_existing_port_project_not_v1_connect() {
    let fixture = fixtures();
    let case = &fixture["named_port"];
    let request = parse(&case["request"]).unwrap();
    let mut graph = Graph::default();
    let aliases = graph_api::apply(&mut graph, &request).unwrap();
    let p = aliases[case["source"].as_str().unwrap()];
    let sum = aliases[case["target"].as_str().unwrap()];
    let input = case["input"].as_str().unwrap();
    let x = PortRef {
        node: p,
        port: case["port_id"].as_u64().unwrap() as u32,
    };
    let declared = declared_outputs(graph.node(p).unwrap().kind);
    let port = declared.iter().find(|port| port.id == x.port).unwrap();
    assert_eq!((port.label, port.kind), ("X", DataType::Number));
    let mut doc = PortProject::from_legacy(graph_api::build(&request).unwrap()).unwrap();
    let before = doc.clone();
    assert!(doc.connect(PortRef::primary(p), sum, input).is_err());
    assert_eq!(doc, before);
    let unknown = PortRef { node: p, port: 99 };
    assert!(doc.connect(unknown, sum, input).is_err());
    assert_eq!(doc, before);
    assert!(doc.connect(x, sum, "missing").is_err());
    assert_eq!(doc, before);
    doc.connect(x, sum, input).unwrap();
    let target = PortRef::primary(sum);
    let evaluation = PortEvaluator::default()
        .evaluate_safe(&doc, &[x, target], &|| false)
        .unwrap();
    assert!(!evaluation.cancelled);
    let expected = case["expected"].as_f64().unwrap();
    for (endpoint, expected) in [(x, 7.), (target, expected)] {
        let tree = evaluation.outputs[&endpoint].as_ref().unwrap();
        assert_eq!(tree.item_count(), 1);
        let value = tree.branches.values().flatten().next().unwrap();
        close(value.number().unwrap(), expected);
    }
}

#[test]
fn bad_mock_responses_fail_at_the_documented_stage() {
    let fixture = fixtures();
    for case in fixture["rejections"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let request = parse(&case["request"]);
        match case["stage"].as_str().unwrap() {
            "parse" => assert!(request.is_err(), "{id}"),
            "build" => {
                let request = request.unwrap();
                let mut graph = Graph::default();
                let before = graph.clone();
                assert!(graph_api::apply(&mut graph, &request).is_err(), "{id}");
                assert_eq!(graph, before, "{id}: partial mutation");
                assert!(graph_api::build(&request).is_err(), "{id}");
            }
            "evaluate" => {
                let project = graph_api::build(&request.unwrap()).unwrap();
                let evaluation = graph_api::evaluate(&project.graph, &|| false).unwrap();
                assert!(!evaluation.cancelled, "{id}");
                assert!(evaluation.outputs.values().any(Result::is_err), "{id}");
            }
            stage => panic!("unexpected stage {stage} for {id}"),
        }
    }
}
