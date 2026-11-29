//! Registry-driven graph/runtime audit. Every new picker entry is visited automatically.
//! Generic fixtures exercise dispatch and input contracts, not geometric correctness.
//! Run with --nocapture for the JSON-lines inventory and outcome report.
use nodes::cluster;
use nodes::data_tree::{self, MATCH_PARAM};
use nodes::engine::Evaluator;
use nodes::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};
use nodes::node_access::{self, InputAccess};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

const CASE_LIMIT: Duration = Duration::from_secs(20);

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn evaluate(evaluator: &mut Evaluator, graph: &Graph, id: NodeId) -> Result<Tree, String> {
    let start = Instant::now();
    let mut result = evaluator.evaluate(graph, &|| start.elapsed() >= CASE_LIMIT);
    assert!(!result.cancelled, "evaluation timed out for node {id}");
    assert_eq!(result.outputs.len(), graph.nodes.len(), "missing outputs");
    result.outputs.remove(&id).expect("target output missing")
}

fn check_result(kind: NodeKind, result: &Result<Tree, String>) -> Json {
    match result {
        Ok(tree) => {
            data_tree::validate_topology(tree).expect("invalid output topology");
            let mut types = BTreeMap::new();
            let mut samples = Vec::new();
            for value in tree.branches.values().flatten() {
                assert!(
                    kind.spec().output.accepts(value.kind()),
                    "{kind:?}: declared {:?}, returned {:?}",
                    kind.spec().output,
                    value.kind()
                );
                *types.entry(value.kind().label()).or_insert(0usize) += 1;
                match value {
                    Value::Number(n) => {
                        assert!(n.is_finite(), "{kind:?}: nonfinite number");
                        if samples.len() < 6 {
                            samples.push(json!(n));
                        }
                    }
                    Value::Point(p) => {
                        assert!(p.iter().all(|n| n.is_finite()), "{kind:?}: invalid point");
                        if samples.len() < 6 {
                            samples.push(json!(p));
                        }
                    }
                    _ => {}
                }
            }
            json!({
                "status": if tree.item_count() == 0 { "EMPTY" } else { "OK" },
                "branches": tree.branches.len(),
                "items": tree.item_count(),
                "types": types,
                "sample": samples,
                "paths": tree.branches.iter().take(8).map(|(p, v)| (p, v.len())).collect::<Vec<_>>()
            })
        }
        Err(error) => {
            assert!(!error.trim().is_empty(), "{kind:?}: empty error");
            json!({"status": "ERROR", "message": error})
        }
    }
}

fn exercise(graph: &mut Graph, id: NodeId, evaluator: &mut Evaluator) -> Json {
    graph.validate().unwrap();
    let kind = graph.node(id).unwrap().kind;
    let cold = evaluate(evaluator, graph, id);
    let summary = check_result(kind, &cold);
    let warm = evaluate(evaluator, graph, id);
    assert_eq!(warm, cold, "{kind:?}: cached result changed");
    graph.node_mut(id).unwrap().off = true;
    assert_eq!(
        evaluate(evaluator, graph, id),
        Ok(Tree::default()),
        "{kind:?}: disabled node must not emit stale data"
    );
    graph.node_mut(id).unwrap().off = false;
    assert_eq!(
        evaluate(evaluator, graph, id),
        cold,
        "{kind:?}: recomputation differs from original result"
    );
    summary
}

fn fixture_source(graph: &mut Graph, kind: DataType) -> NodeId {
    add(
        graph,
        match kind {
            DataType::Number | DataType::Any => NodeKind::Number,
            DataType::Point => NodeKind::Point,
            DataType::Curve => NodeKind::Circle,
            DataType::Mesh | DataType::Geometry | DataType::DisplayGeometry => NodeKind::Box,
            DataType::Surface => NodeKind::PlaneSurface,
            DataType::Solid => NodeKind::BrepBox,
            DataType::Brep => NodeKind::ExactBox,
            DataType::Cage => NodeKind::SubdBoxCage,
            DataType::Gcode => NodeKind::GcodePrinter,
        },
    )
}

fn connect_fixtures(graph: &mut Graph, target: NodeId, kind: NodeKind) {
    for (index, spec) in kind.spec().inputs.iter().enumerate() {
        let source = if let Some(default) = spec.default {
            // Number sliders have a narrower range than some settings. A script
            // literal permits those settings to be tested through a real wire.
            if default.abs() > 1e6 {
                let id = add(graph, NodeKind::Script);
                graph.node_mut(id).unwrap().script = format!("{default:.17}");
                id
            } else {
                let id = add(graph, NodeKind::Number);
                set(graph, id, "value", default);
                id
            }
        } else if spec.kind == DataType::Number
            && node_access::for_input(kind, index) == Some(InputAccess::List)
        {
            let id = add(graph, NodeKind::Series);
            set(graph, id, "count", 3.);
            set(graph, id, "step", 1.);
            id
        } else {
            let id = fixture_source(graph, spec.kind);
            if spec.kind == DataType::Point {
                set(graph, id, "x", index as f64 * 10.);
                set(graph, id, "y", (index % 2) as f64 * 10.);
            }
            id
        };
        graph.connect(source, target, spec.key).unwrap();
    }
    if kind == NodeKind::Script {
        graph.node_mut(target).unwrap().script = "a + b".into();
    }
}

fn check_upstream_errors(graph: &Graph, id: NodeId, evaluator: &mut Evaluator) -> usize {
    let start = Instant::now();
    let evaluated = evaluator.evaluate(graph, &|| start.elapsed() >= CASE_LIMIT);
    assert!(!evaluated.cancelled);
    let original = graph.node(id).unwrap();
    let mut node = original.clone();
    let mut inputs = BTreeMap::new();
    for (index, spec) in original.kind.spec().inputs.iter().enumerate() {
        let source = original.inputs[spec.key];
        let tree = evaluated.outputs[&source]
            .as_ref()
            .unwrap_or_else(|error| panic!("fixture for {:?}/{}: {error}", original.kind, spec.key));
        // Unique synthetic sources isolate each port even if the graph shares a wire.
        let virtual_id = u64::MAX - index as u64;
        node.inputs.insert(spec.key.into(), virtual_id);
        inputs.insert(virtual_id, Ok(tree.clone()));
    }
    let mut count = 0;
    for (key, source) in &node.inputs {
        let mut broken = inputs.clone();
        broken.insert(*source, Err("omega03 upstream sentinel".into()));
        let result = cluster::evaluate_any(graph, &node, &broken, &|| false);
        let error = result.expect_err("upstream failure was swallowed");
        assert!(
            error.contains("入力元にエラー"),
            "{:?}/{key}: unexpected upstream diagnostic: {error}",
            node.kind
        );
        count += 1;
    }
    count
}

#[test]
fn every_registered_node_is_exercised_and_reported() {
    let mut failures = Vec::new();
    let mut visited = 0;
    let mut connected_ok = 0;
    let mut connected_empty = 0;
    let mut connected_error = 0;
    let mut error_ports = 0;
    for &kind in NodeKind::all() {
        visited += 1;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut graph = Graph::default();
            let id = add(&mut graph, kind);
            let mut evaluator = Evaluator::default();
            let default = exercise(&mut graph, id, &mut evaluator);
            connect_fixtures(&mut graph, id, kind);
            let connected = exercise(&mut graph, id, &mut evaluator);
            let ports = check_upstream_errors(&graph, id, &mut evaluator);
            let spec = kind.spec();
            let metadata: Vec<_> = spec
                .inputs
                .iter()
                .enumerate()
                .map(|(index, input)| {
                    json!({
                        "key": input.key,
                        "label": input.label,
                        "type": input.kind,
                        "default": input.default,
                        "access": node_access::for_input(kind, index).unwrap().label(),
                        "source": graph.node(graph.node(id).unwrap().inputs[input.key]).unwrap().kind
                    })
                })
                .collect();
            println!(
                "{}",
                json!({
                    "node": kind,
                    "label": spec.label,
                    "category": spec.category,
                    "inputs": metadata,
                    "output": spec.output,
                    "default_case": default,
                    "connected_case": connected,
                    "upstream_error_ports": ports
                })
            );
            (connected, ports)
        }));
        match result {
            Ok((connected, ports)) => {
                error_ports += ports;
                match connected["status"].as_str().unwrap() {
                    "OK" => connected_ok += 1,
                    "EMPTY" => connected_empty += 1,
                    _ => connected_error += 1,
                }
            }
            Err(_) => failures.push(kind),
        }
    }
    println!(
        "{}",
        json!({
            "registry_entries": visited,
            "connected_nonempty": connected_ok,
            "connected_empty": connected_empty,
            "connected_error": connected_error,
            "upstream_error_ports": error_ports,
            "failed_invariants": failures
        })
    );
    assert_eq!(visited, NodeKind::all().len());
    assert!(failures.is_empty(), "registry audit failures: {failures:?}");
}

fn numbers(tree: &Tree) -> Vec<f64> {
    tree.branches
        .values()
        .flatten()
        .map(|value| value.number().unwrap())
        .collect()
}

#[test]
fn list_matching_rewire_delete_and_recompute_have_independent_expected_results() {
    let mut graph = Graph::default();
    let a = add(&mut graph, NodeKind::Series);
    let b = add(&mut graph, NodeKind::Series);
    let sum = add(&mut graph, NodeKind::Add);
    for (id, start, step, count) in [(a, 1., 1., 3.), (b, 10., 10., 2.)] {
        set(&mut graph, id, "start", start);
        set(&mut graph, id, "step", step);
        set(&mut graph, id, "count", count);
    }
    graph.connect(a, sum, "a").unwrap();
    graph.connect(b, sum, "b").unwrap();
    let mut evaluator = Evaluator::default();
    for (mode, expected) in [
        (0., vec![11., 22., 23.]),
        (1., vec![11., 22.]),
        (2., vec![11., 21., 12., 22., 13., 23.]),
    ] {
        set(&mut graph, sum, MATCH_PARAM, mode);
        let result = evaluate(&mut evaluator, &graph, sum).unwrap();
        assert_eq!(numbers(&result), expected);
        assert_eq!(evaluate(&mut Evaluator::default(), &graph, sum), Ok(result));
    }
    let before = graph.clone();
    assert!(graph.connect(sum, a, "start").is_err());
    assert_eq!(graph, before, "failed cyclic edit must be atomic");
    set(&mut graph, sum, MATCH_PARAM, 0.);
    set(&mut graph, b, "count", 0.);
    assert!(numbers(&evaluate(&mut evaluator, &graph, sum).unwrap()).is_empty());
    graph.remove(b);
    assert!(!graph.node(sum).unwrap().inputs.contains_key("b"));
    assert_eq!(
        numbers(&evaluate(&mut evaluator, &graph, sum).unwrap()),
        vec![11., 12., 13.]
    );
    set(&mut graph, a, "start", 4.);
    assert_eq!(
        numbers(&evaluate(&mut evaluator, &graph, sum).unwrap()),
        vec![14., 15., 16.]
    );
    assert_eq!(
        evaluate(&mut evaluator, &graph, sum),
        evaluate(&mut Evaluator::default(), &graph, sum)
    );
}
