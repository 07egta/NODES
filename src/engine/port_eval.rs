//! Demand-directed, typed endpoint evaluation. The graph owner supplies a
//! read-only execution snapshot; this module neither edits wires nor serializes
//! a second graph format. In particular, input binding order is not sorted.
use super::{checked_tree, same_output};
use crate::data_tree;
use crate::model::{DataType, MAX_NODES, MAX_TOTAL_WEIGHT, NodeId, Tree};
use crate::multi_port::{PortId, PortRef};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub mod observation;

const MAX_PORTS: usize = 65_536;
const MAX_BINDINGS: usize = 262_144;
const MAX_THREADS: usize = 8;
const BATCH_SIZE: usize = 32;

/// One ordered input binding, including the receiving type. Repeated input
/// names are permitted: the graph contract owns fan-in/duplicate validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub input: String,
    pub source: PortRef,
    pub kind: DataType,
}

/// A port may depend on a strict subset of its node's inputs (e.g. Dispatch A
/// does not depend on the legacy primary side selector).
#[derive(Clone, Debug)]
pub struct OutputSpec {
    pub kind: DataType,
    pub bindings: Vec<Binding>,
}

/// Evaluation-only projection of the canonical graph. The revision must change
/// whenever kernel-affecting local state changes (params including signed zero,
/// script, baked values, matching settings, external/cluster revisions, etc.).
/// Revisions must not be recycled for different state within an evaluator's
/// lifetime. Clear the evaluator when switching unrelated document/kernel
/// namespaces. Wiring and output types are independently checked in cache keys.
#[derive(Clone, Debug)]
pub struct NodePlan {
    pub revision: u64,
    pub disabled: bool,
    pub outputs: BTreeMap<PortId, OutputSpec>,
}

pub type Plan = BTreeMap<NodeId, NodePlan>;
pub type PortValue = Result<Arc<Tree>, String>;

#[derive(Clone, Debug)]
pub struct ResolvedInput {
    pub input: String,
    pub source: PortRef,
    pub tree: Arc<Tree>,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub port: PortId,
    pub inputs: Vec<ResolvedInput>,
}

/// Adapt one grouped kernel result to the strict demand-only Kernel contract.
/// A grouped calculation may naturally produce additional declared lanes.
/// Unrequested lanes (including errors) are not published. A missing or
/// duplicate requested lane becomes an error on that lane, without discarding
/// valid siblings. Values still undergo the evaluator's ordinary type and
/// Tree validation. Callers must group only requests sharing compatible inputs.
pub fn route_grouped_results(
    requests: &[&Request],
    results: impl IntoIterator<Item = (PortId, Result<Tree, String>)>,
) -> BTreeMap<PortId, Result<Tree, String>> {
    use std::collections::btree_map::Entry as MapEntry;

    let requested: BTreeSet<_> = requests.iter().map(|request| request.port).collect();
    let mut routed = BTreeMap::new();
    for (port, value) in results {
        if !requested.contains(&port) {
            continue;
        }
        match routed.entry(port) {
            MapEntry::Vacant(entry) => {
                entry.insert(value);
            }
            MapEntry::Occupied(mut entry) => {
                let _ = entry.insert(Err(format!(
                    "grouped kernel returned duplicate port {port}"
                )));
            }
        }
    }
    for port in requested {
        routed
            .entry(port)
            .or_insert_with(|| Err(format!("grouped kernel omitted requested port {port}")));
    }
    routed
}

/// One call per node with all of its uncached, executable demanded outputs.
/// Implementations share expensive work across the requests, and return each
/// port's independent result. Missing/extra results are contract violations.
/// Non-parallel kernels run on the caller thread. The callback is cooperative;
/// blocking foreign code cannot be forcibly interrupted.
pub trait Kernel: Sync {
    fn run(
        &self,
        node: NodeId,
        requests: &[&Request],
        stop: &(dyn Fn() -> bool + Sync),
    ) -> BTreeMap<PortId, Result<Tree, String>>;

    fn parallel_safe(&self, _node: NodeId) -> bool {
        false
    }
}

#[derive(Debug, Default)]
pub struct PortEvaluation {
    /// All visited endpoints, including dependencies, not unrelated outputs.
    pub outputs: BTreeMap<PortRef, PortValue>,
    /// Number of actual kernel calls, not number of produced ports.
    pub computed_nodes: usize,
    pub computed_ports: usize,
    pub cache_hits: usize,
    pub elapsed: Duration,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    local_revision: u64,
    kind: DataType,
    disabled: bool,
    cacheable: bool,
    bindings: Vec<(Binding, u64)>,
}

impl Key {
    // Match borrowed bindings before allocating a new key. The exact order,
    // runtime upstream revisions and transient-error policy all remain part
    // of the identity; disabled nodes intentionally have no bindings.
    fn matches(
        &self,
        node: &NodePlan,
        spec: &OutputSpec,
        current: &BTreeMap<PortRef, Entry>,
        stop: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        if self.local_revision != node.revision
            || self.kind != spec.kind
            || self.disabled != node.disabled
            || !self.cacheable
        {
            return Ok(false);
        }
        if node.disabled {
            return Ok(self.bindings.is_empty());
        }
        if self.bindings.len() != spec.bindings.len() {
            return Ok(false);
        }
        for ((binding, revision), expected) in self.bindings.iter().zip(&spec.bindings) {
            if stop() {
                return Err("evaluation cancelled".into());
            }
            if binding != expected {
                return Ok(false);
            }
            let upstream = current
                .get(&expected.source)
                .ok_or("upstream port was not scheduled")?;
            if *revision != upstream.revision || !upstream.key.cacheable {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[derive(Clone)]
struct Entry {
    key: Arc<Key>,
    revision: u64,
    value: PortValue,
    weight: usize,
}

fn same_value(left: &PortValue, right: &PortValue) -> bool {
    match (left, right) {
        (Ok(a), Ok(b)) => Arc::ptr_eq(a, b) || same_output(a, b),
        (Err(a), Err(b)) => a == b,
        _ => false,
    }
}

fn entry_weight(key: &Key, value: &PortValue) -> usize {
    let payload = match value {
        Ok(tree) => tree.weight(),
        Err(message) => message.len(),
    };
    key.bindings
        .iter()
        .fold(payload.max(1), |sum, (binding, _)| {
            sum.saturating_add(binding.input.len()).saturating_add(1)
        })
}

struct Schedule {
    demanded: BTreeMap<NodeId, Vec<PortRef>>,
    levels: Vec<Vec<NodeId>>,
}

fn schedule(
    plan: &Plan,
    requested: &[PortRef],
    stop: &dyn Fn() -> bool,
) -> Result<Schedule, String> {
    if plan.len() > MAX_NODES || requested.len() > MAX_PORTS {
        return Err("port evaluation plan limit exceeded".into());
    }
    // Iterative traversal: long dependency chains never consume call stack.
    let mut pending = requested.to_vec();
    let mut visited = BTreeSet::new();
    let mut bindings = 0usize;
    while let Some(endpoint) = pending.pop() {
        if stop() {
            return Err("evaluation cancelled".into());
        }
        if !visited.insert(endpoint) {
            continue;
        }
        if visited.len() > MAX_PORTS {
            return Err("demanded port limit exceeded".into());
        }
        let node = plan.get(&endpoint.node).ok_or("unknown demanded node")?;
        let spec = node
            .outputs
            .get(&endpoint.port)
            .ok_or("unknown demanded port")?;
        if !node.disabled {
            bindings = bindings.saturating_add(spec.bindings.len());
            if bindings > MAX_BINDINGS {
                return Err("demanded binding limit exceeded".into());
            }
            for binding in &spec.bindings {
                if stop() {
                    return Err("evaluation cancelled".into());
                }
                let source = plan
                    .get(&binding.source.node)
                    .and_then(|n| n.outputs.get(&binding.source.port))
                    .ok_or("unknown upstream port")?;
                if !binding.kind.accepts(source.kind) {
                    return Err("incompatible upstream port type".into());
                }
                pending.push(binding.source);
            }
        }
    }

    let mut demanded: BTreeMap<NodeId, Vec<PortRef>> = BTreeMap::new();
    for endpoint in visited {
        demanded.entry(endpoint.node).or_default().push(endpoint);
    }
    let mut indegree = BTreeMap::new();
    let mut children: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    for (&id, endpoints) in &demanded {
        if stop() {
            return Err("evaluation cancelled".into());
        }
        let node = &plan[&id];
        let mut parents = BTreeSet::new();
        if !node.disabled {
            for endpoint in endpoints {
                for binding in &node.outputs[&endpoint.port].bindings {
                    if stop() {
                        return Err("evaluation cancelled".into());
                    }
                    parents.insert(binding.source.node);
                }
            }
        }
        indegree.insert(id, parents.len());
        for parent in parents {
            children.entry(parent).or_default().push(id);
        }
    }
    // Use node-level dependencies so all demanded ports of a node are
    // evaluated together. The canonical #1042 graph rejects node cycles.
    let mut ready: Vec<_> = indegree
        .iter()
        .filter_map(|(&id, &count)| (count == 0).then_some(id))
        .collect();
    let mut levels = Vec::new();
    let mut scheduled = 0usize;
    while !ready.is_empty() {
        if stop() {
            return Err("evaluation cancelled".into());
        }
        let level = std::mem::take(&mut ready);
        scheduled += level.len();
        for id in &level {
            if let Some(next) = children.get(id) {
                for child in next {
                    if stop() {
                        return Err("evaluation cancelled".into());
                    }
                    let degree = indegree.get_mut(child).ok_or("missing child")?;
                    *degree -= 1;
                    if *degree == 0 {
                        ready.push(*child);
                    }
                }
            }
        }
        ready.sort_unstable();
        levels.push(level);
    }
    if scheduled != demanded.len() {
        return Err("cycle in demanded node dependencies".into());
    }
    Ok(Schedule { demanded, levels })
}

enum Work {
    Ready(Request),
    Error(String),
    Disabled,
}

struct Pending {
    endpoint: PortRef,
    key: Key,
    work: Work,
}

struct Job {
    node: NodeId,
    pending: Vec<Pending>,
}

struct Completed {
    endpoint: PortRef,
    key: Key,
    value: PortValue,
}

struct JobResult {
    called: bool,
    outputs: Vec<Completed>,
}

fn check_output(value: Result<Tree, String>, kind: DataType, stop: &dyn Fn() -> bool) -> PortValue {
    let tree = value?;
    data_tree::validate_topology(&tree)?;
    let tree = checked_tree(tree, stop)?;
    if tree
        .branches
        .values()
        .flatten()
        .any(|value| !kind.accepts(value.kind()))
    {
        return Err("kernel returned an incompatible output type".into());
    }
    Ok(Arc::new(tree))
}

fn execute_job(
    job: &Job,
    kernel: &dyn Kernel,
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<JobResult, String> {
    let requests: Vec<_> = job
        .pending
        .iter()
        .filter_map(|p| match &p.work {
            Work::Ready(request) => Some(request),
            _ => None,
        })
        .collect();
    let called = !requests.is_empty() && !stop();
    let mut values = if called {
        // A panic is not a deterministic port error and must not enter cache.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel.run(job.node, &requests, stop)
        }))
        .map_err(|_| "port kernel panicked")?
    } else {
        BTreeMap::new()
    };
    let mut outputs = Vec::with_capacity(job.pending.len());
    for pending in &job.pending {
        if stop() {
            return Err("evaluation cancelled".into());
        }
        let value = match &pending.work {
            Work::Disabled => Ok(Arc::new(Tree::default())),
            Work::Error(error) => Err(error.clone()),
            Work::Ready(_) => check_output(
                values
                    .remove(&pending.endpoint.port)
                    .ok_or("kernel omitted requested port")?,
                pending.key.kind,
                stop,
            ),
        };
        outputs.push(Completed {
            endpoint: pending.endpoint,
            key: pending.key.clone(),
            value,
        });
    }
    if !values.is_empty() {
        return Err("kernel returned unrequested ports".into());
    }
    Ok(JobResult { called, outputs })
}

fn execute_batch(
    jobs: &[Job],
    kernel: &dyn Kernel,
    workers: usize,
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<Vec<JobResult>, String> {
    // Thread-affine kernels never leave the evaluation thread. Bound both
    // worker count and the unpublished output batch, and publish in plan order.
    if workers == 1 || jobs.len() <= 1 || jobs.iter().any(|job| !kernel.parallel_safe(job.node)) {
        return jobs
            .iter()
            .map(|job| execute_job(job, kernel, stop))
            .collect();
    }
    let size = jobs.len().div_ceil(workers);
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        let mut failure = None;
        for chunk in jobs.chunks(size) {
            match std::thread::Builder::new().spawn_scoped(scope, move || {
                chunk
                    .iter()
                    .map(|job| execute_job(job, kernel, stop))
                    .collect::<Result<Vec<_>, _>>()
            }) {
                Ok(handle) => handles.push(handle),
                Err(error) => {
                    failure = Some(format!("port evaluation worker creation failed: {error}"));
                    break;
                }
            }
        }
        let mut results = Vec::new();
        // Join every started lane even if creation or another lane failed.
        for handle in handles {
            match handle.join() {
                Ok(Ok(batch)) => results.extend(batch),
                Ok(Err(error)) => failure = Some(error),
                Err(_) => failure = Some("port evaluation worker panicked".into()),
            }
        }
        match failure {
            Some(error) => Err(error),
            None => Ok(results),
        }
    })
}

#[derive(Default)]
struct RunState {
    current: BTreeMap<PortRef, Entry>,
    weight: usize,
    revision: u64,
    computed_nodes: usize,
    computed_ports: usize,
    cache_hits: usize,
}

impl RunState {
    fn remember(&mut self, endpoint: PortRef, entry: Entry) -> Result<(), String> {
        self.weight = self.weight.saturating_add(entry.weight);
        if self.weight > MAX_TOTAL_WEIGHT {
            return Err("aggregate port evaluation budget exceeded".into());
        }
        self.current.insert(endpoint, entry);
        Ok(())
    }

    fn prepare(
        &mut self,
        node: &NodePlan,
        endpoints: &[PortRef],
        old: &BTreeMap<PortRef, Entry>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Job, String> {
        let mut pending = Vec::new();
        for &endpoint in endpoints {
            if stop() {
                return Err("evaluation cancelled".into());
            }
            let spec = &node.outputs[&endpoint.port];
            if let Some(entry) = old.get(&endpoint)
                && entry.key.matches(node, spec, &self.current, stop)?
            {
                self.remember(endpoint, entry.clone())?;
                self.cache_hits += 1;
                continue;
            }
            let mut key = Key {
                local_revision: node.revision,
                kind: spec.kind,
                disabled: node.disabled,
                cacheable: true,
                bindings: Vec::new(),
            };
            if !node.disabled {
                for binding in &spec.bindings {
                    if stop() {
                        return Err("evaluation cancelled".into());
                    }
                    let upstream = self
                        .current
                        .get(&binding.source)
                        .ok_or("upstream port was not scheduled")?;
                    key.cacheable &= upstream.key.cacheable;
                    key.bindings.push((binding.clone(), upstream.revision));
                }
            }
            let work = if node.disabled {
                Work::Disabled
            } else {
                let mut inputs = Vec::new();
                let mut error = None;
                for binding in &spec.bindings {
                    if stop() {
                        return Err("evaluation cancelled".into());
                    }
                    match &self.current[&binding.source].value {
                        Ok(tree)
                            if tree
                                .branches
                                .values()
                                .flatten()
                                .all(|value| binding.kind.accepts(value.kind())) =>
                        {
                            inputs.push(ResolvedInput {
                                input: binding.input.clone(),
                                source: binding.source,
                                tree: tree.clone(),
                            });
                        }
                        Ok(_) => {
                            error = Some(format!("incompatible value at input {}", binding.input));
                            break;
                        }
                        Err(_) => {
                            error = Some(format!(
                                "upstream error at input {} from {}:{}",
                                binding.input, binding.source.node, binding.source.port
                            ));
                            break;
                        }
                    }
                }
                match error {
                    Some(error) => Work::Error(error),
                    None => Work::Ready(Request {
                        port: endpoint.port,
                        inputs,
                    }),
                }
            };
            pending.push(Pending {
                endpoint,
                key,
                work,
            });
        }
        Ok(Job {
            node: endpoints[0].node,
            pending,
        })
    }

    fn publish(
        &mut self,
        completed: JobResult,
        old: &BTreeMap<PortRef, Entry>,
    ) -> Result<(), String> {
        if completed.called {
            self.computed_nodes += 1;
        }
        for mut result in completed.outputs {
            // Deadline errors and every affected downstream endpoint must be
            // recomputed on the next demand, even at the same local revision.
            result.key.cacheable &= !result
                .value
                .as_ref()
                .err()
                .is_some_and(|error| error.contains(crate::optimization_nodes::TIMEOUT_ERROR));
            let revision = if let Some(entry) = old
                .get(&result.endpoint)
                .filter(|entry| result.key.cacheable && same_value(&entry.value, &result.value))
            {
                // Preserve both the semantic revision and its immutable payload.
                // Otherwise an unchanged lane allocates a second equal Tree
                // while downstream cache entries may still retain the old Arc.
                if let (Ok(previous), Ok(next)) = (&entry.value, &mut result.value) {
                    *next = Arc::clone(previous);
                }
                entry.revision
            } else {
                self.revision = self
                    .revision
                    .checked_add(1)
                    .ok_or("port revision counter exhausted")?;
                self.revision
            };
            let entry = Entry {
                weight: entry_weight(&result.key, &result.value),
                key: Arc::new(result.key),
                revision,
                value: result.value,
            };
            self.remember(result.endpoint, entry)?;
            self.computed_ports += 1;
        }
        Ok(())
    }
}

/// Independent evaluator for the port-aware execution contract. Legacy
/// Evaluator and experimental PortEvaluator remain unchanged until #1042's
/// canonical graph migration is ready.
#[derive(Default)]
pub struct NativePortEvaluator {
    cache: BTreeMap<PortRef, Entry>,
    revision: u64,
    max_threads: Option<usize>,
}

impl NativePortEvaluator {
    pub fn set_max_threads(&mut self, count: usize) {
        self.max_threads = Some(count.clamp(1, MAX_THREADS));
    }

    /// Drop all cached outputs of one node. Dependents see new revisions the
    /// next time they are demanded. Unrelated cache entries remain available.
    pub fn invalidate_node(&mut self, node: NodeId) {
        self.cache.retain(|endpoint, _| endpoint.node != node);
    }

    /// Drop one endpoint without discarding independently cached sibling ports.
    pub fn invalidate_port(&mut self, endpoint: PortRef) {
        self.cache.remove(&endpoint);
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }

    pub fn cached_ports(&self) -> usize {
        self.cache.len()
    }

    /// Conservative logical cache units, including binding keys and payloads.
    /// This is not an allocator or process RSS measurement.
    pub fn cached_weight(&self) -> usize {
        self.cache.values().map(|entry| entry.weight).sum()
    }

    /// An empty request does no work; use explicit root endpoints. Errors from
    /// the graph/kernel contract or budget fail the run without cache writes.
    /// Deterministic output errors are independent, cacheable port results.
    /// Deadline failures and their affected dependents are not retained.
    pub fn evaluate(
        &mut self,
        plan: &Plan,
        requested: &[PortRef],
        kernel: &dyn Kernel,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<PortEvaluation, String> {
        let start = Instant::now();
        let stopped = AtomicBool::new(false);
        let stop = || {
            if !stopped.load(Ordering::Acquire) && cancel() {
                stopped.store(true, Ordering::Release);
            }
            stopped.load(Ordering::Acquire)
        };
        let result = self.evaluate_inner(plan, requested, kernel, &stop);
        if stopped.load(Ordering::Acquire) {
            return Ok(PortEvaluation {
                cancelled: true,
                elapsed: start.elapsed(),
                ..PortEvaluation::default()
            });
        }
        result.map(|mut result| {
            result.elapsed = start.elapsed();
            result
        })
    }

    fn evaluate_inner(
        &mut self,
        plan: &Plan,
        requested: &[PortRef],
        kernel: &dyn Kernel,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<PortEvaluation, String> {
        if stop() {
            return Err("evaluation cancelled".into());
        }
        let schedule = schedule(plan, requested, stop)?;
        let workers = self.max_threads.unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(MAX_THREADS)
        });
        let mut state = RunState {
            revision: self.revision,
            ..RunState::default()
        };
        for level in &schedule.levels {
            for chunk in level.chunks(BATCH_SIZE) {
                let mut jobs = Vec::new();
                for &id in chunk {
                    let job =
                        state.prepare(&plan[&id], &schedule.demanded[&id], &self.cache, stop)?;
                    if !job.pending.is_empty() {
                        jobs.push(job);
                    }
                }
                for result in execute_batch(&jobs, kernel, workers, stop)? {
                    if stop() {
                        return Err("evaluation cancelled".into());
                    }
                    state.publish(result, &self.cache)?;
                }
            }
        }
        if stop() {
            return Err("evaluation cancelled".into());
        }
        // Commit point: never publish partially evaluated/cancelled results.
        // Retain non-demanded entries when they fit; changing the requested
        // output set does not itself invalidate an unrelated cached endpoint.
        let outputs = state
            .current
            .iter()
            .map(|(&endpoint, entry)| (endpoint, entry.value.clone()))
            .collect();
        if stop() {
            return Err("evaluation cancelled".into());
        }
        let mut next_cache = state.current;
        let mut weight = state.weight;
        // Do not resurrect an old entry for an endpoint that failed transiently.
        // Keep those entries until retention finishes, then remove them.
        for (&endpoint, entry) in &self.cache {
            if stop() {
                return Err("evaluation cancelled".into());
            }
            if next_cache.len() >= MAX_PORTS {
                break;
            }
            if !next_cache.contains_key(&endpoint)
                && plan
                    .get(&endpoint.node)
                    .is_some_and(|node| node.outputs.contains_key(&endpoint.port))
                && weight.saturating_add(entry.weight) <= MAX_TOTAL_WEIGHT
            {
                weight += entry.weight;
                next_cache.insert(endpoint, entry.clone());
            }
        }
        next_cache.retain(|_, entry| entry.key.cacheable);
        if stop() {
            return Err("evaluation cancelled".into());
        }
        self.cache = next_cache;
        self.revision = state.revision;
        Ok(PortEvaluation {
            outputs,
            computed_nodes: state.computed_nodes,
            computed_ports: state.computed_ports,
            cache_hits: state.cache_hits,
            ..PortEvaluation::default()
        })
    }
}

#[cfg(test)]
mod tests;
