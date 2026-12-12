//! #1416: seeded random multi-output graph fuzz (no extra dependencies).
//!
//! Part A drives the tagged `PortProject` document through `PortSession`
//! (rewire, disconnect, Undo/Redo, node add/delete, parameter edits and
//! save/load) and compares a long-lived `PortEvaluator` with fresh, reloaded,
//! concurrent and literal scalar oracle evaluations after every edit.
//! Part B drives the demand-directed `NativePortEvaluator` with a synthetic
//! grouped kernel and compares incremental, single/multi-threaded and fresh
//! evaluation with an independent recursive oracle.
//!
//! A failing case prints its seed and step; rerun one seed with
//! `NODES_FUZZ_SEED=<seed> cargo test --test multi_output_fuzz_1416`.

use nodes::engine::port_eval::{
    Binding, Kernel, NativePortEvaluator, NodePlan, OutputSpec, Plan, PortEvaluation as Native,
    PortValue, Request,
};
use nodes::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};
use nodes::multi_port::graph::PortGraph;
use nodes::multi_port::session::PortSession;
use nodes::multi_port::{PortEvaluation, PortEvaluator, PortId, PortProject, PortRef, Wire};
use nodes::multi_port::{X_PORT, Y_PORT, Z_PORT, declared_outputs};
use nodes::persistence::Project;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A cancellation callback that turns true after `polls` checks, so a run
/// can stop anywhere: during lowering, scheduling, a kernel batch or commit.
fn cancel_after(polls: usize) -> impl Fn() -> bool + Sync {
    let seen = AtomicUsize::new(0);
    move || seen.fetch_add(1, Ordering::Relaxed) >= polls
}

/// SplitMix64: tiny, well-distributed, reproducible on every platform.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
    fn small(&mut self) -> f64 {
        // Halves in [-8, 8]: exact in binary, products stay finite.
        (self.below(33) as f64 - 16.) / 2.
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        (!items.is_empty()).then(|| &items[self.below(items.len())])
    }
}

/// `NODES_FUZZ_SEED=<n>` replays one seed; `NODES_FUZZ_SEEDS=<n>` runs 0..n
/// for a longer local soak. CI uses the small default range.
fn seeds(default: std::ops::Range<u64>) -> Vec<u64> {
    let var = |name| {
        std::env::var(name)
            .ok()
            .map(|v: String| v.parse::<u64>().unwrap())
    };
    match (var("NODES_FUZZ_SEED"), var("NODES_FUZZ_SEEDS")) {
        (Some(seed), _) => vec![seed],
        (None, Some(count)) => (0..count).collect(),
        (None, None) => default.collect(),
    }
}

// ---------------------------------------------------------------------------
// Part A: tagged document, session history and the legacy-lowering evaluator.
// ---------------------------------------------------------------------------

const KINDS: &[NodeKind] = &[
    NodeKind::Number,
    NodeKind::Number,
    NodeKind::Point,
    NodeKind::Point,
    NodeKind::Point,
    NodeKind::Add,
    NodeKind::Subtract,
    NodeKind::Multiply,
    NodeKind::Reroute,
    NodeKind::Series,
    NodeKind::SetDispatch,
];

fn randomize_params(graph: &mut Graph, id: NodeId, rng: &mut Rng) {
    let node = graph.node_mut(id).unwrap();
    let keys: Vec<_> = node
        .kind
        .spec()
        .inputs
        .iter()
        .filter(|input| input.kind == DataType::Number)
        .map(|input| input.key)
        .collect();
    for key in keys {
        let value = match (node.kind, key) {
            (NodeKind::Series, "count") => rng.below(4) as f64,
            (NodeKind::SetDispatch, _) => continue,
            _ => rng.small(),
        };
        node.params.insert(key.into(), value);
    }
}

fn add_node(doc: &mut PortProject, rng: &mut Rng) -> NodeId {
    let kind = *rng.pick(KINDS).unwrap();
    let graph = &mut doc.project.graph;
    let id = graph.add(kind, [0., 0.]).unwrap();
    randomize_params(graph, id, rng);
    id
}

/// Every declared output (primary and secondary) of nodes created before
/// `limit`, optionally restricted to ones a target input type accepts.
fn sources(doc: &PortProject, limit: Option<NodeId>, accepts: DataType) -> Vec<PortRef> {
    doc.project
        .graph
        .nodes
        .iter()
        .filter(|node| limit.is_none_or(|limit| node.id < limit))
        .flat_map(|node| {
            declared_outputs(node.kind)
                .into_iter()
                .filter(|port| accepts.accepts(port.kind))
                .map(|port| PortRef {
                    node: node.id,
                    port: port.id,
                })
        })
        .collect()
}

fn inputs(doc: &PortProject, id: NodeId) -> Vec<(&'static str, DataType)> {
    let node = doc.project.graph.node(id).unwrap();
    // Number nodes stay pure sources so the scalar oracle remains literal.
    if node.kind == NodeKind::Number {
        return Vec::new();
    }
    node.kind
        .spec()
        .inputs
        .iter()
        .map(|input| (input.key, input.kind))
        .collect()
}

/// Pass-through and Dispatch nodes are only interesting when connected.
fn wire_chance(doc: &PortProject, id: NodeId, percent: u64) -> u64 {
    match doc.project.graph.node(id).unwrap().kind {
        NodeKind::Reroute | NodeKind::SetDispatch => 100,
        _ => percent,
    }
}

fn wire_randomly(doc: &mut PortProject, id: NodeId, rng: &mut Rng, percent: u64) {
    let percent = wire_chance(doc, id, percent);
    for (key, kind) in inputs(doc, id) {
        if !rng.chance(percent) {
            continue;
        }
        // Lower IDs only: acyclic by construction (cycles are tested as edits).
        if let Some(&from) = rng.pick(&sources(doc, Some(id), kind)) {
            let _ = doc.connect(from, id, key);
        }
    }
}

/// Returns the document and whether its IDs keep the stable adapter namespace.
/// Wires go straight into the envelope (one validation at the end) so large
/// documents build in linear-ish time; sources favour recent nodes so long
/// dependency chains and wide fan-out both occur.
fn build_document(rng: &mut Rng, count: usize) -> (PortProject, bool) {
    let mut graph = Graph::default();
    let variant = rng.below(5);
    match variant {
        // Large authored IDs force the sequential (unstable) adapter namespace.
        0 => graph.next_id = 1 << 62,
        1 => graph.next_id = 1_000 + rng.below(1_000) as NodeId,
        _ => {}
    }
    let mut doc = PortProject::from_legacy(Project::new("#1416 fuzz", graph)).unwrap();
    let mut made: Vec<(NodeId, NodeKind)> = Vec::new();
    for _ in 0..count {
        let id = add_node(&mut doc, rng);
        let percent = wire_chance(&doc, id, 70);
        for (key, kind) in inputs(&doc, id) {
            let pool = if rng.chance(80) {
                &made[made.len().saturating_sub(24)..]
            } else {
                &made[..]
            };
            if !rng.chance(percent) || pool.is_empty() {
                continue;
            }
            let (source, source_kind) = *rng.pick(pool).unwrap();
            let ports: Vec<_> = declared_outputs(source_kind)
                .into_iter()
                .filter(|port| kind.accepts(port.kind))
                .collect();
            if let Some(port) = rng.pick(&ports) {
                doc.wires.push(Wire {
                    from: PortRef {
                        node: source,
                        port: port.id,
                    },
                    to: id,
                    input: key.into(),
                });
            }
        }
        made.push((id, doc.project.graph.node(id).unwrap().kind));
    }
    doc.validate().unwrap();
    if variant == 2 {
        // Small IDs, but an allocator just below the transient adapter
        // namespace: the number of demanded secondary ports flips lowering
        // between stable and sequential adapter IDs from edit to edit.
        doc.project.graph.next_id = (1 << 63) - 2 - rng.below(6) as NodeId;
    }
    (doc, !matches!(variant, 0 | 2))
}

fn canonical(outputs: &BTreeMap<PortRef, Result<Tree, String>>) -> String {
    format!("{outputs:?}")
}

fn scalar_oracle(doc: &PortProject) -> BTreeMap<PortRef, f64> {
    fn value(
        doc: &PortProject,
        endpoint: PortRef,
        memo: &mut BTreeMap<PortRef, Option<f64>>,
    ) -> Option<f64> {
        if let Some(&known) = memo.get(&endpoint) {
            return known;
        }
        let node = doc.project.graph.node(endpoint.node).unwrap();
        let mut input = |key: &str| -> Option<f64> {
            match doc.wires.iter().find(|w| w.to == node.id && w.input == key) {
                // Wired numbers outside the declared range are input errors.
                Some(wire) => value(doc, wire.from, memo).filter(|v| {
                    let spec = node.kind.spec().inputs.iter().find(|i| i.key == key);
                    spec.is_some_and(|spec| (spec.min..=spec.max).contains(v))
                }),
                None => node.params.get(key).copied(),
            }
        };
        let result = match (node.kind, endpoint.port) {
            (NodeKind::Number, 0) => node.params.get("value").copied(),
            (NodeKind::Point, port @ (X_PORT | Y_PORT | Z_PORT)) => {
                // Any list-valued coordinate turns X/Y/Z into lists as well.
                let xyz = [input("x"), input("y"), input("z")];
                xyz.iter().all(Option::is_some).then_some(())?;
                xyz[port as usize - 1]
            }
            (NodeKind::Add, 0) => Some(input("a")? + input("b")?),
            (NodeKind::Subtract, 0) => Some(input("a")? - input("b")?),
            (NodeKind::Multiply, 0) => Some(input("a")? * input("b")?),
            // Points, lists, Dispatch and pass-through values are outside
            // this literal scalar oracle; they are still checked differentially.
            _ => None,
        };
        memo.insert(endpoint, result);
        result
    }
    let mut memo = BTreeMap::new();
    for node in &doc.project.graph.nodes {
        for port in declared_outputs(node.kind) {
            value(
                doc,
                PortRef {
                    node: node.id,
                    port: port.id,
                },
                &mut memo,
            );
        }
    }
    memo.into_iter()
        .filter_map(|(endpoint, value)| Some((endpoint, value?)))
        .collect()
}

fn fresh(doc: &PortProject, requested: &[PortRef], threads: usize) -> PortEvaluation {
    let mut engine = PortEvaluator::default();
    engine.set_max_threads(threads);
    engine.evaluate_safe(doc, requested, &|| false).unwrap()
}

struct DocCheck<'a> {
    requested: &'a [PortRef],
    /// Nodes whose parameters alone changed since the last check, when that
    /// was the only change (an empty set means nothing changed at all).
    dirty: Option<BTreeSet<NodeId>>,
    stable_ids: bool,
    concurrent: bool,
    context: &'a str,
}

/// Upper bound on lowered nodes an incremental run may compute after a
/// parameter-only edit: authored nodes downstream of the edit plus their
/// demanded coordinate/Dispatch adapters.
fn recompute_bound(doc: &PortProject, requested: &[PortRef], dirty: &BTreeSet<NodeId>) -> usize {
    let mut reached = dirty.clone();
    loop {
        let before = reached.len();
        for wire in &doc.wires {
            if reached.contains(&wire.from.node) {
                reached.insert(wire.to);
            }
        }
        if reached.len() == before {
            break;
        }
    }
    let adapters: BTreeSet<_> = doc
        .wires
        .iter()
        .map(|wire| wire.from)
        .chain(requested.iter().copied())
        .filter(|endpoint| endpoint.port != 0 && reached.contains(&endpoint.node))
        .collect();
    reached.len() + adapters.len()
}

/// Returns the canonical reference outputs for this document and request.
fn check_document(
    doc: &PortProject,
    warm: &mut PortEvaluator,
    rng: &mut Rng,
    check: DocCheck,
) -> String {
    let DocCheck {
        requested, context, ..
    } = check;
    let expected = fresh(doc, requested, 1);
    assert!(!expected.cancelled, "{context}");
    let reference = canonical(&expected.outputs);

    if rng.chance(20) {
        // An abandoned run must leave no partial results behind.
        let stop = cancel_after(rng.below(400));
        let partial = warm.evaluate_safe(doc, requested, &stop).unwrap();
        if !partial.cancelled {
            assert_eq!(
                canonical(&partial.outputs),
                reference,
                "{context}: uncancelled"
            );
        }
    }
    let first = warm.evaluate_safe(doc, requested, &|| false).unwrap();
    assert_eq!(
        canonical(&first.outputs),
        reference,
        "{context}: incremental differs from a fresh evaluation"
    );
    if let Some(dirty) = &check.dirty {
        let bound = recompute_bound(doc, requested, dirty);
        assert!(
            first.computed <= bound,
            "{context}: computed {} nodes after editing {dirty:?} (bound {bound})",
            first.computed
        );
    }
    let second = warm.evaluate_safe(doc, requested, &|| false).unwrap();
    assert_eq!(canonical(&second.outputs), reference, "{context}: rerun");
    assert_eq!(second.computed, 0, "{context}: unchanged rerun recomputed");
    if check.stable_ids && !requested.is_empty() {
        // Requesting fewer outputs must neither recompute nor change values.
        let subset: Vec<_> = requested
            .iter()
            .copied()
            .filter(|_| rng.chance(50))
            .collect();
        let fewer = warm.evaluate_safe(doc, &subset, &|| false).unwrap();
        let alone = fresh(doc, &subset, 2);
        assert_eq!(
            canonical(&fewer.outputs),
            canonical(&alone.outputs),
            "{context}"
        );
        assert_eq!(fewer.computed, 0, "{context}: subset {subset:?} recomputed");
        let restored = warm.evaluate_safe(doc, requested, &|| false).unwrap();
        assert_eq!(
            canonical(&restored.outputs),
            reference,
            "{context}: restore"
        );
    }

    let bytes = doc.encode().unwrap();
    let reopened = PortProject::decode(&bytes).unwrap();
    assert_eq!(&reopened, doc, "{context}: save/load changed the document");
    assert_eq!(reopened.encode().unwrap(), bytes, "{context}: re-encode");
    let reloaded = fresh(&reopened, requested, 4);
    assert_eq!(canonical(&reloaded.outputs), reference, "{context}: reload");

    if check.concurrent {
        let results: Vec<String> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..3)
                .map(|lane| {
                    scope.spawn(move || canonical(&fresh(doc, requested, 1 + lane).outputs))
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for result in results {
            assert_eq!(result, reference, "{context}: concurrent evaluation");
        }
    }

    for (endpoint, value) in scalar_oracle(doc) {
        if let Some(Ok(tree)) = expected.outputs.get(&endpoint) {
            assert_eq!(
                tree,
                &Tree::single(Value::Number(value)),
                "{context}: oracle mismatch at {endpoint:?}"
            );
        } else if requested.contains(&endpoint) || endpoint.port == 0 {
            panic!(
                "{context}: scalar endpoint {endpoint:?} = {value} but got {:?}",
                expected.outputs.get(&endpoint)
            );
        }
    }
    reference
}

fn wire_edit(session: &mut PortSession, rng: &mut Rng, context: &str) {
    let doc = session.document().clone();
    let Some(&target) = rng.pick(
        &doc.project
            .graph
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>(),
    ) else {
        return;
    };
    let Some(&(key, kind)) = rng.pick(&inputs(&doc, target)) else {
        return;
    };
    let current = doc
        .wires
        .iter()
        .find(|wire| wire.to == target && wire.input == key)
        .map(|wire| wire.from);
    // Mostly acyclic rewires; sometimes any source, which may form a cycle.
    let limit = (!rng.chance(15)).then_some(target);
    let next = if rng.chance(20) {
        None
    } else {
        rng.pick(&sources(&doc, limit, kind)).copied()
    };
    let before = session.encoded().to_vec();
    let result = match next {
        Some(from) if rng.chance(50) => session
            .begin_wire(from)
            .and_then(|gesture| session.finish_wire(gesture, target, key)),
        _ => {
            let lease = session.lease();
            session.replace_input_wire(&lease, current, next, target, key)
        }
    };
    if result.is_err() || result == Ok(false) {
        assert_eq!(session.encoded(), &before[..], "{context}: rejected edit");
    }
}

/// Returns the edited node when the edit only changed parameters.
fn structural_edit(session: &mut PortSession, rng: &mut Rng, context: &str) -> Option<NodeId> {
    let mut dirty = None;
    let mut doc = session.document().clone();
    let ids: Vec<_> = doc.project.graph.nodes.iter().map(|n| n.id).collect();
    match rng.below(3) {
        0 if ids.len() > 2 => {
            let doomed: BTreeSet<_> = (0..1 + rng.below(2))
                .filter_map(|_| rng.pick(&ids).copied())
                .collect();
            // The native port graph's deletion must agree with a literal
            // removal of the nodes and every incident wire.
            let mut native = PortGraph::try_from(&doc)
                .unwrap_or_else(|e| panic!("{context}: valid document rejected: {e:?}"));
            assert!(native.remove_nodes(&doomed).unwrap(), "{context}");
            doc.project.graph.remove_nodes_checked(&doomed).unwrap();
            doc.wires
                .retain(|w| !doomed.contains(&w.from.node) && !doomed.contains(&w.to));
            let parts = native.into_parts();
            assert_eq!(parts.metadata, doc.project.graph, "{context}: deletion");
            assert_eq!(parts.wires, doc.wires, "{context}: deleted wires");
        }
        1 => {
            let id = add_node(&mut doc, rng);
            wire_randomly(&mut doc, id, rng, 60);
            // Fan out from any of the new node's outputs into older inputs.
            let outputs = sources(&doc, Some(id + 1), DataType::Any);
            let outputs: Vec<_> = outputs.into_iter().filter(|p| p.node == id).collect();
            for &other in &ids {
                if !rng.chance(15) {
                    continue;
                }
                let Some(&(key, _)) = rng.pick(&inputs(&doc, other)) else {
                    continue;
                };
                if let Some(&from) = rng.pick(&outputs) {
                    let _ = doc.connect(from, other, key);
                }
            }
        }
        _ => {
            if let Some(&id) = rng.pick(&ids) {
                randomize_params(&mut doc.project.graph, id, rng);
                dirty = Some(id);
            }
        }
    }
    let bytes = doc.encode().unwrap_or_else(|e| panic!("{context}: {e}"));
    session.reopen_tagged(&bytes).unwrap();
    dirty
}

fn run_document_seed(seed: u64, size: std::ops::Range<usize>, steps: usize) {
    let mut rng = Rng(seed);
    let count = size.start + rng.below(size.len());
    let (doc, stable_ids) = build_document(&mut rng, count);
    let mut session = PortSession::open_tagged(&doc.encode().unwrap()).unwrap();
    let mut warm = PortEvaluator::default();
    warm.set_max_threads(1 + rng.below(4));
    let mut requested: Vec<PortRef> = Vec::new();
    // Every (document bytes, request) seen so far and its outputs: Undo,
    // Redo and restoring an earlier snapshot must reproduce them exactly.
    let mut seen: BTreeMap<(Vec<u8>, Vec<PortRef>), String> = BTreeMap::new();
    let mut snapshots: Vec<Vec<u8>> = Vec::new();
    for step in 0..steps {
        let context = format!("seed {seed} step {step}");
        let mut dirty = (step > 0).then(BTreeSet::new);
        match rng.below(10) {
            0..=3 => {
                wire_edit(&mut session, &mut rng, &context);
                dirty = None;
            }
            4 => {
                let doc = session.document();
                let secondary: Vec<_> = sources(doc, None, DataType::Any)
                    .into_iter()
                    .filter(|p| p.port != 0)
                    .collect();
                if let Some(&from) = rng.pick(&secondary) {
                    let lease = session.lease();
                    session.disconnect_output(&lease, from).unwrap();
                }
                dirty = None;
            }
            5 => {
                session.undo().unwrap();
                dirty = None;
            }
            6 => {
                session.redo().unwrap();
                dirty = None;
            }
            7 | 8 => match structural_edit(&mut session, &mut rng, &context) {
                Some(id) => {
                    if let Some(dirty) = dirty.as_mut() {
                        dirty.insert(id);
                    }
                }
                None => dirty = None,
            },
            // Save and reopen: unchanged contents keep every cache entry.
            9 if snapshots.is_empty() || rng.chance(50) => {
                let bytes = session.encoded().to_vec();
                session.reopen_tagged(&bytes).unwrap();
            }
            // Reopen an earlier saved state (e.g. undoing a node deletion).
            _ => {
                let bytes = rng.pick(&snapshots).unwrap().clone();
                session.reopen_tagged(&bytes).unwrap();
                dirty = None;
            }
        }
        snapshots.push(session.encoded().to_vec());
        let doc = session.document();
        let endpoints = sources(doc, None, DataType::Any);
        if rng.chance(30) || !requested.iter().all(|r| endpoints.contains(r)) {
            requested = endpoints.into_iter().filter(|_| rng.chance(15)).collect();
            dirty = None;
        }
        let check = DocCheck {
            requested: &requested,
            dirty,
            stable_ids,
            concurrent: step % 8 == 7,
            context: &context,
        };
        let reference = check_document(doc, &mut warm, &mut rng, check);
        let key = (session.encoded().to_vec(), requested.clone());
        if let Some(earlier) = seen.insert(key, reference.clone()) {
            assert_eq!(earlier, reference, "{context}: same state, other outputs");
        }
    }
}

#[test]
fn random_multi_output_documents_are_deterministic_and_incremental() {
    for seed in seeds(0..40) {
        run_document_seed(seed, 6..24, 24);
    }
}

/// One larger document (about a thousand nodes) with fewer edits.
#[test]
fn large_random_multi_output_document_stays_incremental() {
    for seed in seeds(1416..1417) {
        run_document_seed(seed, 900..1100, 8);
    }
}

// ---------------------------------------------------------------------------
// Part B: NativePortEvaluator with a synthetic grouped multi-output kernel.
// ---------------------------------------------------------------------------

const MODULUS: i64 = 1_000_003;

/// The evaluated plan is the model itself, plus each node's local value (the
/// state its revision stands for). IDs and revisions are never reused.
#[derive(Default)]
struct Model {
    plan: Plan,
    locals: BTreeMap<NodeId, i64>,
    next_id: NodeId,
    next_revision: u64,
}

fn number_spec(bindings: Vec<Binding>) -> OutputSpec {
    OutputSpec {
        kind: DataType::Number,
        bindings,
    }
}

impl Model {
    fn endpoints(&self, below: Option<NodeId>) -> Vec<PortRef> {
        let nodes = self.plan.iter();
        nodes
            .filter(|(id, _)| below.is_none_or(|below| **id < below))
            .flat_map(|(&node, n)| n.outputs.keys().map(move |&port| PortRef { node, port }))
            .collect()
    }

    /// Up to three ordered bindings to older endpoints (fan-out from any
    /// port, repeated input names and repeated sources included).
    fn random_spec(&self, below: NodeId, rng: &mut Rng) -> OutputSpec {
        let sources = self.endpoints(Some(below));
        let mut bindings = Vec::new();
        for _ in 0..rng.below(4) {
            if let Some(&source) = rng.pick(&sources) {
                let input = ["a", "b", "a"][rng.below(3)].to_owned();
                let kind = DataType::Number;
                bindings.push(Binding {
                    input,
                    source,
                    kind,
                });
            }
        }
        number_spec(bindings)
    }

    fn bump(&mut self, id: NodeId, rng: &mut Rng) {
        self.next_revision += 1;
        self.plan.get_mut(&id).unwrap().revision = self.next_revision;
        self.locals.insert(id, rng.below(200) as i64 - 20);
    }

    fn add(&mut self, rng: &mut Rng) {
        let id = self.next_id;
        self.next_id += 1;
        let mut outputs = BTreeMap::new();
        for port in 0..4 {
            if port == 0 || rng.chance(50) {
                outputs.insert(port, self.random_spec(id, rng));
            }
        }
        let disabled = rng.chance(5);
        let node = NodePlan {
            revision: 0,
            disabled,
            outputs,
        };
        self.plan.insert(id, node);
        self.bump(id, rng);
    }

    fn drop_references(&mut self, gone: impl Fn(PortRef) -> bool) {
        for spec in self.plan.values_mut().flat_map(|n| n.outputs.values_mut()) {
            spec.bindings.retain(|binding| !gone(binding.source));
        }
    }

    fn downstream(&self, roots: &BTreeSet<NodeId>) -> BTreeSet<NodeId> {
        let mut reached = roots.clone();
        // Bindings only point to older IDs, so one ascending pass suffices.
        for (&id, node) in &self.plan {
            let mut bindings = node.outputs.values().flat_map(|spec| &spec.bindings);
            if bindings.any(|binding| reached.contains(&binding.source.node)) {
                reached.insert(id);
            }
        }
        reached
    }
}

fn sum(tree: &Tree) -> i64 {
    let values = tree.branches.values().flatten();
    values
        .map(|value| value.number().unwrap() as i64)
        .fold(0, |acc, v| (acc + v).rem_euclid(MODULUS))
}

/// The value one port computes from its local state and resolved inputs.
fn port_value(node: NodeId, local: i64, port: PortId, inputs: &[i64]) -> Result<Tree, String> {
    if port == 1 && local.rem_euclid(11) == 0 {
        return Err(format!("deterministic failure at {node}"));
    }
    let mut acc = (local * (port as i64 + 1)).rem_euclid(MODULUS);
    for (index, value) in inputs.iter().enumerate() {
        acc = (acc + (index as i64 + 2) * value).rem_euclid(MODULUS);
    }
    // Port 2 publishes a two-item list so sums cover non-singleton trees.
    let items = if port == 2 { vec![acc, 2] } else { vec![acc] };
    let items = items.into_iter().map(|v| Value::Number(v as f64)).collect();
    Ok(Tree {
        branches: BTreeMap::from([(vec![0, port], items)]),
    })
}

/// One grouped call per node computes every demanded port of that node.
struct FuzzKernel<'a> {
    locals: &'a BTreeMap<NodeId, i64>,
    calls: Mutex<Vec<NodeId>>,
}

impl Kernel for FuzzKernel<'_> {
    fn run(
        &self,
        node: NodeId,
        requests: &[&Request],
        _stop: &(dyn Fn() -> bool + Sync),
    ) -> BTreeMap<PortId, Result<Tree, String>> {
        self.calls.lock().unwrap().push(node);
        let local = self.locals[&node];
        let result = |request: &&Request| {
            let inputs: Vec<_> = request.inputs.iter().map(|i| sum(&i.tree)).collect();
            (request.port, port_value(node, local, request.port, &inputs))
        };
        requests.iter().map(result).collect()
    }
    fn parallel_safe(&self, _node: NodeId) -> bool {
        true
    }
}

/// Independent recursive oracle of the documented demand/error contract:
/// all visited endpoints, disabled nodes publish an empty tree, and the first
/// failing binding (in order) names the upstream error.
fn native_oracle(model: &Model, requested: &[PortRef]) -> String {
    type Out = BTreeMap<PortRef, Result<Tree, String>>;
    fn visit(model: &Model, endpoint: PortRef, out: &mut Out) -> Result<Tree, String> {
        if let Some(known) = out.get(&endpoint) {
            return known.clone();
        }
        let node = &model.plan[&endpoint.node];
        let mut values = Vec::new();
        let mut error = None;
        if !node.disabled {
            for binding in &node.outputs[&endpoint.port].bindings {
                let (input, source) = (&binding.input, binding.source);
                match visit(model, source, out) {
                    Ok(tree) => values.push(sum(&tree)),
                    Err(_) if error.is_none() => {
                        let at = format!("{input} from {}:{}", source.node, source.port);
                        error = Some(format!("upstream error at input {at}"));
                    }
                    Err(_) => {}
                }
            }
        }
        let local = model.locals[&endpoint.node];
        let value = match error {
            _ if node.disabled => Ok(Tree::default()),
            Some(error) => Err(error),
            None => port_value(endpoint.node, local, endpoint.port, &values),
        };
        out.insert(endpoint, value.clone());
        value
    }
    let mut out = Out::new();
    for &endpoint in requested {
        let _ = visit(model, endpoint, &mut out);
    }
    format!("{out:?}")
}

fn native_canonical(outputs: &BTreeMap<PortRef, PortValue>) -> String {
    let plain: BTreeMap<_, _> = outputs
        .iter()
        .map(|(k, v)| (*k, v.as_deref().cloned().map_err(Clone::clone)))
        .collect();
    format!("{plain:?}")
}

/// One random edit; returns the nodes whose revision alone changed when that
/// was the only change, so recomputation must stay downstream of them.
fn native_edit(
    model: &mut Model,
    warm: &mut NativePortEvaluator,
    requested: &mut Vec<PortRef>,
    rng: &mut Rng,
) -> Option<BTreeSet<NodeId>> {
    let ids: Vec<_> = model.plan.keys().copied().collect();
    let id = *rng.pick(&ids).unwrap();
    match rng.below(9) {
        0 | 1 => {
            let edited: BTreeSet<_> = (0..1 + rng.below(3))
                .map(|_| *rng.pick(&ids).unwrap())
                .collect();
            for &id in &edited {
                model.bump(id, rng);
            }
            return Some(edited);
        }
        2 => {
            // Rewire one port, including fan-out from secondary ports.
            let spec = model.random_spec(id, rng);
            let node = model.plan.get_mut(&id).unwrap();
            let ports: Vec<_> = node.outputs.keys().copied().collect();
            node.outputs.insert(*rng.pick(&ports).unwrap(), spec);
        }
        3 => {
            let node = model.plan.get_mut(&id).unwrap();
            node.disabled = !node.disabled;
        }
        4 if ids.len() > 3 => {
            model.plan.remove(&id);
            model.drop_references(|source| source.node == id);
            requested.retain(|endpoint| endpoint.node != id);
        }
        5 => {
            // Add or remove one secondary output port of an existing node.
            let port = 1 + rng.below(3) as PortId;
            let spec = model.random_spec(id, rng);
            let outputs = &mut model.plan.get_mut(&id).unwrap().outputs;
            if outputs.remove(&port).is_none() {
                outputs.insert(port, spec);
            } else {
                let gone = PortRef { node: id, port };
                model.drop_references(|source| source == gone);
                requested.retain(|endpoint| *endpoint != gone);
            }
        }
        6 => model.add(rng),
        // Dropping cache entries must never change results.
        7 => match rng.below(3) {
            0 => warm.invalidate_node(id),
            1 => warm.invalidate_port(*rng.pick(&model.endpoints(None)).unwrap()),
            _ => warm.clear(),
        },
        _ => return Some(BTreeSet::new()),
    }
    None
}

fn native_run(
    engine: &mut NativePortEvaluator,
    model: &Model,
    requested: &[PortRef],
    cancel: &(dyn Fn() -> bool + Sync),
) -> (Native, Vec<NodeId>) {
    let kernel = FuzzKernel {
        locals: &model.locals,
        calls: Mutex::default(),
    };
    let result = engine.evaluate(&model.plan, requested, &kernel, cancel);
    (result.unwrap(), kernel.calls.into_inner().unwrap())
}

fn run_native_seed(seed: u64) {
    let mut rng = Rng(seed ^ 0x1416_0000);
    let mut model = Model::default();
    for _ in 0..8 + rng.below(40) {
        model.add(&mut rng);
    }
    let mut warm = NativePortEvaluator::default();
    warm.set_max_threads([1, 1, 2, 4][rng.below(4)]);
    let mut requested = Vec::new();
    for step in 0..30 {
        let context = format!("native seed {seed} step {step}");
        let mut dirty = native_edit(&mut model, &mut warm, &mut requested, &mut rng);
        if step == 0 || requested.is_empty() || rng.chance(30) {
            let endpoints = model.endpoints(None);
            requested = (0..1 + rng.below(6))
                .filter_map(|_| rng.pick(&endpoints).copied())
                .collect();
            dirty = None;
        }
        let oracle = native_oracle(&model, &requested);

        if rng.chance(20) {
            // A cancelled run must not commit, so the checks below still hold.
            let stop = cancel_after(rng.below(300));
            let (partial, _) = native_run(&mut warm, &model, &requested, &stop);
            if !partial.cancelled {
                assert_eq!(native_canonical(&partial.outputs), oracle, "{context}");
                dirty = None;
            }
        }
        let (incremental, calls) = native_run(&mut warm, &model, &requested, &|| false);
        assert_eq!(native_canonical(&incremental.outputs), oracle, "{context}");
        let unique: BTreeSet<_> = calls.iter().copied().collect();
        assert_eq!(unique.len(), calls.len(), "{context}: node ran twice");
        if let Some(dirty) = dirty {
            let allowed = model.downstream(&dirty);
            assert!(
                unique.is_subset(&allowed),
                "{context}: recomputed {unique:?} outside downstream {allowed:?}"
            );
        }

        // Scoped worker threads per batch are costly on loaded CI runners,
        // so the eight-lane comparison runs on every fourth step only.
        for threads in [1].into_iter().chain((step % 4 == 3).then_some(8)) {
            let mut fresh = NativePortEvaluator::default();
            fresh.set_max_threads(threads);
            let (full, _) = native_run(&mut fresh, &model, &requested, &|| false);
            let lanes = format!("{context}: fresh with {threads} threads");
            assert_eq!(native_canonical(&full.outputs), oracle, "{lanes}");
        }

        let (again, _) = native_run(&mut warm, &model, &requested, &|| false);
        assert_eq!(native_canonical(&again.outputs), oracle, "{context}: rerun");
        assert_eq!(again.computed_nodes, 0, "{context}: unchanged rerun");
        assert_eq!(again.cache_hits, again.outputs.len(), "{context}: hits");

        // Demanding a subset reuses retained entries and computes nothing.
        let subset: Vec<_> = requested
            .iter()
            .copied()
            .filter(|_| rng.chance(50))
            .collect();
        let (fewer, _) = native_run(&mut warm, &model, &subset, &|| false);
        let expected = native_oracle(&model, &subset);
        assert_eq!(
            native_canonical(&fewer.outputs),
            expected,
            "{context}: subset"
        );
        assert_eq!(fewer.computed_nodes, 0, "{context}: subset recomputed");
    }
}

#[test]
fn random_native_multi_output_plans_match_an_independent_oracle() {
    for seed in seeds(0..60) {
        run_native_seed(seed);
    }
}

// ---------------------------------------------------------------------------
// Minimized regressions found by the fuzz above.
// ---------------------------------------------------------------------------

use nodes::multi_port::session::wire_batch::{WireEdit, stage_wire_batch};
use nodes::multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT};

fn dispatch_document() -> (PortProject, NodeId, NodeId) {
    let mut graph = Graph::default();
    let list = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [200., 0.]).unwrap();
    let mut doc = PortProject::from_legacy(Project::new("#1416 loop", graph)).unwrap();
    doc.connect(PortRef::primary(list), dispatch, "list")
        .unwrap();
    (doc, list, dispatch)
}

/// Seed 80 (step 23) rewired `Dispatch.A -> ... -> the same Dispatch's side`.
/// The legacy lowering accepted it because A ignores `side`, but the native
/// port graph (#1042) and `NativePortEvaluator` order work per node and
/// rejected the saved document as a cycle. Minimized: A straight into side.
#[test]
fn a_dispatch_output_cannot_be_wired_back_into_the_same_dispatch() {
    let (mut doc, _, dispatch) = dispatch_document();
    let before = doc.clone();
    for port in [DISPATCH_A_PORT, DISPATCH_B_PORT] {
        let own = PortRef {
            node: dispatch,
            port,
        };
        let error = doc.connect(own, dispatch, "side").unwrap_err();
        assert!(error.contains("cycle"), "{error}");
        assert_eq!(doc, before, "a rejected edit leaves the document unchanged");
    }
    assert!(PortGraph::try_from(&doc).is_ok());

    // The same loop through two more nodes, via the session and a gesture.
    let mut graph = before.project.graph.clone();
    let point = graph.add(NodeKind::Point, [400., 0.]).unwrap();
    let mut doc = before.clone();
    doc.project.graph = graph;
    let a = PortRef {
        node: dispatch,
        port: DISPATCH_A_PORT,
    };
    doc.connect(a, point, "x").unwrap();
    let mut session = PortSession::open_tagged(&doc.encode().unwrap()).unwrap();
    let y = PortRef {
        node: point,
        port: Y_PORT,
    };
    let gesture = session.begin_wire(y).unwrap();
    let error = session.finish_wire(gesture, dispatch, "side").unwrap_err();
    assert!(error.contains("cycle"), "{error}");
    assert!(!session.can_undo());
    assert!(PortGraph::try_from(session.document()).is_ok());

    // A batch must not slip the loop in either.
    let edit = WireEdit {
        to: dispatch,
        input: "side".into(),
        expected: None,
        next: Some(y),
    };
    let error = stage_wire_batch(session.document(), &[edit], &|| false)
        .err()
        .unwrap();
    assert!(error.contains("cycle"), "{error}");
}

/// Documents saved before the check still open, evaluate and accept edits
/// that do not add a loop, so existing files are never locked out.
#[test]
fn an_existing_dispatch_self_loop_still_opens_and_edits() {
    let (mut doc, list, dispatch) = dispatch_document();
    doc.wires.push(Wire {
        from: PortRef {
            node: dispatch,
            port: DISPATCH_A_PORT,
        },
        to: dispatch,
        input: "side".into(),
    });
    let bytes = doc.encode().unwrap();
    let reopened = PortProject::decode(&bytes).unwrap();
    assert_eq!(reopened, doc);
    PortEvaluator::default()
        .evaluate_safe(&reopened, &[], &|| false)
        .unwrap();
    let mut session = PortSession::open_tagged(&bytes).unwrap();
    let lease = session.lease();
    let pattern = PortRef::primary(list);
    assert!(
        session
            .replace_input_wire(&lease, None, Some(pattern), dispatch, "pattern")
            .unwrap()
    );
}
