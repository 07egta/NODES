use nodes::engine::{Evaluation, Evaluator};
use nodes::graph_compiler::{ExecutionTarget, ScalarPlan};
use nodes::model::{Graph, MAX_NODES, NodeId, NodeKind, Tree, Value};
use nodes::persistence::Project;
use std::time::Instant;

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn binary(graph: &mut Graph, kind: NodeKind, a: NodeId, b: NodeId) -> NodeId {
    let id = add(graph, kind);
    graph.connect(a, id, "a").unwrap();
    graph.connect(b, id, "b").unwrap();
    id
}

fn scalar(evaluation: &Evaluation, id: NodeId) -> u64 {
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    match tree.branches[&vec![0]].as_slice() {
        [Value::Number(value)] => value.to_bits(),
        _ => panic!("expected root scalar"),
    }
}

fn assert_equal(reference: &Evaluation, candidate: &Evaluation) {
    assert_eq!(reference.outputs, candidate.outputs);
    assert_eq!(reference.cancelled, candidate.cancelled);
    for (id, result) in &reference.outputs {
        if let Ok(tree) = result {
            let actual = candidate.outputs[id].as_ref().unwrap();
            for (path, values) in &tree.branches {
                for (left, right) in values.iter().zip(&actual.branches[path]) {
                    if let (Value::Number(a), Value::Number(b)) = (left, right) {
                        assert_eq!(a.to_bits(), b.to_bits(), "node {id}, path {path:?}");
                    }
                }
            }
        }
    }
}

fn compare(graph: &Graph) -> Evaluation {
    let plan = ScalarPlan::compile(graph, &|| false).unwrap();
    let reference = Evaluator::default().evaluate(graph, &|| false);
    let candidate = Evaluator::default().evaluate_compiled(&plan, &|| false);
    assert_equal(&reference, &candidate);
    candidate
}

#[test]
fn persisted_graph_fold_cse_signed_zero_and_warm_cache() {
    let project: Project = serde_json::from_str(include_str!(
        "../examples/optimization/02-scalar-compiler.morph"
    ))
    .unwrap();
    project.validate().unwrap();
    let before = serde_json::to_vec(&project).unwrap();
    let plan = ScalarPlan::compile(&project.graph, &|| false).unwrap();
    let stats = plan.stats();
    assert_eq!(stats.instructions, 6);
    assert_eq!(stats.folded, 5);
    assert!(stats.fold_reuses >= 1);
    assert!(stats.common_expressions >= 1);
    let reference = Evaluator::default().evaluate(&project.graph, &|| false);
    let mut evaluator = Evaluator::default();
    let cold = evaluator.evaluate_compiled(&plan, &|| false);
    assert_equal(&reference, &cold);
    assert_eq!(scalar(&cold, 2), (-0.0f64).to_bits());
    assert_eq!(scalar(&cold, 3), (-0.0f64).to_bits());
    assert_eq!(scalar(&cold, 4), 5.0f64.to_bits());
    assert!(cold.outputs[&5].is_err());
    let warm = evaluator.evaluate_compiled(&plan, &|| false);
    assert_equal(&cold, &warm);
    assert_eq!(warm.computed, 0);
    assert_eq!(warm.cached, 6);
    let original = evaluator.evaluate(&project.graph, &|| false);
    assert_equal(&cold, &original);
    assert_eq!(serde_json::to_vec(&project).unwrap(), before);
}

#[test]
fn unknown_trees_disabled_inputs_error_order_and_explicit_matching_fall_back() {
    let mut graph = Graph::default();
    let number = add(&mut graph, NodeKind::Number);
    set(&mut graph, number, "value", 3.);
    let series = add(&mut graph, NodeKind::Series);
    set(&mut graph, series, "count", 1.);
    set(&mut graph, series, "start", 7.);
    let dynamic = binary(&mut graph, NodeKind::Subtract, series, number);
    // This is a dynamic root scalar, not a compile-time constant.
    let range = add(&mut graph, NodeKind::Range);
    set(&mut graph, range, "count", 4.);
    let graft = add(&mut graph, NodeKind::Graft);
    graph.connect(range, graft, "geometry").unwrap();
    let tree_result = binary(&mut graph, NodeKind::Add, graft, number);
    let off = add(&mut graph, NodeKind::Number);
    graph.node_mut(off).unwrap().off = true;
    let empty = binary(&mut graph, NodeKind::Multiply, off, number);
    let bad = add(&mut graph, NodeKind::Number);
    set(&mut graph, bad, "value", 2e6);
    let error = binary(&mut graph, NodeKind::Add, bad, number);
    let divide = add(&mut graph, NodeKind::Divide);
    set(&mut graph, divide, "b", -0.);
    let next = binary(&mut graph, NodeKind::Multiply, divide, number);
    let explicit = binary(&mut graph, NodeKind::Add, range, number);
    set(&mut graph, explicit, nodes::data_tree::MATCH_PARAM, 1.);
    let plan = ScalarPlan::compile(&graph, &|| false).unwrap();
    assert!(plan.stats().folded < plan.stats().instructions);
    let result = compare(&graph);
    assert_eq!(scalar(&result, dynamic), 4.0f64.to_bits());
    assert_eq!(
        result.outputs[&tree_result]
            .as_ref()
            .unwrap()
            .branches
            .len(),
        4
    );
    assert_eq!(result.outputs[&off], Ok(Tree::default()));
    assert_eq!(result.outputs[&empty].as_ref().unwrap().item_count(), 0);
    for id in [bad, error, divide, next] {
        assert!(result.outputs[&id].is_err());
    }
}

#[test]
fn graph_edits_and_cancellation_do_not_poison_cache() {
    let mut graph = Graph::default();
    let a = add(&mut graph, NodeKind::Number);
    let b = add(&mut graph, NodeKind::Number);
    set(&mut graph, a, "value", 2.);
    set(&mut graph, b, "value", 3.);
    let product = binary(&mut graph, NodeKind::Multiply, a, b);
    let mut evaluator = Evaluator::default();
    {
        let plan = ScalarPlan::compile(&graph, &|| false).unwrap();
        assert_eq!(
            scalar(&evaluator.evaluate_compiled(&plan, &|| false), product),
            6.0f64.to_bits()
        );
    }
    set(&mut graph, a, "value", -0.);
    assert!(ScalarPlan::compile(&graph, &|| true).is_err());
    let plan = ScalarPlan::compile(&graph, &|| false).unwrap();
    let cancelled = evaluator.evaluate_compiled(&plan, &|| true);
    assert!(cancelled.cancelled);
    assert!(cancelled.outputs.is_empty());
    let fresh = evaluator.evaluate_compiled(&plan, &|| false);
    assert_equal(&Evaluator::default().evaluate(&graph, &|| false), &fresh);
    assert_eq!(scalar(&fresh, product), (-0.0f64).to_bits());
}

#[test]
fn sparse_reordered_ids_and_ordered_dynamic_expressions() {
    let mut graph = Graph {
        next_id: 1 << 40,
        ..Graph::default()
    };
    let source = add(&mut graph, NodeKind::Series);
    set(&mut graph, source, "count", 1.);
    set(&mut graph, source, "start", 7.);
    let number = add(&mut graph, NodeKind::Number);
    set(&mut graph, number, "value", 3.);
    let left = binary(&mut graph, NodeKind::Subtract, source, number);
    let right = binary(&mut graph, NodeKind::Subtract, number, source);
    let duplicate = binary(&mut graph, NodeKind::Subtract, source, number);
    graph.nodes.reverse();

    let plan = ScalarPlan::compile(&graph, &|| false).unwrap();
    assert_eq!(plan.stats().instructions, 4);
    assert_eq!(plan.stats().reference_nodes, 1);
    assert_eq!(plan.stats().common_expressions, 1);
    assert_eq!(plan.stats().folded, 1);
    assert_eq!(plan.target(source), ExecutionTarget::Reference);
    assert_eq!(plan.target(0), ExecutionTarget::Reference);
    assert_eq!(plan.target(left), ExecutionTarget::GuardedCpuF64);
    assert!(plan.retained_bytes() < 4096);
    let result = compare(&graph);
    assert_eq!(scalar(&result, left), 4.0f64.to_bits());
    assert_eq!(scalar(&result, right), (-4.0f64).to_bits());
    assert_eq!(scalar(&result, duplicate), 4.0f64.to_bits());
}

#[test]
fn seeded_random_list_and_root_scalar_preserve_reference_semantics() {
    let mut graph = Graph::default();
    let random = add(&mut graph, NodeKind::Random);
    set(&mut graph, random, "count", 4.);
    let number = add(&mut graph, NodeKind::Number);
    set(&mut graph, number, "value", 2.);
    let sum = binary(&mut graph, NodeKind::Add, random, number);
    let mut evaluator = Evaluator::default();
    {
        let plan = ScalarPlan::compile(&graph, &|| false).unwrap();
        assert_eq!(plan.target(random), ExecutionTarget::Reference);
        assert_eq!(plan.target(sum), ExecutionTarget::GuardedCpuF64);
        let reference = Evaluator::default().evaluate(&graph, &|| false);
        let actual = evaluator.evaluate_compiled(&plan, &|| false);
        assert_equal(&reference, &actual);
        assert_eq!(actual.outputs[&sum].as_ref().unwrap().item_count(), 4);
    }
    set(&mut graph, random, "count", 1.);
    set(&mut graph, random, "seed", 7.);
    set(&mut graph, random, "min", 4.);
    set(&mut graph, random, "max", 4.);
    let plan = ScalarPlan::compile(&graph, &|| false).unwrap();
    let actual = evaluator.evaluate_compiled(&plan, &|| false);
    assert_equal(&Evaluator::default().evaluate(&graph, &|| false), &actual);
    assert_eq!(scalar(&actual, random), 4.0f64.to_bits());
    assert_eq!(scalar(&actual, sum), 6.0f64.to_bits());
}

fn wide_graph(count: usize) -> Graph {
    let mut graph = Graph::default();
    let a = add(&mut graph, NodeKind::Number);
    let b = add(&mut graph, NodeKind::Number);
    set(&mut graph, a, "value", 2.);
    set(&mut graph, b, "value", 3.);
    let series = add(&mut graph, NodeKind::Series);
    set(&mut graph, series, "count", 1.);
    set(&mut graph, series, "start", 4.);
    let sum = binary(&mut graph, NodeKind::Add, a, b);
    let product = binary(&mut graph, NodeKind::Multiply, sum, series);
    let sum_node = graph.node(sum).unwrap().clone();
    let product_node = graph.node(product).unwrap().clone();
    // Linear construction, avoiding UI insertion/validation cost in the timer.
    for index in graph.nodes.len()..count {
        let mut node = if index % 2 == 0 {
            sum_node.clone()
        } else {
            product_node.clone()
        };
        node.id = index as NodeId;
        graph.nodes.push(node);
    }
    graph.next_id = count as NodeId;
    graph
}

#[test]
fn native_limit_and_parallel_duplicate_results() {
    let graph = wide_graph(128);
    let plan = ScalarPlan::compile(&graph, &|| false).unwrap();
    assert!(plan.stats().common_expressions > 100);
    let mut reference = Evaluator::default();
    reference.set_max_threads(1);
    let mut candidate = Evaluator::default();
    candidate.set_max_threads(4);
    let actual = candidate.evaluate_compiled(&plan, &|| false);
    assert_equal(&reference.evaluate(&graph, &|| false), &actual);
    assert_eq!(scalar(&actual, 126), 5.0f64.to_bits());
    assert_eq!(scalar(&actual, 127), 20.0f64.to_bits());
    let over_limit = wide_graph(MAX_NODES + 1);
    assert!(ScalarPlan::compile(&over_limit, &|| false).is_err());
}

#[test]
fn ten_thousand_nodes_match_reference_and_cancel_compilation() {
    let graph = wide_graph(10_000);
    let calls = std::cell::Cell::new(0);
    let cancelled = ScalarPlan::compile(&graph, &|| {
        calls.set(calls.get() + 1);
        calls.get() == 100
    });
    assert!(cancelled.is_err());
    let actual = compare(&graph);
    assert_eq!(actual.outputs.len(), 10_000);
    assert_eq!(scalar(&actual, 9998), 5.0f64.to_bits());
    assert_eq!(scalar(&actual, 9999), 20.0f64.to_bits());
}

fn timed(graph: &Graph, plan: Option<&ScalarPlan<'_>>) -> (f64, Evaluation) {
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    let start = Instant::now();
    let result = if let Some(plan) = plan {
        evaluator.evaluate_compiled(plan, &|| false)
    } else {
        evaluator.evaluate(graph, &|| false)
    };
    (start.elapsed().as_secs_f64() * 1e3, result)
}

fn percentiles(mut ms: Vec<f64>) -> (f64, f64) {
    ms.sort_by(f64::total_cmp);
    let n = ms.len();
    (ms[n.div_ceil(2) - 1], ms[(n * 95).div_ceil(100) - 1])
}

#[test]
#[ignore = "manual release timing; does not assert a machine-dependent speedup"]
fn compiler_paired_benchmark() {
    for count in [1_000, 10_000, MAX_NODES] {
        let graph = wide_graph(count);
        let start = Instant::now();
        let plan = ScalarPlan::compile(&graph, &|| false).unwrap();
        let compile_ms = start.elapsed().as_secs_f64() * 1e3;
        let (_, oracle) = timed(&graph, None);
        let (_, warmup) = timed(&graph, Some(&plan));
        assert_equal(&oracle, &warmup);
        let mut base_times = Vec::new();
        let mut compiled_times = Vec::new();
        for sample in 0..11 {
            let (base, candidate) = if sample % 2 == 0 {
                (timed(&graph, None), timed(&graph, Some(&plan)))
            } else {
                let candidate = timed(&graph, Some(&plan));
                (timed(&graph, None), candidate)
            };
            assert_equal(&base.1, &candidate.1);
            base_times.push(base.0);
            compiled_times.push(candidate.0);
        }
        let (b50, b95) = percentiles(base_times);
        let (c50, c95) = percentiles(compiled_times);
        println!(
            "nodes={count}, compile_ms={compile_ms:.3}, reference_p50={b50:.3}, reference_p95={b95:.3}, compiled_p50={c50:.3}, compiled_p95={c95:.3}, first_run_estimate_ms={:.3}, retained_plan_bytes={}, stats={:?}",
            compile_ms + c50,
            plan.retained_bytes(),
            plan.stats()
        );
    }
}

// Fresh test processes separate lifetime high-water marks for the two modes.
// Linux VmHWM includes process startup, fixture, plan and evaluation. It is
// not the retained IR allocation alone. Other platforms report unavailable.
fn peak_rss_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

#[test]
#[ignore = "isolated benchmark worker; invoke compiler_memory_benchmark"]
fn compiler_memory_worker() {
    let Ok(mode) = std::env::var("NODES_COMPILER_MEMORY_MODE") else {
        return;
    };
    let count = 10_000;
    let graph = wide_graph(count);
    let start = Instant::now();
    let plan = match mode.as_str() {
        "reference" => None,
        "compiled" => Some(ScalarPlan::compile(&graph, &|| false).unwrap()),
        _ => panic!("unknown compiler memory mode"),
    };
    let compile_ms = plan.as_ref().map(|_| start.elapsed().as_secs_f64() * 1e3);
    let (elapsed_ms, result) = timed(&graph, plan.as_ref());
    assert!(!result.cancelled);
    assert_eq!(result.outputs.len(), count);
    assert_eq!(scalar(&result, 9998), 5.0f64.to_bits());
    assert_eq!(scalar(&result, 9999), 20.0f64.to_bits());
    println!(
        "mode={mode}, nodes={count}, compile_ms={compile_ms:?}, evaluation_ms={elapsed_ms:.3}, peak_rss_kib={:?}, retained_plan_bytes={:?}",
        peak_rss_kib(),
        plan.as_ref().map(ScalarPlan::retained_bytes)
    );
}

#[test]
#[ignore = "manual isolated process RAM benchmark"]
fn compiler_memory_benchmark() {
    let exe = std::env::current_exe().unwrap();
    for mode in ["reference", "compiled", "compiled", "reference"] {
        let output = std::process::Command::new(&exe)
            .args([
                "--exact",
                "compiler_memory_worker",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("NODES_COMPILER_MEMORY_MODE", mode)
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            output.status.success(),
            "{mode}: {stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(stdout.contains(&format!("mode={mode}, nodes=10000")));
        println!("{stdout}");
    }
}
