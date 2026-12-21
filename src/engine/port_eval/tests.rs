use super::*;
use crate::model::{Graph, Node, NodeKind, Value};
use crate::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PRIMARY_PORT, PortEvaluator, PortProject, Wire, X_PORT,
    Y_PORT, Z_PORT, declared_outputs,
};
use crate::persistence::Project;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize};

fn port(node: NodeId, port: PortId) -> PortRef {
    PortRef { node, port }
}

fn number(value: f64) -> Tree {
    Tree::single(Value::Number(value))
}

fn scalar(out: &PortEvaluation, endpoint: PortRef) -> f64 {
    out.outputs[&endpoint]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .next()
        .unwrap()
        .number()
        .unwrap()
}

fn spec(bindings: Vec<Binding>) -> OutputSpec {
    OutputSpec {
        kind: DataType::Number,
        bindings,
    }
}

fn binding(source: PortRef) -> Binding {
    Binding {
        input: "value".into(),
        source,
        kind: DataType::Number,
    }
}

fn node(outputs: impl IntoIterator<Item = (PortId, OutputSpec)>) -> NodePlan {
    NodePlan {
        revision: 0,
        disabled: false,
        outputs: outputs.into_iter().collect(),
    }
}

#[derive(Default)]
struct FixtureKernel {
    bits: AtomicU64,
    fail_b: AtomicBool,
    wrong_a: AtomicBool,
    timeout_b: AtomicBool,
    cancel_at_sink: AtomicBool,
    stopped: AtomicBool,
    calls: Mutex<BTreeMap<NodeId, usize>>,
}

impl FixtureKernel {
    fn calls(&self, id: NodeId) -> usize {
        self.calls.lock().unwrap().get(&id).copied().unwrap_or(0)
    }
}

impl Kernel for FixtureKernel {
    fn run(
        &self,
        node: NodeId,
        requests: &[&Request],
        _stop: &(dyn Fn() -> bool + Sync),
    ) -> BTreeMap<PortId, Result<Tree, String>> {
        *self.calls.lock().unwrap().entry(node).or_default() += 1;
        if node == 1 && self.cancel_at_sink.load(Ordering::Relaxed) {
            self.stopped.store(true, Ordering::Relaxed);
        }
        requests
            .iter()
            .map(|request| {
                let value = if node == 0 {
                    match request.port {
                        1 if self.wrong_a.load(Ordering::Relaxed) => {
                            Ok(Tree::single(Value::Point([1., 2., 3.])))
                        }
                        1 => Ok(number(f64::from_bits(self.bits.load(Ordering::Relaxed)))),
                        2 if self.timeout_b.load(Ordering::Relaxed) => {
                            Err(crate::optimization_nodes::TIMEOUT_ERROR.into())
                        }
                        2 if self.fail_b.load(Ordering::Relaxed) => Err("B failed".into()),
                        2 => Ok(number(20.)),
                        _ => Ok(number(30.)),
                    }
                } else if request.inputs.len() == 1 {
                    Ok((*request.inputs[0].tree).clone())
                } else {
                    // Ordered fan-in: do not collapse two bindings sharing a name.
                    Ok(Tree {
                        branches: BTreeMap::from([(
                            vec![0],
                            request
                                .inputs
                                .iter()
                                .flat_map(|input| input.tree.branches.values().flatten().cloned())
                                .collect(),
                        )]),
                    })
                };
                (request.port, value)
            })
            .collect()
    }

    fn parallel_safe(&self, _node: NodeId) -> bool {
        true
    }
}

fn fixture_plan() -> Plan {
    let a = port(0, 1);
    let b = port(0, 2);
    BTreeMap::from([
        (
            0,
            node([(1, spec(vec![])), (2, spec(vec![])), (3, spec(vec![]))]),
        ),
        (1, node([(0, spec(vec![binding(a)]))])),
        (2, node([(0, spec(vec![binding(b)]))])),
        (3, node([(0, spec(vec![binding(b), binding(a)]))])),
    ])
}

#[test]
fn demand_cache_errors_order_and_exact_revisions() {
    let mut plan = fixture_plan();
    let kernel = FixtureKernel::default();
    kernel.bits.store(1_f64.to_bits(), Ordering::Relaxed);
    let [a, b, fan] = [1, 2, 3].map(PortRef::primary);
    let roots = [a, b, fan];
    let mut eval = NativePortEvaluator::default();
    eval.set_max_threads(4);

    let first = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(first.computed_nodes, 4);
    assert_eq!(first.computed_ports, 5);
    assert_eq!(kernel.calls(0), 1);
    assert!(!first.outputs.contains_key(&port(0, 3)));
    assert_eq!(scalar(&first, a), 1.);
    assert_eq!(scalar(&first, b), 20.);
    assert_eq!(
        first.outputs[&fan].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(20.), Value::Number(1.)]
    );

    let hot = eval.evaluate(&plan, &[a], &kernel, &|| false).unwrap();
    assert_eq!(hot.computed_nodes, 0);
    assert_eq!(hot.cache_hits, 2);
    assert!(!hot.outputs.contains_key(&b));
    let back = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(back.cache_hits, 5);

    plan.get_mut(&0).unwrap().revision += 1;
    kernel.bits.store((-0.0_f64).to_bits(), Ordering::Relaxed);
    let changed = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(scalar(&changed, a).to_bits(), (-0.0_f64).to_bits());
    assert_eq!(kernel.calls(2), 1, "unchanged B stops propagation");
    assert_eq!(kernel.calls(0), 2);
    plan.get_mut(&0).unwrap().revision += 1;
    kernel.bits.store(0_f64.to_bits(), Ordering::Relaxed);
    let signed = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(scalar(&signed, a).to_bits(), 0_f64.to_bits());

    plan.get_mut(&0).unwrap().revision += 1;
    kernel.fail_b.store(true, Ordering::Relaxed);
    let failed = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(scalar(&failed, a), 0.);
    assert!(failed.outputs[&port(0, 2)].is_err());
    assert!(failed.outputs[&b].is_err());
    assert!(failed.outputs[&fan].is_err());
    let cached_error = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(cached_error.computed_nodes, 0);
    assert_eq!(cached_error.cache_hits, 5);

    plan.get_mut(&0).unwrap().revision += 1;
    kernel.fail_b.store(false, Ordering::Relaxed);
    let recovered = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(scalar(&recovered, b), 20.);
    eval.invalidate_node(0);
    let invalidated = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(invalidated.computed_nodes, 4);

    plan.get_mut(&2).unwrap().disabled = true;
    let disabled = eval.evaluate(&plan, &[b], &kernel, &|| false).unwrap();
    assert_eq!(disabled.outputs.len(), 1);
    assert!(disabled.outputs[&b].as_ref().unwrap().branches.is_empty());
    plan.get_mut(&2).unwrap().disabled = false;
    assert_eq!(
        scalar(&eval.evaluate(&plan, &[b], &kernel, &|| false).unwrap(), b),
        20.
    );

    let fan_spec = plan.get_mut(&3).unwrap().outputs.get_mut(&0).unwrap();
    fan_spec.bindings.swap(0, 1);
    let reordered = eval.evaluate(&plan, &[fan], &kernel, &|| false).unwrap();
    assert_eq!(reordered.computed_nodes, 1);
    assert_eq!(
        reordered.outputs[&fan].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(0.), Value::Number(20.)]
    );
}

#[test]
fn warm_cache_reuses_keys_and_detects_order_changes() {
    let mut plan = fixture_plan();
    let kernel = FixtureKernel::default();
    let roots = [1, 2, 3].map(PortRef::primary);
    let mut eval = NativePortEvaluator::default();
    eval.set_max_threads(1);
    eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    let keys: BTreeMap<_, _> = eval
        .cache
        .iter()
        .map(|(&endpoint, entry)| (endpoint, Arc::clone(&entry.key)))
        .collect();

    let warm = eval
        .evaluate(&plan, &roots[..1], &kernel, &|| false)
        .unwrap();
    assert_eq!(warm.cache_hits, 2);
    assert_eq!(eval.cached_ports(), keys.len());
    for (endpoint, entry) in &eval.cache {
        assert!(Arc::ptr_eq(&keys[endpoint], &entry.key));
    }

    plan.get_mut(&3)
        .unwrap()
        .outputs
        .get_mut(&0)
        .unwrap()
        .bindings
        .swap(0, 1);
    let reordered = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(reordered.computed_nodes, 1);
    assert_eq!(reordered.cache_hits, 4);
    assert_eq!(
        reordered.outputs[&roots[2]].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Number(0.), Value::Number(20.)]
    );
    for (endpoint, entry) in &eval.cache {
        let shared = Arc::ptr_eq(&keys[endpoint], &entry.key);
        assert_eq!(shared, *endpoint != roots[2]);
    }
}

#[test]
fn dynamic_input_and_declared_output_type_errors_are_isolated() {
    let mut plan = fixture_plan();
    let kernel = FixtureKernel::default();
    kernel.wrong_a.store(true, Ordering::Relaxed);
    let roots = [1, 2, 3].map(PortRef::primary);
    let source = port(0, 1);
    plan.get_mut(&0).unwrap().outputs.get_mut(&1).unwrap().kind = DataType::Any;

    let mut eval = NativePortEvaluator::default();
    eval.set_max_threads(1);
    let dynamic = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(
        dynamic.outputs[&source].as_ref().unwrap().as_ref(),
        &Tree::single(Value::Point([1., 2., 3.]))
    );
    assert!(dynamic.outputs[&roots[0]].is_err());
    assert!(dynamic.outputs[&roots[2]].is_err());
    assert_eq!(scalar(&dynamic, roots[1]), 20.);
    assert_eq!(kernel.calls(1), 0);
    assert_eq!(kernel.calls(2), 1);

    // Changing a declaration invalidates that endpoint even at the same
    // revision. The wrong runtime output must fail before its consumers run.
    plan.get_mut(&0).unwrap().outputs.get_mut(&1).unwrap().kind = DataType::Number;
    let typed = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert!(typed.outputs[&source].is_err());
    assert!(typed.outputs[&roots[0]].is_err());
    assert_eq!(scalar(&typed, roots[1]), 20.);
    assert_eq!(kernel.calls(2), 1);

    kernel.wrong_a.store(false, Ordering::Relaxed);
    plan.get_mut(&0).unwrap().revision += 1;
    let recovered = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(scalar(&recovered, roots[0]), 0.);
    assert_eq!(scalar(&recovered, roots[1]), 20.);
    assert_eq!(kernel.calls(1), 1);
    assert_eq!(kernel.calls(2), 1);
}

#[test]
fn cancellation_is_latched_and_never_commits_partial_cache() {
    let mut plan = fixture_plan();
    let kernel = FixtureKernel::default();
    let root = PortRef::primary(1);
    let mut eval = NativePortEvaluator::default();
    eval.set_max_threads(1);
    let first = eval.evaluate(&plan, &[root], &kernel, &|| false).unwrap();
    assert_eq!(scalar(&first, root), 0.);
    let cache_size = eval.cached_ports();
    plan.get_mut(&0).unwrap().revision += 1;
    kernel.bits.store(5_f64.to_bits(), Ordering::Relaxed);
    kernel.cancel_at_sink.store(true, Ordering::Relaxed);
    let stopped = eval
        .evaluate(&plan, &[root], &kernel, &|| {
            kernel.stopped.swap(false, Ordering::Relaxed)
        })
        .unwrap();
    assert!(stopped.cancelled);
    assert!(stopped.outputs.is_empty());
    assert_eq!(eval.cached_ports(), cache_size);
    kernel.cancel_at_sink.store(false, Ordering::Relaxed);
    let resumed = eval.evaluate(&plan, &[root], &kernel, &|| false).unwrap();
    assert_eq!(resumed.computed_nodes, 2);
    assert_eq!(scalar(&resumed, root), 5.);
    let empty = eval.evaluate(&plan, &[], &kernel, &|| false).unwrap();
    assert!(empty.outputs.is_empty());
    assert_eq!(empty.computed_nodes, 0);
}

#[test]
fn cancellation_at_final_cache_checkpoint_preserves_previous_revisions() {
    let mut plan = fixture_plan();
    let kernel = FixtureKernel::default();
    let roots = [1, 2, 3].map(PortRef::primary);
    let mut reference = NativePortEvaluator::default();
    let mut cancelled = NativePortEvaluator::default();
    for eval in [&mut reference, &mut cancelled] {
        eval.set_max_threads(1);
        eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    }
    let old_cache = cancelled.cache.clone();
    let old_revision = cancelled.revision;
    plan.get_mut(&0).unwrap().revision += 1;
    kernel.bits.store(5_f64.to_bits(), Ordering::Relaxed);

    // Count polls in the identical serial run, then cancel on its last
    // checkpoint. Other ports are retained from the old demand set.
    let polls = AtomicUsize::new(0);
    reference
        .evaluate(&plan, &roots[..1], &kernel, &|| {
            polls.fetch_add(1, Ordering::Relaxed);
            false
        })
        .unwrap();
    let last = polls.swap(0, Ordering::Relaxed);
    assert!(last > 0);
    let stopped = cancelled
        .evaluate(&plan, &roots[..1], &kernel, &|| {
            polls.fetch_add(1, Ordering::Relaxed) + 1 == last
        })
        .unwrap();
    assert!(stopped.cancelled);
    assert!(stopped.outputs.is_empty());
    assert_eq!(cancelled.revision, old_revision);
    assert_eq!(cancelled.cache.len(), old_cache.len());
    for (endpoint, before) in &old_cache {
        let after = &cancelled.cache[endpoint];
        assert_eq!(before.key, after.key);
        assert_eq!(before.revision, after.revision);
        assert!(same_value(&before.value, &after.value));
    }
    let recovered = cancelled
        .evaluate(&plan, &roots[..1], &kernel, &|| false)
        .unwrap();
    assert_eq!(recovered.computed_nodes, 2);
    assert_eq!(scalar(&recovered, roots[0]), 5.);
}

#[test]
fn transient_error_retries_only_affected_endpoints_without_revision_change() {
    let mut plan = fixture_plan();
    let kernel = FixtureKernel::default();
    let roots = [1, 2, 3].map(PortRef::primary);
    let [a, b, fan] = roots;
    let mut eval = NativePortEvaluator::default();
    eval.set_max_threads(1);
    let initial = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(initial.computed_nodes, 4);
    assert_eq!(eval.cached_ports(), 5);

    // Explicit invalidation of B leaves its sibling A and unrelated consumers
    // cached. A temporary deadline error must never poison its dependents.
    eval.invalidate_port(port(0, 2));
    kernel.timeout_b.store(true, Ordering::Relaxed);
    let expired = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(scalar(&expired, a), 0.);
    assert!(expired.outputs[&b].is_err());
    assert!(expired.outputs[&fan].is_err());
    assert_eq!(eval.cached_ports(), 2);
    assert_eq!(kernel.calls(1), 1);

    kernel.timeout_b.store(false, Ordering::Relaxed);
    let retry = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(retry.computed_nodes, 3);
    assert_eq!(scalar(&retry, b), 20.);
    assert_eq!(kernel.calls(1), 1);
    assert_eq!(eval.cached_ports(), 5);
    assert!(eval.cached_weight() > 0);
    assert!(eval.cached_weight() <= MAX_TOTAL_WEIGHT);

    // A changed local revision with a deadline failure must also evict the old
    // successful B value rather than silently retaining or returning it.
    plan.get_mut(&0).unwrap().revision += 1;
    kernel.timeout_b.store(true, Ordering::Relaxed);
    let expired = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert!(expired.outputs[&b].is_err());
    assert_eq!(eval.cached_ports(), 2);
    kernel.timeout_b.store(false, Ordering::Relaxed);
    let retry = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(scalar(&retry, b), 20.);
    assert_eq!(retry.computed_nodes, 3);
}

#[test]
fn rejects_invalid_endpoint_type_and_demanded_cycle() {
    let mut plan = fixture_plan();
    let mut eval = NativePortEvaluator::default();
    let kernel = FixtureKernel::default();
    let a = PortRef::primary(1);
    assert!(
        eval.evaluate(&plan, &[port(0, 99)], &kernel, &|| false)
            .is_err()
    );
    plan.get_mut(&0).unwrap().outputs.get_mut(&1).unwrap().kind = DataType::Point;
    assert!(eval.evaluate(&plan, &[a], &kernel, &|| false).is_err());
    let output = plan.get_mut(&0).unwrap().outputs.get_mut(&1).unwrap();
    output.kind = DataType::Number;
    output.bindings.push(binding(a));
    assert!(eval.evaluate(&plan, &[a], &kernel, &|| false).is_err());
    assert_eq!(eval.cached_ports(), 0);
}

/// This adapter is deliberately test-only. It uses the existing tagged
/// PortProject and its wire identities, then invokes legacy single-output
/// kernels through the existing engine API. No authored graph is mutated.
/// The generic evaluator above is ready for the #1042 adapter, not a
/// replacement for the application/cluster/remote/safe evaluation entrypoints.
struct LegacyAdapter<'a> {
    nodes: BTreeMap<NodeId, &'a Node>,
    calls: Mutex<BTreeMap<NodeId, usize>>,
}

impl<'a> LegacyAdapter<'a> {
    fn new(project: &'a PortProject) -> Self {
        Self {
            nodes: project
                .project
                .graph
                .nodes
                .iter()
                .map(|node| (node.id, node))
                .collect(),
            calls: Mutex::default(),
        }
    }
}

fn legacy_plan(project: &PortProject, revisions: &BTreeMap<NodeId, u64>) -> Plan {
    project.validate().unwrap();
    // Index authored wires once and keep their sequence; do not scan all
    // edges for every node or every output declaration.
    let mut incoming: BTreeMap<NodeId, Vec<&Wire>> = BTreeMap::new();
    for wire in &project.wires {
        incoming.entry(wire.to).or_default().push(wire);
    }
    project
        .project
        .graph
        .nodes
        .iter()
        .map(|node| {
            let outputs = declared_outputs(node.kind)
                .into_iter()
                .map(|output| {
                    let bindings = incoming
                        .get(&node.id)
                        .into_iter()
                        .flatten()
                        .filter(|wire| {
                            node.baked.is_none()
                                && (node.kind != NodeKind::SetDispatch
                                    || output.id == PRIMARY_PORT
                                    || wire.input != "side")
                        })
                        .map(|wire| Binding {
                            input: wire.input.clone(),
                            source: wire.from,
                            kind: node
                                .kind
                                .spec()
                                .inputs
                                .iter()
                                .find(|spec| spec.key == wire.input)
                                .unwrap()
                                .kind,
                        })
                        .collect();
                    (
                        output.id,
                        OutputSpec {
                            kind: output.kind,
                            bindings,
                        },
                    )
                })
                .collect();
            (
                node.id,
                NodePlan {
                    revision: revisions.get(&node.id).copied().unwrap_or(0),
                    disabled: node.off,
                    outputs,
                },
            )
        })
        .collect()
}

fn legacy_inputs(node: &Node, request: &Request) -> (Node, super::super::Outputs) {
    let mut local = node.clone();
    local.inputs.clear();
    let mut values = super::super::Outputs::new();
    for (index, input) in request.inputs.iter().enumerate() {
        let id = index as NodeId;
        assert!(local.inputs.insert(input.input.clone(), id).is_none());
        values.insert(id, Ok((*input.tree).clone()));
    }
    (local, values)
}

fn legacy_single(node: &Node, request: &Request, stop: &dyn Fn() -> bool) -> Result<Tree, String> {
    let (local, values) = legacy_inputs(node, request);
    super::super::evaluate_node(&local, &values, stop)
}

fn project_axis(tree: &Tree, axis: usize, stop: &dyn Fn() -> bool) -> Result<Tree, String> {
    let mut result = Tree::default();
    for (path, values) in &tree.branches {
        super::super::cancelled(stop)?;
        let output = values
            .iter()
            .map(|value| {
                super::super::cancelled(stop)?;
                match value {
                    Value::Point(point) => Ok(Value::Number(point[axis])),
                    _ => Err("expected point".into()),
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        result.branches.insert(path.clone(), output);
    }
    Ok(result)
}

fn dispatch_pair(
    node: &Node,
    request: &Request,
    stop: &dyn Fn() -> bool,
) -> Result<[Tree; 2], String> {
    let (mut local, values) = legacy_inputs(node, request);
    // Match merged #867: named A/B inherit list/pattern port transforms
    // but deliberately disregard the legacy selector and matching override.
    local.inputs.remove("side");
    local
        .params
        .remove(&format!("{}side", data_tree::PORT_PREFIX));
    local.params.remove(data_tree::MATCH_PARAM);
    local.params.insert("side".into(), 0.);
    let inputs = super::super::node_inputs(&local, &values, stop)?;
    let borrowed: Vec<_> = inputs.iter().map(|tree| tree.as_ref()).collect();
    let mut pair = [Tree::default(), Tree::default()];
    for data_tree::BranchMatch { path, lists } in data_tree::branch_matches(&borrowed)? {
        super::super::cancelled(stop)?;
        let items = lists[0];
        let pattern = lists[1];
        if pattern.is_empty() && !items.is_empty() {
            return Err("パターンが空です。".into());
        }
        let mask = pattern
            .iter()
            .map(|value| value.number().map(|number| number != 0.))
            .collect::<Result<Vec<_>, _>>()?;
        let mut split = [Vec::new(), Vec::new()];
        for (index, value) in items.iter().enumerate() {
            super::super::cancelled(stop)?;
            let side = if mask[index % mask.len()] { 0 } else { 1 };
            split[side].push(value.clone());
        }
        for (tree, branch) in pair.iter_mut().zip(split) {
            tree.branches.insert(path.clone(), branch);
        }
    }
    Ok(pair)
}

impl Kernel for LegacyAdapter<'_> {
    fn run(
        &self,
        id: NodeId,
        requests: &[&Request],
        stop: &(dyn Fn() -> bool + Sync),
    ) -> BTreeMap<PortId, Result<Tree, String>> {
        *self.calls.lock().unwrap().entry(id).or_default() += 1;
        let node = self.nodes[&id];
        if node.kind == NodeKind::Point {
            // All XYZ projections share exactly one existing Point kernel call.
            let point = legacy_single(node, requests[0], stop);
            return requests
                .iter()
                .map(|request| {
                    let result = match request.port {
                        PRIMARY_PORT => point.clone(),
                        X_PORT | Y_PORT | Z_PORT => match &point {
                            Ok(tree) => project_axis(tree, (request.port - X_PORT) as usize, stop),
                            Err(error) => Err(error.clone()),
                        },
                        _ => Err("unknown point port".into()),
                    };
                    (request.port, result)
                })
                .collect();
        }
        if node.kind == NodeKind::SetDispatch {
            // A/B share one partition traversal. Primary remains a legacy
            // compatibility view: a wired selector can have different paths.
            let named = requests
                .iter()
                .find(|request| request.port != PRIMARY_PORT)
                .map(|request| dispatch_pair(node, request, stop));
            return requests
                .iter()
                .map(|request| {
                    let result = match request.port {
                        PRIMARY_PORT => legacy_single(node, request, stop),
                        DISPATCH_A_PORT | DISPATCH_B_PORT => match named.as_ref().unwrap() {
                            Ok(pair) => Ok(pair[(request.port - DISPATCH_A_PORT) as usize].clone()),
                            Err(error) => Err(error.clone()),
                        },
                        _ => Err("unknown dispatch port".into()),
                    };
                    (request.port, result)
                })
                .collect();
        }
        assert!(matches!(
            node.kind,
            NodeKind::Number | NodeKind::Reroute | NodeKind::Add
        ));
        requests
            .iter()
            .map(|request| (request.port, legacy_single(node, request, stop)))
            .collect()
    }

    fn parallel_safe(&self, node: NodeId) -> bool {
        // Only opt in the two pure kernels used by the large actual fixture.
        matches!(self.nodes[&node].kind, NodeKind::Point | NodeKind::Add)
    }
}

#[test]
fn actual_xyz_and_sparse_dispatch_match_existing_endpoint_api() {
    let mut graph = Graph::default();
    let list = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let pattern = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let side = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let n = graph.node_mut(point).unwrap();
    n.params.insert("x".into(), 3.);
    n.params.insert("y".into(), 7.);
    n.params.insert("z".into(), 11.);
    graph
        .bake_node(
            list,
            &Tree {
                branches: BTreeMap::from([
                    (vec![2, 3], vec![Value::Number(10.), Value::Number(20.)]),
                    (vec![5], Vec::new()),
                    (vec![9], vec![Value::Number(40.), Value::Number(50.)]),
                ]),
            },
        )
        .unwrap();
    graph
        .bake_node(
            pattern,
            &Tree {
                branches: BTreeMap::from([(vec![0], vec![Value::Number(1.), Value::Number(0.)])]),
            },
        )
        .unwrap();
    // Runtime-invalid selector must affect only the primary compatibility port.
    graph
        .node_mut(side)
        .unwrap()
        .params
        .insert("value".into(), 2.);
    let mut sinks = Vec::new();
    for _ in 0..5 {
        sinks.push(graph.add(NodeKind::Reroute, [0., 0.]).unwrap());
    }
    let mut project = PortProject::from_legacy(Project::new("native port test", graph)).unwrap();
    for (source, input) in [(list, "list"), (pattern, "pattern"), (side, "side")] {
        project
            .connect(PortRef::primary(source), dispatch, input)
            .unwrap();
    }
    let endpoints = [
        port(point, X_PORT),
        port(point, Y_PORT),
        port(point, Z_PORT),
        port(dispatch, DISPATCH_A_PORT),
        port(dispatch, DISPATCH_B_PORT),
    ];
    for (&endpoint, &sink) in endpoints.iter().zip(&sinks) {
        project.connect(endpoint, sink, "value").unwrap();
    }
    let mut roots: Vec<_> = sinks.iter().copied().map(PortRef::primary).collect();
    roots.push(PortRef::primary(dispatch));
    let legacy = PortEvaluator::default()
        .evaluate(&project, &roots, &|| false)
        .unwrap();
    let plan = legacy_plan(&project, &BTreeMap::new());
    let kernel = LegacyAdapter::new(&project);
    let mut eval = NativePortEvaluator::default();
    let actual = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    for endpoint in endpoints.into_iter().chain(roots.iter().copied()) {
        let expected = &legacy.outputs[&endpoint];
        let output = &actual.outputs[&endpoint];
        match (expected, output) {
            (Ok(expected), Ok(actual)) => assert_eq!(expected, actual.as_ref()),
            (Err(_), Err(_)) => {}
            _ => panic!("output differs at {endpoint:?}"),
        }
    }
    assert!(actual.outputs[&PortRef::primary(dispatch)].is_err());
    assert_eq!(kernel.calls.lock().unwrap()[&point], 1);
    assert_eq!(kernel.calls.lock().unwrap()[&dispatch], 1);
    assert_eq!(
        eval.evaluate(&plan, &roots, &kernel, &|| false)
            .unwrap()
            .computed_nodes,
        0
    );
    let only_a = eval
        .evaluate(&plan, &[PortRef::primary(sinks[3])], &kernel, &|| false)
        .unwrap();
    assert!(!only_a.outputs.contains_key(&PortRef::primary(side)));
    assert!(
        !only_a
            .outputs
            .contains_key(&port(dispatch, DISPATCH_B_PORT))
    );
}

struct ScaleKernel {
    calls: AtomicUsize,
    delta: AtomicU64,
}

impl Kernel for ScaleKernel {
    fn run(
        &self,
        node: NodeId,
        requests: &[&Request],
        _stop: &(dyn Fn() -> bool + Sync),
    ) -> BTreeMap<PortId, Result<Tree, String>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        requests
            .iter()
            .map(|request| {
                let value = if node < 5_000 {
                    let delta = if node == 17 && request.port == 1 {
                        self.delta.load(Ordering::Relaxed) as f64
                    } else {
                        0.
                    };
                    node as f64 * f64::from(request.port) + delta
                } else {
                    request
                        .inputs
                        .iter()
                        .flat_map(|input| input.tree.branches.values().flatten())
                        .map(|value| value.number().unwrap())
                        .sum()
                };
                (request.port, Ok(number(value)))
            })
            .collect()
    }

    fn parallel_safe(&self, _node: NodeId) -> bool {
        true
    }
}

// Linux process-wide resident-set high water mark. For meaningful memory
// comparison run this test alone; the logical cache units are portable.
fn peak_rss_kib() -> Option<u64> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[test]
fn ten_thousand_nodes_cold_warm_and_incremental_measurement() {
    let mut plan = Plan::new();
    let mut roots = Vec::new();
    for id in 0..5_000 {
        plan.insert(id, node([(1, spec(vec![])), (2, spec(vec![]))]));
        let sink = id + 5_000;
        plan.insert(
            sink,
            node([(0, spec(vec![binding(port(id, 1)), binding(port(id, 2))]))]),
        );
        roots.push(PortRef::primary(sink));
    }
    assert_eq!(plan.len(), 10_000);

    for workers in [1, 4] {
        let mut eval = NativePortEvaluator::default();
        eval.set_max_threads(workers);
        let kernel = ScaleKernel {
            calls: AtomicUsize::new(0),
            delta: AtomicU64::new(0),
        };
        let rss_before = peak_rss_kib();
        let cold = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
        let cold_weight = eval.cached_weight();
        assert_eq!(cold.computed_nodes, 10_000);
        assert_eq!(cold.computed_ports, 15_000);
        assert_eq!(kernel.calls.load(Ordering::Relaxed), 10_000);
        for (index, &root) in roots.iter().enumerate() {
            assert_eq!(scalar(&cold, root), index as f64 * 3.);
        }
        let warm = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
        assert_eq!(warm.computed_nodes, 0);
        assert_eq!(warm.cache_hits, 15_000);
        assert_eq!(eval.cached_weight(), cold_weight);
        plan.get_mut(&17).unwrap().revision += 1;
        kernel.delta.store(9, Ordering::Relaxed);
        let dirty = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
        assert_eq!(dirty.computed_nodes, 2);
        assert_eq!(dirty.computed_ports, 3);
        assert_eq!(dirty.cache_hits, 14_997);
        for (index, &root) in roots.iter().enumerate() {
            let expected = index as f64 * 3. + if index == 17 { 9. } else { 0. };
            assert_eq!(scalar(&dirty, root), expected);
        }
        assert_eq!(eval.cached_ports(), 15_000);
        assert_eq!(eval.cached_weight(), cold_weight);
        assert!(cold_weight <= MAX_TOTAL_WEIGHT);
        let rss_after = peak_rss_kib();
        // Direct stderr keeps timings visible in the existing CI's ordinary
        // cargo test run, even when libtest captures print macros.
        use std::io::Write as _;
        writeln!(
            std::io::stderr(),
            "native_ports nodes=10000 ports=15000 workers={workers} \
cold_ms={:.3} warm_ms={:.3} dirty_ms={:.3} \
cache_weight={cold_weight} rss_hwm_before_kib={rss_before:?} rss_hwm_after_kib={rss_after:?}",
            cold.elapsed.as_secs_f64() * 1000.,
            warm.elapsed.as_secs_f64() * 1000.,
            dirty.elapsed.as_secs_f64() * 1000.
        )
        .unwrap();
        // A new evaluator starts a distinct cache namespace in the next case.
        plan.get_mut(&17).unwrap().revision += 1;
    }
}

#[test]
fn ten_thousand_authored_nodes_native_point_add_reference() {
    // Same authored topology as the separate #1165 legacy reference:
    // 2000 Point producers, four Add consumers per point, X/Z fan-out.
    let mut graph = Graph::default();
    let mut wires = Vec::new();
    let mut roots = Vec::new();
    let mut numbers = Vec::new();
    let mut points = Vec::new();
    let mut affected = BTreeSet::new();
    for group in 0..2_000 {
        let id = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let xyz = [f64::from(group), 0., 10_000. + f64::from(group)];
        let node = graph.nodes.last_mut().unwrap();
        node.params.insert("x".into(), xyz[0]);
        node.params.insert("y".into(), xyz[1]);
        node.params.insert("z".into(), xyz[2]);
        let primary = PortRef::primary(id);
        let x = port(id, X_PORT);
        let z = port(id, Z_PORT);
        roots.push(primary);
        points.push((primary, xyz));
        numbers.extend([(x, xyz[0]), (z, xyz[2])]);
        if group == 0 {
            affected.insert(x);
        }
        for lane in 0..4 {
            let sink = graph.add(NodeKind::Add, [0.; 2]).unwrap();
            graph
                .nodes
                .last_mut()
                .unwrap()
                .params
                .insert("b".into(), f64::from(lane));
            let (from, value) = if lane < 2 { (x, xyz[0]) } else { (z, xyz[2]) };
            wires.push(Wire {
                from,
                to: sink,
                input: "a".into(),
            });
            let output = PortRef::primary(sink);
            roots.push(output);
            numbers.push((output, value + f64::from(lane)));
            if group == 0 && lane < 2 {
                affected.insert(output);
            }
        }
    }
    let edited = points[0].0;
    let mut project = PortProject::from_legacy(Project::new("native reference", graph)).unwrap();
    project.wires = wires;
    let mut changed = project.clone();
    changed
        .project
        .graph
        .node_mut(edited.node)
        .unwrap()
        .params
        .insert("x".into(), 100.);
    let plan_start = Instant::now();
    let plan = legacy_plan(&project, &BTreeMap::new());
    let changed_plan = legacy_plan(&changed, &BTreeMap::from([(edited.node, 1)]));
    let plan_elapsed = plan_start.elapsed();
    assert_eq!(plan.len(), 10_000);
    assert_eq!(project.wires.len(), 8_000);

    let verify = |result: &PortEvaluation, delta: f64| {
        assert!(!result.cancelled);
        assert_eq!(result.outputs.len(), 14_000);
        for &(endpoint, mut xyz) in &points {
            if endpoint == edited {
                xyz[0] += delta;
            }
            assert_eq!(
                result.outputs[&endpoint].as_ref().unwrap().as_ref(),
                &Tree::single(Value::Point(xyz))
            );
        }
        for &(endpoint, value) in &numbers {
            let expected = value
                + if affected.contains(&endpoint) {
                    delta
                } else {
                    0.
                };
            assert_eq!(
                result.outputs[&endpoint].as_ref().unwrap().as_ref(),
                &number(expected)
            );
        }
    };

    for workers in [1, 4] {
        let mut eval = NativePortEvaluator::default();
        eval.set_max_threads(workers);
        let kernel = LegacyAdapter::new(&project);
        let changed_kernel = LegacyAdapter::new(&changed);
        let rss_before = peak_rss_kib();
        let cold = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
        verify(&cold, 0.);
        assert_eq!((cold.computed_nodes, cold.computed_ports), (10_000, 14_000));
        assert_eq!(kernel.calls.lock().unwrap().len(), 10_000);
        assert!(
            kernel
                .calls
                .lock()
                .unwrap()
                .values()
                .all(|&calls| calls == 1)
        );
        let cold_weight = eval.cached_weight();

        let warm = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
        verify(&warm, 0.);
        assert_eq!((warm.computed_nodes, warm.cache_hits), (0, 14_000));
        assert_eq!(eval.cached_weight(), cold_weight);
        let dirty = eval
            .evaluate(&changed_plan, &roots, &changed_kernel, &|| false)
            .unwrap();
        verify(&dirty, 100.);
        assert_eq!((dirty.computed_nodes, dirty.computed_ports), (3, 5));
        assert_eq!(dirty.cache_hits, 13_995);
        assert_eq!(changed_kernel.calls.lock().unwrap().len(), 3);
        assert_eq!(changed_kernel.calls.lock().unwrap()[&edited.node], 1);
        assert_eq!(eval.cached_ports(), 14_000);
        assert_eq!(eval.cached_weight(), cold_weight);
        assert!(cold_weight <= MAX_TOTAL_WEIGHT);
        let rss_after = peak_rss_kib();
        use std::io::Write as _;
        writeln!(
            std::io::stderr(),
            "native_actual nodes=10000 ports=14000 workers={workers} \
plan_two_snapshots_ms={:.3} cold_ms={:.3} warm_ms={:.3} dirty_ms={:.3} \
cache_weight={cold_weight} rss_hwm_before_kib={rss_before:?} rss_hwm_after_kib={rss_after:?}",
            plan_elapsed.as_secs_f64() * 1000.,
            cold.elapsed.as_secs_f64() * 1000.,
            warm.elapsed.as_secs_f64() * 1000.,
            dirty.elapsed.as_secs_f64() * 1000.
        )
        .unwrap();
    }
}

struct GroupedContractKernel {
    mode: u8,
    requests: Mutex<Vec<(NodeId, Vec<PortId>)>>,
    shared_inputs: Mutex<Vec<Arc<Tree>>>,
}

impl GroupedContractKernel {
    fn new(mode: u8) -> Self {
        Self {
            mode,
            requests: Mutex::default(),
            shared_inputs: Mutex::default(),
        }
    }
}

fn grouped_number_tree() -> Tree {
    Tree {
        branches: BTreeMap::from([
            (vec![2, 3], vec![Value::Number(12.), Value::Number(-5.)]),
            (vec![9], Vec::new()),
        ]),
    }
}

fn grouped_point_tree() -> Tree {
    Tree {
        branches: BTreeMap::from([
            (vec![7, 8], vec![Value::Point([1., 2., 3.])]),
            (vec![11], Vec::new()),
        ]),
    }
}

impl Kernel for GroupedContractKernel {
    fn run(
        &self,
        id: NodeId,
        requests: &[&Request],
        _stop: &(dyn Fn() -> bool + Sync),
    ) -> BTreeMap<PortId, Result<Tree, String>> {
        self.requests
            .lock()
            .unwrap()
            .push((id, requests.iter().map(|request| request.port).collect()));
        if id == 10 {
            // One grouped call, intentionally in a different order than the
            // declarations and demands. Port 77 is not connected or requested.
            let mut lanes = vec![(77, Err("unconnected lane failed".into()))];
            if self.mode != 2 {
                lanes.push((4, Ok(grouped_number_tree())));
            }
            lanes.push((
                9,
                if self.mode == 1 {
                    Err("point lane failed".into())
                } else {
                    Ok(grouped_point_tree())
                },
            ));
            if self.mode == 3 {
                lanes.push((9, Ok(grouped_point_tree())));
            }
            return route_grouped_results(requests, lanes);
        }
        requests
            .iter()
            .map(|request| {
                assert_eq!(request.inputs.len(), 1);
                let input = &request.inputs[0];
                if input.source == port(10, 4) {
                    self.shared_inputs.lock().unwrap().push(input.tree.clone());
                }
                (request.port, Ok(input.tree.as_ref().clone()))
            })
            .collect()
    }
}

fn grouped_contract_plan() -> Plan {
    let typed = |kind, source| OutputSpec {
        kind,
        bindings: vec![Binding {
            input: "value".into(),
            source,
            kind,
        }],
    };
    BTreeMap::from([
        (
            10,
            node([
                (4, spec(vec![])),
                (
                    9,
                    OutputSpec {
                        kind: DataType::Point,
                        bindings: vec![],
                    },
                ),
                (77, spec(vec![])),
            ]),
        ),
        (
            20,
            node([
                (11, typed(DataType::Number, port(10, 4))),
                (42, typed(DataType::Point, port(10, 9))),
            ]),
        ),
        (30, node([(0, typed(DataType::Number, port(10, 4)))])),
    ])
}

#[test]
fn grouped_contract_routes_heterogeneous_trees_and_shares_fanout() {
    let plan = grouped_contract_plan();
    let kernel = GroupedContractKernel::new(0);
    let mut eval = NativePortEvaluator::default();
    let roots = [port(20, 42), port(30, 0), port(20, 11), port(20, 11)];
    let result = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
    assert_eq!(result.computed_nodes, 3);
    assert_eq!(result.outputs.len(), 5);
    assert_eq!(
        *kernel.requests.lock().unwrap(),
        vec![(10, vec![4, 9]), (20, vec![11, 42]), (30, vec![0])]
    );
    assert!(!result.outputs.contains_key(&port(10, 77)));
    for endpoint in [port(10, 4), port(20, 11), port(30, 0)] {
        assert_eq!(
            result.outputs[&endpoint].as_ref().unwrap().as_ref(),
            &grouped_number_tree()
        );
    }
    for endpoint in [port(10, 9), port(20, 42)] {
        assert_eq!(
            result.outputs[&endpoint].as_ref().unwrap().as_ref(),
            &grouped_point_tree()
        );
    }
    let shared = kernel.shared_inputs.lock().unwrap();
    assert_eq!(shared.len(), 2);
    let source = result.outputs[&port(10, 4)].as_ref().unwrap();
    assert!(shared.iter().all(|tree| Arc::ptr_eq(tree, source)));
    drop(shared);

    // Cold narrow demand: even a group that computes all lanes must publish
    // only the requested path. Duplicate roots do not duplicate invocation.
    let kernel = GroupedContractKernel::new(0);
    let mut eval = NativePortEvaluator::default();
    let root = port(20, 42);
    let result = eval
        .evaluate(&plan, &[root, root], &kernel, &|| false)
        .unwrap();
    assert_eq!(result.outputs.len(), 2);
    assert_eq!(
        *kernel.requests.lock().unwrap(),
        vec![(10, vec![9]), (20, vec![42])]
    );
    assert_eq!(eval.cached_ports(), 2);
}

#[test]
fn grouped_contract_keeps_siblings_on_explicit_missing_or_duplicate_lane() {
    let plan = grouped_contract_plan();
    let roots = [port(20, 11), port(20, 42), port(30, 0)];
    for (mode, failed, healthy, message) in [
        (1, 9, 4, "point lane failed"),
        (2, 4, 9, "grouped kernel omitted requested port 4"),
        (3, 9, 4, "grouped kernel returned duplicate port 9"),
    ] {
        let kernel = GroupedContractKernel::new(mode);
        let mut eval = NativePortEvaluator::default();
        let result = eval.evaluate(&plan, &roots, &kernel, &|| false).unwrap();
        assert_eq!(
            result.outputs[&port(10, failed)].as_ref().unwrap_err(),
            message
        );
        assert!(result.outputs[&port(10, healthy)].is_ok());
        assert!(!result.outputs.contains_key(&port(10, 77)));
        let failed_sink = if failed == 4 { 11 } else { 42 };
        let healthy_sink = if failed == 4 { 42 } else { 11 };
        assert!(result.outputs[&port(20, failed_sink)].is_err());
        assert!(result.outputs[&port(20, healthy_sink)].is_ok());
        assert_eq!(result.outputs[&port(30, 0)].is_err(), failed == 4);
        let calls = kernel.requests.lock().unwrap();
        assert_eq!(calls[0], (10, vec![4, 9]));
        assert_eq!(calls[1], (20, vec![healthy_sink]));
        assert_eq!(calls.len(), if failed == 4 { 2 } else { 3 });
    }
}

#[test]
fn reopened_v3_signed_wires_keep_unmatched_exact_paths_empty() {
    use crate::multi_port::{graph::PortGraph, list_item, native_file::NativePortProject};
    use crate::persistence::ports::native::{open_v3_read_only, save_copy};
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn evaluate(graph: &PortGraph, roots: &[PortRef]) -> PortEvaluation {
        super::signed_list_runtime::evaluate_signed_list_snapshot(graph, roots, &|| false)
            .expect("the read-only V3 document uses the supported signed-list subset")
    }

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let temp = std::env::temp_dir().join(format!(
        "nodes-v3-signed-route-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    fs::create_dir(&temp).unwrap();
    let scratch = Scratch(temp);
    let path = scratch.0.join("符号付き経路.morph");

    let tree = |first: &[f64], second: &[f64]| Tree {
        branches: [(vec![2, 7], first), (vec![9], second)]
            .into_iter()
            .map(|(path, values)| (path, values.iter().copied().map(Value::Number).collect()))
            .collect(),
    };
    let mut metadata = Graph::default();
    let values = metadata.add(NodeKind::Number, [0., 0.]).unwrap();
    let indices = metadata.add(NodeKind::Number, [0., 100.]).unwrap();
    let item = metadata.add(NodeKind::ListItem, [100., 0.]).unwrap();
    let left = metadata.add(NodeKind::Reroute, [200., 0.]).unwrap();
    let right = metadata.add(NodeKind::Reroute, [200., 100.]).unwrap();
    metadata
        .bake_node(values, &tree(&[10., 20., 30.], &[40., 50., 60.]))
        .unwrap();
    metadata
        .bake_node(
            indices,
            &Tree {
                branches: BTreeMap::from([
                    (vec![2, 7], vec![Value::Number(1.)]),
                    (vec![10], vec![Value::Number(1.)]),
                ]),
            },
        )
        .unwrap();
    let settings = &mut metadata.node_mut(item).unwrap().params;
    settings.insert("wrap".into(), 0.);
    let mut authored =
        NativePortProject::from_legacy(Project::new("符号付き経路", metadata)).unwrap();
    assert!(list_item::resize(&mut authored.graph, item, (0, 0), (1, 1)).unwrap());
    let minus = port(item, list_item::port_id(-1).unwrap());
    let plus = port(item, list_item::port_id(1).unwrap());
    authored
        .graph
        .connect(PortRef::primary(values), item, "list")
        .unwrap();
    authored
        .graph
        .connect(PortRef::primary(indices), item, "index")
        .unwrap();
    authored.graph.connect(minus, left, "value").unwrap();
    authored.graph.connect(plus, right, "value").unwrap();
    save_copy(&path, &authored).unwrap();
    let source = fs::read(&path).unwrap();
    drop(authored);

    let mut reopened = open_v3_read_only(&path).unwrap();
    let left_root = PortRef::primary(left);
    let right_root = PortRef::primary(right);
    let expected = |value| Tree {
        branches: BTreeMap::from([
            (vec![2, 7], vec![Value::Number(value)]),
            (vec![9], vec![]),
            (vec![10], vec![]),
        ]),
    };
    let expected_left = expected(10.);
    let expected_right = expected(30.);
    let left_only = evaluate(&reopened.graph, &[left_root]);
    assert_eq!(
        left_only.outputs[&left_root].as_ref().unwrap().as_ref(),
        &expected_left
    );
    assert!(left_only.outputs.contains_key(&minus));
    assert!(!left_only.outputs.contains_key(&plus));
    assert!(!left_only.outputs.contains_key(&right_root));

    let both = evaluate(&reopened.graph, &[left_root, right_root]);
    for (endpoint, expected) in [
        (minus, &expected_left),
        (left_root, &expected_left),
        (plus, &expected_right),
        (right_root, &expected_right),
    ] {
        assert_eq!(
            both.outputs[&endpoint].as_ref().unwrap().as_ref(),
            expected,
            "{endpoint:?}"
        );
    }
    assert!(!both.outputs.contains_key(&PortRef::primary(item)));

    // A separate saved/reopened copy changes only the right source endpoint.
    assert!(
        reopened
            .graph
            .reconnect(plus, minus, right, "value")
            .unwrap()
    );
    let rewired_path = scratch.0.join("配線変更.morph");
    save_copy(&rewired_path, &reopened).unwrap();
    let rewired_bytes = fs::read(&rewired_path).unwrap();
    drop(reopened);
    let rewired = open_v3_read_only(&rewired_path).unwrap();
    let result = evaluate(&rewired.graph, &[right_root]);
    assert_eq!(
        result.outputs[&right_root].as_ref().unwrap().as_ref(),
        &expected_left
    );
    assert!(result.outputs.contains_key(&minus));
    assert!(!result.outputs.contains_key(&plus));
    assert_eq!(fs::read(&path).unwrap(), source);
    assert_eq!(fs::read(&rewired_path).unwrap(), rewired_bytes);
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 2);
}
