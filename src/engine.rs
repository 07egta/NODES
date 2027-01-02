//! Deterministic, bounded graph evaluation and procedural mesh construction.
//! Cache keys deliberately exclude presentation-only state (name, position, preview).
mod order_cache;
mod outputs;
pub mod port_eval;
pub use outputs::{NodeResult, Outputs};

use crate::clock::Instant;
use crate::data_tree as dt;
use crate::model::*;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

mod expression_cache;
mod scheduler;

/// Wall-clock time spent processing one top-level node during this evaluation.
/// Includes input/cache preparation, evaluation or retrieval, resource checks and
/// output insertion. Cluster internals are included; graph validation is excluded.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NodeTiming {
    pub elapsed_ms: f64,
    pub cached: bool,
}
impl NodeTiming {
    fn spent(spent: Duration, cached: bool) -> Self {
        Self {
            elapsed_ms: spent.as_secs_f64() * 1000.,
            cached,
        }
    }
    fn since(start: Instant, cached: bool) -> Self {
        Self {
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.,
            cached,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Evaluation {
    /// Results shared with the evaluator's cache (copy-on-write, see [`Outputs`]).
    pub outputs: Outputs,
    /// Only visited nodes have timings. Interrupted nodes have partial timings
    /// without cached outputs; disabled nodes have non-cached bookkeeping time.
    pub node_timings: BTreeMap<NodeId, NodeTiming>,
    /// Nodes that produced a result in which some items could not be computed (Null).
    pub warnings: BTreeMap<NodeId, String>,
    pub computed: usize,
    pub cached: usize,
    pub elapsed_ms: f64,
    pub cancelled: bool,
}
/// One evaluation's live-node membership and published dependency revisions.
/// Dense IDs use direct indexing; sparse/serialized IDs never determine allocation size.
/// A live node not yet published has revision 0, just like an absent or disabled source
/// in the existing cache key.
struct RevisionTable {
    dense: Vec<Option<u64>>,
    sparse: BTreeMap<NodeId, u64>,
}

impl RevisionTable {
    fn for_graph(graph: &Graph) -> Self {
        let mut table = Self {
            dense: vec![None; graph.nodes.len()],
            sparse: BTreeMap::new(),
        };
        for node in &graph.nodes {
            table.insert(node.id, 0);
        }
        table
    }

    fn get(&self, id: NodeId) -> Option<u64> {
        if let Ok(index) = usize::try_from(id)
            && let Some(slot) = self.dense.get(index)
        {
            *slot
        } else {
            self.sparse.get(&id).copied()
        }
    }

    fn insert(&mut self, id: NodeId, revision: u64) {
        if let Ok(index) = usize::try_from(id)
            && let Some(slot) = self.dense.get_mut(index)
        {
            *slot = Some(revision);
        } else {
            self.sparse.insert(id, revision);
        }
    }
}

/// Published dependency revisions as seen by a cache key. An absent or
/// unpublished source reads as revision 0.
trait Revisions {
    fn revision(&self, id: NodeId) -> u64;
}

impl Revisions for RevisionTable {
    fn revision(&self, id: NodeId) -> u64 {
        self.get(id).unwrap_or(0)
    }
}

/// Unit-test fixtures describe revisions as plain maps.
#[cfg(test)]
impl Revisions for BTreeMap<NodeId, u64> {
    fn revision(&self, id: NodeId) -> u64 {
        self.get(&id).copied().unwrap_or(0)
    }
}

struct Key {
    kind: NodeKind,
    params: Vec<(String, u64)>,
    inputs: Vec<(String, NodeId, u64)>,
    /// Fixed value (「値として固定」); a changed fixed value must not reuse the old entry.
    baked: Option<Baked>,
    /// Script text or cluster-definition fingerprint (empty for ordinary nodes).
    extra: crate::cluster::CacheExtra,
    /// Value source of a remote receiver, with its revision (see `remote_nodes::sources`).
    remote: Option<(NodeId, u64)>,
}
impl Key {
    fn matches(
        &self,
        node: &Node,
        revisions: &impl Revisions,
        extra: &crate::cluster::CacheExtra,
        remote: Option<NodeId>,
    ) -> bool {
        // Reject cheap key mismatches before walking a potentially large fixed tree.
        // Ordinary connected values are identified by source ID and revision below,
        // not by a hash (or a traversal) of their payload.
        let inputs = node
            .inputs
            .iter()
            .map(|(key, id)| (key, *id, revisions.revision(*id)));
        self.kind == node.kind
            && &self.extra == extra
            && self.remote == Key::remote_of(remote, revisions)
            && self.params.iter().map(|(key, bits)| (key, *bits)).eq(node
                .params
                .iter()
                .map(|(key, value)| (key, value.to_bits())))
            && self
                .inputs
                .iter()
                .map(|(key, id, rev)| (key, *id, *rev))
                .eq(inputs)
            && same_baked(&self.baked, &node.baked)
    }

    fn remote_of(remote: Option<NodeId>, revisions: &impl Revisions) -> Option<(NodeId, u64)> {
        remote.map(|source| (source, revisions.revision(source)))
    }

    fn new(
        node: &Node,
        revisions: &impl Revisions,
        extra: crate::cluster::CacheExtra,
        remote: Option<NodeId>,
    ) -> Self {
        Self {
            kind: node.kind,
            remote: Self::remote_of(remote, revisions),
            baked: node.baked.clone(),
            // Keep exact bit equality for signed-zero-sensitive numeric operations.
            params: node
                .params
                .iter()
                .map(|(key, n)| (key.clone(), n.to_bits()))
                .collect(),
            inputs: node
                .inputs
                .iter()
                .map(|(key, id)| (key.clone(), *id, revisions.revision(*id)))
                .collect(),
            extra,
        }
    }
}

// Fixed values are serialized JSON, unlike ordinary connected Tree values.
// Number's derived equality considers the two floating-point zeros equal.
// Never authorize a cache hit on a digest, approximate equality or a signed-zero
// mismatch. Retain the existing distinction between integer and float JSON.
fn same_baked(a: &Option<Baked>, b: &Option<Baked>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.inputs == b.inputs
                && (std::sync::Arc::ptr_eq(&a.data, &b.data) || same_baked_json(&a.data, &b.data))
        }
        _ => false,
    }
}

fn same_baked_json(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value as Json;
    match (a, b) {
        (Json::Number(a), Json::Number(b)) => {
            a == b && (!a.is_f64() || a.as_f64().map(f64::to_bits) == b.as_f64().map(f64::to_bits))
        }
        (Json::Array(a), Json::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_baked_json(a, b))
        }
        (Json::Object(a), Json::Object(b)) => {
            // The locked serde_json uses ordered maps. Even if a future
            // feature changes iteration order, a mismatch is a safe miss.
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|((ka, va), (kb, vb))| ka == kb && same_baked_json(va, vb))
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod cache_key_regressions;
#[cfg(test)]
mod sweep_loft_properties;

// Reuse a dependency revision only when equality is exact. Derived PartialEq
// treats +0.0 and -0.0 as equal; downstream numeric operations can distinguish
// them. Geometry payloads are shared and immutable, so pointer identity is
// sufficient; never perform expensive or approximate deep geometry comparisons.
#[inline]
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.to_bits() == b.to_bits(),
        (Value::Point(a), Value::Point(b)) => {
            a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits())
        }
        (Value::Curve(a), Value::Curve(b)) => Arc::ptr_eq(a, b),
        (Value::Mesh(a), Value::Mesh(b)) => Arc::ptr_eq(a, b),
        (Value::Surface(a), Value::Surface(b)) => Arc::ptr_eq(a, b),
        (Value::Solid(a), Value::Solid(b)) => Arc::ptr_eq(a, b),
        (Value::Brep(a), Value::Brep(b)) => Arc::ptr_eq(a, b),
        (Value::Cage(a), Value::Cage(b)) => Arc::ptr_eq(a, b),
        (Value::Gcode(a), Value::Gcode(b)) => Arc::ptr_eq(a, b),
        (Value::Plane(a), Value::Plane(b)) => a == b,
        (Value::Path(a), Value::Path(b)) => a == b,
        (Value::Null, Value::Null) => true,
        (Value::Text(a), Value::Text(b)) => a == b,
        _ => false,
    }
}

// Check a long list's last item before walking its prefix. A tail edit or
// replacement of a shared geometry at the tail is then rejected immediately.
// Equal lists still compare every item exactly once. The threshold avoids
// additional branches on very short scalar/list outputs.
const OUTPUT_TAIL_PROBE_MIN_ITEMS: usize = 64;

fn same_items(a: &[Value], b: &[Value]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    if a.len() >= OUTPUT_TAIL_PROBE_MIN_ITEMS {
        let (a_last, a_prefix) = a.split_last().unwrap();
        let (b_last, b_prefix) = b.split_last().unwrap();
        return same_value(a_last, b_last)
            && a_prefix.iter().zip(b_prefix).all(|(a, b)| same_value(a, b));
    }
    a.iter().zip(b).all(|(a, b)| same_value(a, b))
}

fn same_output(a: &Tree, b: &Tree) -> bool {
    if a.branches.len() != b.branches.len() {
        return false;
    }
    // A last-path/count change or last-item change can invalidate a huge
    // prefix. Probe only one endpoint, not a second full metadata traversal.
    // A matching probe is never proof of equality.
    if a.branches.len() > 1 {
        let (pa, va) = a.branches.last_key_value().unwrap();
        let (pb, vb) = b.branches.last_key_value().unwrap();
        if pa != pb
            || va.len() != vb.len()
            || va
                .last()
                .zip(vb.last())
                .is_some_and(|(a, b)| !same_value(a, b))
        {
            return false;
        }
    }
    a.branches
        .iter()
        .zip(&b.branches)
        .all(|((pa, va), (pb, vb))| pa == pb && same_items(va, vb))
}

// Separate the cache's estimated retained bytes from the graph's logical output limit.
// This is an accounting policy, not a measurement of allocator or process RSS.
const DEFAULT_CACHE_BUDGET_BYTES: usize = 256 * 1024 * 1024;
const CACHE_ENTRY_OVERHEAD: usize = 256;
const MAP_ENTRY_OVERHEAD: usize = 128;

// Inspect baked JSON without serializing or cloning it. A deeply nested value
// is deliberately not admitted rather than risking unbounded recursion.
fn json_cache_bytes(value: &serde_json::Value, depth: usize) -> usize {
    use serde_json::Value as Json;
    if depth >= 64 {
        return usize::MAX;
    }
    let children = match value {
        Json::String(text) => text.len(),
        Json::Array(items) => items.iter().fold(0usize, |sum, item| {
            sum.saturating_add(json_cache_bytes(item, depth + 1))
        }),
        Json::Object(entries) => entries.iter().fold(0usize, |sum, (key, item)| {
            sum.saturating_add(MAP_ENTRY_OVERHEAD)
                .saturating_add(key.len())
                .saturating_add(json_cache_bytes(item, depth + 1))
        }),
        _ => 0,
    };
    std::mem::size_of::<Json>().saturating_add(children)
}

fn cache_key_bytes(node: &Node, extra: &crate::cluster::CacheExtra) -> usize {
    use crate::cluster::CacheExtra;
    let mut bytes = CACHE_ENTRY_OVERHEAD.saturating_add(std::mem::size_of::<Cache>());
    for key in node.params.keys() {
        bytes = bytes
            .saturating_add(std::mem::size_of::<(String, u64)>())
            .saturating_add(key.len());
    }
    for key in node.inputs.keys() {
        bytes = bytes
            .saturating_add(std::mem::size_of::<(String, NodeId, u64)>())
            .saturating_add(key.len());
    }
    bytes = bytes.saturating_add(match extra {
        CacheExtra::Text(text) => text.capacity(),
        CacheExtra::External(_) | CacheExtra::Cluster(None) => 0,
        CacheExtra::Cluster(Some(deps)) => std::mem::size_of_val(deps.as_ref()),
    });
    if let Some(baked) = &node.baked {
        bytes = bytes.saturating_add(json_cache_bytes(&baked.data, 0));
        for key in baked.inputs.keys() {
            bytes = bytes
                .saturating_add(MAP_ENTRY_OVERHEAD)
                .saturating_add(key.len());
        }
    }
    bytes
}

fn cache_result_bytes(result: &Result<Tree, String>, weight: usize) -> usize {
    match result {
        Ok(tree) => weight
            // A logical weight is not a byte count. Charge 32 bytes per unit
            // plus copied branch containers and Value slots. Shared geometry
            // is intentionally charged per reference; no pointer hashing or
            // deep geometry comparison is required to enforce the policy.
            .saturating_mul(32)
            .saturating_add(tree.branches.len().saturating_mul(MAP_ENTRY_OVERHEAD))
            .saturating_add(
                tree.item_count()
                    .saturating_mul(std::mem::size_of::<Value>()),
            ),
        Err(error) => error.len(),
    }
}

/// Retained result-cache accounting. Estimated bytes exclude the active
/// Evaluation, graph, renderer, allocator overhead and cluster signature cache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub entries: usize,
    pub logical_weight: usize,
    pub estimated_bytes: usize,
    pub budget_bytes: usize,
    /// Lifetime capacity evictions, excluding explicit clears or node deletion.
    pub evictions: usize,
}

struct Cache {
    key: Key,
    revision: u64,
    last_access: u128,
    result: Arc<NodeResult>,
    weight: usize,
    estimated_bytes: usize,
}
/// Opaque session state for callers that abandon an otherwise completed evaluation.
pub struct RecorderCheckpoint(BTreeMap<NodeId, crate::data_session::GraphRecorder>);

#[derive(Default)]
pub struct Evaluator {
    recorders: BTreeMap<NodeId, crate::data_session::GraphRecorder>,
    order_cache: order_cache::OrderCache,
    cache: BTreeMap<NodeId, Cache>,
    // Recency is independent of the semantic revision used by downstream keys.
    cache_order: BTreeSet<(u128, NodeId)>,
    access_clock: u128,
    cache_weight: usize,
    // Data Dam holds are session-local and survive ordinary cache eviction.
    dam_holds: BTreeMap<NodeId, Arc<Tree>>,
    cache_bytes: usize,
    cache_budget: Option<usize>,
    cache_evictions: usize,
    revision: u64,
    cluster_keys: crate::cluster::CacheKeys,
    /// Requested cap (None: reserve CPU capacity for the foreground).
    max_threads: Option<usize>,
}
/// Opaque snapshot of Data Dam state only, not the ordinary result cache.
/// Shared trees keep checkpointing proportional to the number of dams.
pub struct DataDamCheckpoint(BTreeMap<NodeId, Arc<Tree>>);

impl Evaluator {
    pub fn recorder_checkpoint(&self) -> RecorderCheckpoint {
        RecorderCheckpoint(self.recorders.clone())
    }

    pub fn restore_recorders(&mut self, checkpoint: RecorderCheckpoint) {
        self.recorders = checkpoint.0;
    }

    /// Start an independent document session without retaining historical values.
    pub fn reset_recorders(&mut self) {
        self.recorders.clear();
    }

    /// Snapshot holds before evaluating a potentially superseded GUI request.
    pub fn data_dam_checkpoint(&self) -> DataDamCheckpoint {
        DataDamCheckpoint(self.dam_holds.clone())
    }

    /// Roll back a request that the document owner did not adopt.
    /// Data Dam bypasses result-cache hits, so subsequent evaluation reconciles
    /// output revisions even if the ordinary cache contains speculative results.
    pub fn restore_data_dam_checkpoint(&mut self, checkpoint: DataDamCheckpoint) {
        self.dam_holds = checkpoint.0;
    }

    /// Start an independent document session without retaining held values.
    pub fn reset_data_dams(&mut self) {
        self.dam_holds.clear();
    }

    /// Upper bound on worker threads (1 = sequential); CPU availability and
    /// the shared worker budget may lower the effective cap.
    pub fn set_max_threads(&mut self, threads: usize) {
        self.max_threads = Some(threads);
    }
    fn cache_budget_bytes(&self) -> usize {
        self.cache_budget.unwrap_or(DEFAULT_CACHE_BUDGET_BYTES)
    }

    /// Set the result-cache accounting budget, trimming existing entries
    /// immediately. Zero disables result caching, without changing output limits.
    pub fn set_cache_budget_bytes(&mut self, bytes: usize) {
        self.cache_budget = Some(bytes);
        while self.cache_bytes > bytes {
            if !self.evict_oldest() {
                break;
            }
        }
    }

    pub fn cache_stats(&self) -> CacheStats {
        CacheStats {
            entries: self.cache.len(),
            logical_weight: self.cache_weight,
            estimated_bytes: self.cache_bytes,
            budget_bytes: self.cache_budget_bytes(),
            evictions: self.cache_evictions,
        }
    }

    /// Release retained cache references; caller-owned evaluations stay valid.
    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.cache_order.clear();
        self.cache_weight = 0;
        self.cache_bytes = 0;
        self.access_clock = 0;
        self.cluster_keys = crate::cluster::CacheKeys::default();
    }

    fn remove_cached(&mut self, id: NodeId) {
        if let Some(old) = self.cache.remove(&id) {
            self.cache_order.remove(&(old.last_access, id));
            self.cache_weight -= old.weight;
            self.cache_bytes -= old.estimated_bytes;
        }
    }

    fn evict_oldest(&mut self) -> bool {
        let Some(&(_, oldest)) = self.cache_order.first() else {
            return false;
        };
        self.remove_cached(oldest);
        self.cache_evictions = self.cache_evictions.saturating_add(1);
        true
    }

    fn next_access(&mut self) -> u128 {
        // Even at a billion accesses/second, u128 cannot wrap in practice.
        self.access_clock += 1;
        self.access_clock
    }

    fn touch_cached(&mut self, id: NodeId) {
        let access = self.next_access();
        if let Some(entry) = self.cache.get_mut(&id) {
            self.cache_order.remove(&(entry.last_access, id));
            entry.last_access = access;
            self.cache_order.insert((access, id));
        }
    }

    // Bound retained results independently of the current evaluation's output
    // budget. Admit before cloning the result; large keys/errors count as well.
    fn store_cached(
        &mut self,
        id: NodeId,
        key: Key,
        revision: u64,
        result: &Arc<NodeResult>,
        weight: usize,
        key_bytes: usize,
    ) {
        self.remove_cached(id);
        let estimated_bytes = key_bytes.saturating_add(cache_result_bytes(result, weight));
        let budget = self.cache_budget_bytes();
        if weight > MAX_TOTAL_WEIGHT || estimated_bytes == usize::MAX || estimated_bytes > budget {
            return;
        }
        while self.cache_weight > MAX_TOTAL_WEIGHT - weight
            || self.cache_bytes > budget - estimated_bytes
        {
            if !self.evict_oldest() {
                return;
            }
        }
        let access = self.next_access();
        self.cache_weight += weight;
        self.cache_bytes += estimated_bytes;
        self.cache_order.insert((access, id));
        self.cache.insert(
            id,
            Cache {
                key,
                revision,
                last_access: access,
                // Shared with the returned evaluation, not copied.
                result: Arc::clone(result),
                weight,
                estimated_bytes,
            },
        );
    }

    pub fn evaluate(&mut self, graph: &Graph, cancel: &(dyn Fn() -> bool + Sync)) -> Evaluation {
        self.evaluate_impl(graph, None, cancel)
    }

    /// Opt-in scalar IR; ordinary cache, scheduling and publication stay authoritative.
    pub fn evaluate_compiled(
        &mut self,
        plan: &crate::graph_compiler::ScalarPlan<'_>,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Evaluation {
        self.evaluate_impl(plan.graph(), Some(plan), cancel)
    }

    fn evaluate_impl(
        &mut self,
        graph: &Graph,
        plan: Option<&crate::graph_compiler::ScalarPlan<'_>>,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Evaluation {
        let start = Instant::now();
        let mut out = Evaluation::default();
        // Latch cancellation: a one-shot callback must not become a cached node error.
        let stopped = AtomicBool::new(false);
        let stop = || {
            if !stopped.load(Ordering::Relaxed) && cancel() {
                stopped.store(true, Ordering::Relaxed);
            }
            stopped.load(Ordering::Relaxed)
        };
        if stop() {
            out.cancelled = true;
            out.elapsed_ms = start.elapsed().as_secs_f64() * 1000.;
            return out;
        }
        let order = match self.order_cache.order(graph) {
            Ok(o) => o,
            Err(e) => {
                for n in &graph.nodes {
                    out.outputs.insert(n.id, Err(e.clone()));
                }
                out.cancelled = stop();
                out.elapsed_ms = start.elapsed().as_secs_f64() * 1000.;
                return out;
            }
        };
        // All phases of this immutable snapshot share the sender index.
        // The graph validator also uses indexed sources; no per-node full
        // graph scans are needed for remote cache keys or evaluation here.
        let remote_index = crate::remote_nodes::RemoteIndex::new(graph);
        let hidden = remote_index.sources();
        let compute_node = |node: &Node, outputs: &Outputs| {
            if let Some(result) = plan.and_then(|plan| plan.try_evaluate(node.id, outputs, &stop)) {
                result
            } else if crate::remote_nodes::is_kind(node.kind) && node.baked.is_none() {
                remote_index.evaluate(node, outputs)
            } else {
                crate::cluster::evaluate_any(graph, node, outputs, &stop)
            }
        };
        // The graph was validated above. Avoid building a membership tree and
        // walking all cached IDs when the graph stores a contiguous ID range.
        // Sparse ordered IDs can be merged with the ordered cache keys instead.
        if !self.cache.is_empty() {
            let removed: Vec<_> = if let (Some(first), Some(last)) =
                (graph.nodes.first(), graph.nodes.last())
                && graph.nodes.windows(2).all(|pair| pair[0].id < pair[1].id)
            {
                if last.id - first.id == (graph.nodes.len() - 1) as NodeId {
                    self.cache
                        .range(..first.id)
                        .chain(self.cache.range((
                            std::ops::Bound::Excluded(last.id),
                            std::ops::Bound::Unbounded,
                        )))
                        .map(|(&id, _)| id)
                        .collect()
                } else {
                    let mut nodes = graph.nodes.iter().map(|node| node.id).peekable();
                    self.cache
                        .keys()
                        .copied()
                        .filter(|&id| {
                            while nodes.peek().is_some_and(|&current| current < id) {
                                let _ = nodes.next();
                            }
                            nodes.peek().copied() != Some(id)
                        })
                        .collect()
                }
            } else {
                // Empty or reordered imported graphs retain the exact old path.
                let existing: BTreeSet<_> = graph.nodes.iter().map(|n| n.id).collect();
                self.cache
                    .keys()
                    .copied()
                    .filter(|id| !existing.contains(id))
                    .collect()
            };
            for id in removed {
                self.remove_cached(id);
            }
        }
        self.cluster_keys.begin(graph);
        let mut staged_recorders = self.recorders.clone();
        staged_recorders.retain(|id, _| {
            graph.node(*id).is_some_and(|node| {
                node.kind == NodeKind::DataRecorder && !node.off && node.baked.is_none()
            })
        });
        let live_dams: BTreeSet<_> = graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::DataDam && !n.off && n.baked.is_none())
            .map(|n| n.id)
            .collect();
        // Treat removals as staged changes as well: a cancelled snapshot may
        // temporarily omit, disable or bake a dam that is still live afterward.
        let mut held_weight: usize = self
            .dam_holds
            .iter()
            .filter(|&(id, _)| live_dams.contains(id))
            .map(|(_, tree)| tree.weight())
            .sum();
        // Only successful, non-cancelled evaluations publish new held values.
        let mut staged_dams = BTreeMap::new();
        let worker_limit = scheduler::worker_limit(
            std::thread::available_parallelism().map_or(1, |n| n.get()),
            MAX_THREADS,
        );
        let threads = self
            .max_threads
            .unwrap_or(worker_limit)
            .clamp(1, worker_limit);
        let mut revisions = RevisionTable::for_graph(graph);
        let mut retained = 0usize;
        'levels: for level in levels(&order, &hidden) {
            if stop() {
                out.cancelled = true;
                break;
            }
            // Phase 1 (sequential): disabled nodes, cache keys and cache hits.
            let mut slots: Vec<Slot> = Vec::with_capacity(level.len());
            for node in level {
                if stop() {
                    out.cancelled = true;
                    break 'levels;
                }
                let id = node.id;
                let node_start = Instant::now();
                // Disabled node: empty output, never cached; revision 0 marks "off" for children.
                if node.off {
                    self.remove_cached(id);
                    revisions.insert(id, 0);
                    out.outputs.insert(id, Ok(Tree::default()));
                    out.node_timings
                        .insert(id, NodeTiming::since(node_start, false));
                    continue;
                }
                let extra = if crate::remote_nodes::is_kind(node.kind) {
                    crate::cluster::CacheExtra::Text(remote_index.key_extra(node))
                } else {
                    self.cluster_keys.key_for(graph, node)
                };
                let remote = hidden.get(&id).copied();
                let (dam_fresh, dam_release) = if live_dams.contains(&id) {
                    match crate::data_dam::resolve(
                        node,
                        &out.outputs,
                        self.dam_holds.get(&id).map(Arc::as_ref),
                        &stop,
                    ) {
                        Ok((tree, release)) => (Some(Ok(tree)), release),
                        Err(error) => (Some(Err(error)), false),
                    }
                } else {
                    (None, false)
                };
                let hit = if dam_fresh.is_some() {
                    None
                } else {
                    self.cache
                        .get(&id)
                        .filter(|c| {
                            (node.kind != NodeKind::DataRecorder || node.baked.is_some())
                                && c.key.matches(node, &revisions, &extra, remote)
                        })
                        .map(|c| (Arc::clone(&c.result), c.revision, c.weight))
                };
                let key = if hit.is_some() {
                    self.touch_cached(id);
                    None
                } else if self.cache_budget_bytes() == 0 {
                    None
                } else {
                    let bytes = cache_key_bytes(node, &extra);
                    (bytes != usize::MAX && bytes <= self.cache_budget_bytes())
                        .then(|| (Key::new(node, &revisions, extra, remote), bytes))
                };
                slots.push(Slot {
                    id,
                    node,
                    key,
                    hit,
                    fresh: dam_fresh,
                    dam_release,
                    prep: node_start.elapsed(),
                    compute: Duration::ZERO,
                });
            }
            // Phase 2: compute the misses. Nodes of one level never depend on each other, so
            // they may run in parallel; results are slotted by index, so the outcome does
            // not depend on scheduling.
            // Recorders are session-local and must not run in a parallel pure-node lane.
            // Stage candidates until the normal output budget accepts them.
            let mut pending_recorders = BTreeMap::new();
            for slot in &mut slots {
                if stop() {
                    break;
                }
                if slot.node.kind != NodeKind::DataRecorder || slot.node.baked.is_some() {
                    continue;
                }
                let began = Instant::now();
                let new_count = pending_recorders
                    .keys()
                    .filter(|id| !staged_recorders.contains_key(*id))
                    .count();
                let result = if !staged_recorders.contains_key(&slot.id)
                    && staged_recorders.len().saturating_add(new_count)
                        >= crate::data_session::MAX_ACTIVE_RECORDERS
                {
                    Err("同時に記録できるノード数の上限を超えました。".into())
                } else {
                    crate::data_session::evaluate_recorder(
                        slot.node,
                        &out.outputs,
                        staged_recorders.get(&slot.id),
                        &stop,
                    )
                    .map(|(state, tree)| {
                        pending_recorders.insert(slot.id, state);
                        tree
                    })
                };
                slot.compute = began.elapsed();
                if !stop() {
                    slot.fresh = Some(result);
                }
            }
            let misses: Vec<usize> = (0..slots.len())
                .filter(|&i| slots[i].hit.is_none() && slots[i].fresh.is_none())
                .collect();
            let outputs = &out.outputs;
            if scheduler::should_parallelize(
                threads,
                misses.iter().map(|&i| slots[i].node),
                outputs,
            ) {
                // Each task owns its result slot; no atomic queue or per-slot lock.
                // The existing batch limit bounds unpublished output memory.
                let mut results: [Option<Computed>; MAX_LEVEL_BATCH_NODES] =
                    std::array::from_fn(|_| None);
                // The kernel's cancellation of this evaluation (if the caller set one, see
                // `solidcraft_kernel::watch::cancellable`) goes with each node to its lane.
                let kernel_cancel = solidcraft_kernel::watch::Cancel::current();
                scheduler::with_pool(threads, misses.len(), worker_limit, |pool| {
                    let work = |k: usize, cell: &mut Option<Computed>| {
                        if !stop() {
                            let i = misses[k];
                            let began = Instant::now();
                            let r = kernel_cancel.run(|| compute_node(slots[i].node, outputs));
                            let spent = began.elapsed();
                            // A result computed while cancelling may be a cancel error.
                            let r = if stop() { None } else { Some(r) };
                            *cell = Some((r, spent));
                        }
                    };
                    scheduler::for_each(pool, &mut results[..misses.len()], work);
                });
                for (i, cell) in misses.into_iter().zip(results) {
                    if let Some((r, spent)) = cell {
                        slots[i].fresh = r;
                        slots[i].compute = spent;
                    }
                }
            } else {
                for &i in &misses {
                    if stop() {
                        break;
                    }
                    let began = Instant::now();
                    let r = compute_node(slots[i].node, outputs);
                    slots[i].compute = began.elapsed();
                    if !stop() {
                        slots[i].fresh = Some(r);
                    }
                }
            }
            // Phase 3 (sequential, in level order): revisions, weight budget, cache, outputs.
            for mut slot in slots {
                let phase3 = Instant::now();
                let (id, node) = (slot.id, slot.node);
                let base = slot.prep + slot.compute;
                let previous_hold = self.dam_holds.get(&id).map_or(0, |tree| tree.weight());
                if slot.dam_release
                    && let Some(Ok(tree)) = &slot.fresh
                    && held_weight
                        .saturating_sub(previous_hold)
                        .saturating_add(tree.weight())
                        > crate::data_dam::HOLD_WEIGHT_LIMIT
                {
                    slot.fresh = Some(Err(
                        "データダムの保持容量が上限を超えました。入力を減らしてください。".into(),
                    ));
                    slot.dam_release = false;
                }
                let (result, revision, is_cached, weight) = match (slot.hit, slot.fresh) {
                    (Some((r, rev, weight)), _) => (r, rev, true, weight),
                    (None, Some(r)) => {
                        let weight = r.as_ref().map(Tree::weight).unwrap_or(0);
                        // Keep the old dependency revision when the complete
                        // observable result is exactly unchanged. In particular,
                        // an unchanged deterministic error must not force every
                        // blocked descendant to resolve its inputs again.
                        // Changed errors, evicted entries and new geometry remain
                        // conservative. Timeout results are never cacheable.
                        let unchanged = self.cache.get(&id).and_then(|old| {
                            if old.weight != weight {
                                return None;
                            }
                            match (&*old.result, &r) {
                                (Ok(a), Ok(b)) if same_output(a, b) => Some(old.revision),
                                (Err(a), Err(b))
                                    if a == b
                                        && !b
                                            .contains(crate::optimization_nodes::TIMEOUT_ERROR) =>
                                {
                                    Some(old.revision)
                                }
                                _ => None,
                            }
                        });
                        let revision = unchanged.unwrap_or_else(|| {
                            self.revision = self.revision.wrapping_add(1).max(1);
                            self.revision
                        });
                        (Arc::new(r), revision, false, weight)
                    }
                    (None, None) => {
                        out.cancelled = true;
                        out.node_timings
                            .insert(id, NodeTiming::spent(base + phase3.elapsed(), false));
                        break 'levels;
                    }
                };
                if is_cached {
                    out.cached += 1;
                } else {
                    out.computed += 1;
                }
                if retained.saturating_add(weight) > MAX_TOTAL_WEIGHT {
                    self.remove_cached(id);
                    self.revision = self.revision.wrapping_add(1).max(1);
                    revisions.insert(id, self.revision);
                    out.outputs.insert(
                        id,
                        Err(
                            "グラフ全体の形状が大きすぎます。配列の個数や分割数を減らしてください。"
                                .into(),
                        ),
                    );
                    out.node_timings
                        .insert(id, NodeTiming::spent(base + phase3.elapsed(), is_cached));
                    continue;
                }
                retained = retained.saturating_add(weight);
                if result.is_ok()
                    && let Some(state) = pending_recorders.remove(&id)
                {
                    staged_recorders.insert(id, state);
                }
                if slot.dam_release
                    && let Ok(tree) = &*result
                {
                    held_weight = held_weight
                        .saturating_sub(previous_hold)
                        .saturating_add(weight);
                    staged_dams.insert(id, Arc::new(tree.clone()));
                }
                if (*result).as_ref().err().is_some_and(|e| {
                    e.contains(crate::optimization_nodes::TIMEOUT_ERROR)
                        || crate::solidcraft_link::is_passing(e)
                }) {
                    // Wall-clock failures are not deterministic for identical inputs.
                    self.remove_cached(id);
                } else if !is_cached {
                    if let Some((key, key_bytes)) = slot.key {
                        self.store_cached(id, key, revision, &result, weight, key_bytes);
                    } else {
                        self.remove_cached(id);
                    }
                }
                revisions.insert(id, revision);
                if let Ok(tree) = &*result
                    && let Some(warning) = missing_items(graph, node, &out.outputs, tree)
                {
                    out.warnings.insert(id, warning);
                }
                out.outputs.insert_shared(id, result);
                out.node_timings
                    .insert(id, NodeTiming::spent(base + phase3.elapsed(), is_cached));
            }
        }
        // Cache-only, disabled-only and empty graphs may never execute a kernel.
        // Observe cancellation before returning even when no fresh slot was missing.
        out.cancelled |= stop();
        if !out.cancelled {
            self.recorders = staged_recorders;
        }
        if !out.cancelled {
            self.dam_holds.retain(|id, _| live_dams.contains(id));
            self.dam_holds.extend(staged_dams);
        }
        out.elapsed_ms = start.elapsed().as_secs_f64() * 1000.;
        out
    }
}

const MAX_THREADS: usize = 8;
/// Items one exact B-rep node may process in a single evaluation.
const MAX_EXACT_KERNEL_ITEMS: usize = 1024;
/// A wide dependency level is computed in batches of this many nodes, and the
/// output budget is applied after every batch. Before, a level of thousands of
/// independent nodes held all their completed meshes before the first check.
const MAX_LEVEL_BATCH_NODES: usize = MAX_THREADS;

/// A node computed in phase 2: the result (`None` when cancelled) and the time it took.
type Computed = (Option<Result<Tree, String>>, Duration);

struct Slot<'a> {
    id: NodeId,
    node: &'a Node,
    /// Cache key, built only for nodes that are not cache hits.
    key: Option<(Key, usize)>,
    /// Cached result (shared, not copied), its revision and its weight.
    hit: Option<(Arc<NodeResult>, u64, usize)>,
    fresh: Option<Result<Tree, String>>,
    dam_release: bool,
    /// Time spent preparing the cache key, and computing the node.
    prep: Duration,
    compute: Duration,
}

/// Groups the topological order into levels: a node's level is one more than its deepest
/// parent, so nodes of one level are independent. A level wider than
/// `MAX_LEVEL_BATCH_NODES` is cut into consecutive batches; no batch crosses a level, so all
/// parents of a batch are already published. Order follows `order`, which keeps the
/// budget decisions deterministic.
fn levels<'a>(order: &[&'a Node], hidden: &BTreeMap<NodeId, NodeId>) -> Vec<Vec<&'a Node>> {
    // The validated order contains unique IDs. New graphs commonly use IDs
    // 0..N; use indexed scratch storage in that case rather than one tree
    // lookup/insertion per dependency/node. Sparse loaded or edited graphs keep
    // the old bounded map path (never allocate by the largest serialized ID).
    let dense = order.iter().all(|node| node.id < order.len() as NodeId);
    let mut dense_levels = if dense {
        vec![0usize; order.len()]
    } else {
        Vec::new()
    };
    let mut level_of: BTreeMap<NodeId, usize> = BTreeMap::new();
    let mut out: Vec<Vec<&'a Node>> = Vec::new();
    // Store level + 1, reserving 0 for an absent parent. This preserves the
    // existing max-parent rule and the exact deterministic order of batches.
    for &node in order {
        let level = node
            .inputs
            .values()
            .chain(hidden.get(&node.id))
            .map(|parent| {
                if dense {
                    usize::try_from(*parent)
                        .ok()
                        .and_then(|i| dense_levels.get(i))
                        .copied()
                        .unwrap_or(0)
                } else {
                    level_of.get(parent).copied().unwrap_or(0)
                }
            })
            .max()
            .unwrap_or(0);
        if dense {
            dense_levels[node.id as usize] = level + 1;
        } else {
            level_of.insert(node.id, level + 1);
        }
        if out.len() <= level {
            out.resize_with(level + 1, Vec::new);
        }
        if let Some(bucket) = out.get_mut(level) {
            bucket.push(node);
        }
    }
    let mut batches = Vec::with_capacity(out.len());
    for level in out {
        if level.len() <= MAX_LEVEL_BATCH_NODES {
            batches.push(level);
        } else {
            batches.extend(level.chunks(MAX_LEVEL_BATCH_NODES).map(<[&Node]>::to_vec));
        }
    }
    batches
}

// Connected, untransformed trees are borrowed for the duration of a node evaluation.
// Only defaults and port transforms need their own tree allocations.
pub(crate) fn node_inputs<'a>(
    node: &Node,
    outputs: &'a Outputs,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Cow<'a, Tree>>, String> {
    let specs = node.kind.spec().inputs;
    let mut inputs: Vec<Cow<'a, Tree>> = Vec::with_capacity(specs.len());
    for (index, spec) in specs.iter().enumerate() {
        // An unconnected, unselected Stream Filter arm is not a required input.
        // Keep a vacant slot for the whole-tree adapter; this is not lazy scheduling.
        if node.kind == NodeKind::StreamFilter && index > 0 && !node.inputs.contains_key(spec.key) {
            let gate = inputs.first().ok_or("ゲートの値がありません。")?;
            if index != crate::gh_sets::stream_filter_input(gate)? {
                inputs.push(Cow::Owned(Tree::default()));
                continue;
            }
        }
        // Without a B-rep, SolidCraft commands start from an empty design.
        if node.kind == NodeKind::SolidcraftCommand
            && index == 0
            && !node.inputs.contains_key(spec.key)
        {
            inputs.push(Cow::Owned(Tree::default()));
            continue;
        }
        let tree = if let Some(source) = node.inputs.get(spec.key) {
            match outputs.get(source) {
                Some(Ok(t)) => Cow::Borrowed(t),
                Some(Err(_)) => {
                    return Err(format!(
                        "「{}」の入力元にエラーがあります。上流の赤いノードを確認してください。",
                        spec.label
                    ));
                }
                None => return Err(format!("「{}」の計算結果がありません。", spec.label)),
            }
        } else if let Some(default) = spec.default {
            Cow::Owned(Tree::single(Value::Number(
                *node.params.get(spec.key).unwrap_or(&default),
            )))
        } else {
            return Err(format!("「{}」を接続してください。", spec.label));
        };
        let tree = if let Some(&mode) = node.params.get(&format!("{}{}", dt::PORT_PREFIX, spec.key))
        {
            let mode = dt::PortTransform::from_number(mode)?;
            if mode == dt::PortTransform::None {
                dt::validate_topology(&tree)?;
                tree
            } else {
                Cow::Owned(dt::apply_transform(&tree, mode)?)
            }
        } else {
            tree
        };
        let tree = if node.params.get(&format!(
            "{}{}",
            crate::data_tree_nodes::INVERT_PREFIX,
            spec.key
        )) == Some(&1.)
        {
            if !crate::data_tree_nodes::supports_invert(node.kind, spec.key) {
                return Err("入力反転のポートが無効です。".into());
            }
            let mut tree = tree.into_owned();
            for value in tree.branches.values_mut().flatten() {
                cancelled(cancel)?;
                if matches!(value, Value::Null) && passes_null(node.kind) {
                    continue;
                }
                *value = Value::Number(if value.number()? == 0. { 1. } else { 0. });
            }
            Cow::Owned(tree)
        } else {
            tree
        };
        for (path, values) in &tree.branches {
            for (index, value) in values.iter().enumerate() {
                cancelled(cancel)?;
                if matches!(value, Value::Null) && passes_null(node.kind) {
                    continue;
                }
                let site = || format!("{}[{}]", dt::path_text(path), index);
                if !spec.kind.accepts(value.kind()) {
                    return Err(format!(
                        "「{}」{} には {} が必要です（現在: {}）。",
                        spec.label,
                        site(),
                        spec.kind.label(),
                        value.kind().label()
                    ));
                }
                if spec.default.is_some() {
                    let n = value.number()?;
                    if n < spec.min || n > spec.max {
                        return Err(format!(
                            "「{}」{} は {} 〜 {} の範囲にしてください。",
                            spec.label,
                            site(),
                            spec.min,
                            spec.max
                        ));
                    }
                    if spec.integer && n.fract() != 0.0 && !node.kind.rounds_wired_numbers() {
                        return Err(format!(
                            "「{}」{} は整数にしてください。",
                            spec.label,
                            site()
                        ));
                    }
                }
            }
        }
        inputs.push(tree);
    }
    Ok(inputs)
}

/// Arithmetic keeps a Null item in place, so one missing value does not stop the others.
fn passes_null(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Add | NodeKind::Subtract | NodeKind::Multiply | NodeKind::Divide
    )
}

/// What a division, in this node or inside this cluster, left out. The other items are still
/// valid and stay in their places. Items that arrived empty were reported where they arose.
fn missing_items(graph: &Graph, node: &Node, outputs: &Outputs, tree: &Tree) -> Option<String> {
    if node.kind == NodeKind::GoalSolver {
        return crate::physics_nodes::solver_warning(tree);
    }
    let divides = node.kind == NodeKind::Divide || crate::cluster::divides(&graph.clusters, node);
    if !divides || node.baked.is_some() {
        return None;
    }
    let holds =
        |tree: &Tree, test: &dyn Fn(&Value) -> bool| tree.branches.values().flatten().any(test);
    let given = |key: Option<&str>, test: &dyn Fn(&Value) -> bool| {
        node.inputs
            .iter()
            .filter(|(port, _)| key.is_none_or(|key| port.as_str() == key))
            .any(|(_, source)| matches!(outputs.get(source), Some(Ok(tree)) if holds(tree, test)))
    };
    if given(None, &|value| matches!(value, Value::Null)) {
        // These cannot be told from the new ones by looking at the result.
        let zero = given(
            Some("b"),
            &|value| matches!(value, Value::Number(n) if *n == 0.),
        );
        return (node.kind == NodeKind::Divide && zero)
            .then(|| "割る数に 0 があり、その結果を空（Null）にしました。".into());
    }
    let mut missing = tree.branches.iter().flat_map(|(path, values)| {
        values
            .iter()
            .enumerate()
            .filter(|(_, value)| matches!(value, Value::Null))
            .map(move |(index, _)| (path, index))
    });
    let (path, index) = missing.next()?;
    Some(format!(
        "{} 個の値を計算できず、空（Null）にしました。割る数が 0 です。最初の位置: {}[{index}]",
        missing.count() + 1,
        dt::path_text(path)
    ))
}

pub(crate) fn evaluate_node(
    node: &Node,
    outputs: &Outputs,
    cancel: &dyn Fn() -> bool,
) -> Result<Tree, String> {
    // A fixed node returns its stored value and never runs its (cut) upstream computation.
    if let Some(baked) = &node.baked {
        return crate::baked::decode_tree(&baked.data, cancel);
    }
    if node.kind == NodeKind::DataRecorder {
        return Err("データレコーダーはトップレベルのセッションでのみ使用できます。".into());
    }
    if node.kind == NodeKind::DataDam {
        return Err("データダムは現在、通常グラフの評価セッションでのみ使えます。".into());
    }
    let inputs = node_inputs(node, outputs, cancel)?;
    if node.kind == NodeKind::PointComponent
        && inputs
            .first()
            .is_some_and(|points| points.branches.is_empty())
    {
        // A coordinate projection cannot gain paths from the axis setting.
        // Explicit empty point branches still follow ordinary branch matching.
        cancelled(cancel)?;
        return Ok(Tree::default());
    }
    if node.kind == NodeKind::SetDispatch
        && inputs.iter().take(2).all(|tree| tree.branches.is_empty())
    {
        // Neither data input has a branch. The legacy side setting is not
        // a data source and must not synthesize an empty root in either lane.
        cancelled(cancel)?;
        return Ok(Tree::default());
    }
    if crate::optimization_nodes::is_kind(node.kind) {
        let inputs: Vec<_> = inputs.into_iter().map(Cow::into_owned).collect();
        return checked_tree(
            crate::optimization_nodes::run(node, &inputs, cancel)?,
            cancel,
        );
    }
    if crate::data_tree_nodes::is_tree_kind(node.kind) {
        return checked_tree(
            crate::data_tree_nodes::run_tree_borrowed(node, &inputs, cancel)?,
            cancel,
        );
    }
    if crate::gh_sets::is_tree_kind(node.kind) {
        let inputs: Vec<_> = inputs.into_iter().map(Cow::into_owned).collect();
        return checked_tree(crate::gh_sets::run_tree(node, &inputs, cancel)?, cancel);
    }
    if node.kind == NodeKind::Flatten || node.kind == NodeKind::Graft {
        let t = inputs.first().ok_or("入力がありません。")?;
        let result = if node.kind == NodeKind::Flatten {
            dt::flatten(t)
        } else {
            dt::graft(t)
        }?;
        return checked_tree(result, cancel);
    }
    if node.kind == NodeKind::Output || node.kind == NodeKind::Reroute {
        return checked_tree(
            inputs
                .into_iter()
                .next()
                .ok_or("形状がありません。")?
                .into_owned(),
            cancel,
        );
    }
    // テキストパネル: the text is in `script` and it has no inputs (see `text_nodes`).
    if node.kind == NodeKind::TextPanel {
        let text = crate::text_nodes::panel_value(&node.script)?;
        return checked_tree(Tree::single(text), cancel);
    }
    if node.kind == NodeKind::ExactStepImport {
        return checked_tree(crate::nurbs_nodes::read_step(&node.script, cancel)?, cancel);
    }
    if node.kind == NodeKind::SolidcraftCommand {
        let inputs: Vec<_> = inputs.into_iter().map(Cow::into_owned).collect();
        return checked_tree(
            crate::solidcraft_link::run_commands(
                &node.script,
                node.inputs.contains_key("breps"),
                &inputs,
                cancel,
            )?,
            cancel,
        );
    }
    if node.kind == NodeKind::Exact3dmImport {
        return checked_tree(
            crate::nurbs_nodes::read_3dm_breps(&node.script, cancel)?,
            cancel,
        );
    }
    if node.kind == NodeKind::ExactStepExport {
        let inputs: Vec<_> = inputs.into_iter().map(Cow::into_owned).collect();
        let bytes = crate::nurbs_nodes::step_text(&inputs, cancel)?.len();
        return checked_tree(Tree::single(Value::Number(bytes as f64)), cancel);
    }
    // 拘束スケッチ: the sketch text is in `script` (see `sketch_nodes`).
    if node.kind == NodeKind::ExactSketch {
        let mode = inputs
            .first()
            .and_then(|t| t.branches.values().flatten().next())
            .map(Value::number)
            .transpose()?
            .unwrap_or(0.);
        return checked_tree(
            crate::sketch_nodes::run(&node.script, mode as usize, cancel)?,
            cancel,
        );
    }
    // ケージ編集: the edit list is in `script` (see `nurbs_nodes::run_cage_edit`).
    if node.kind == NodeKind::SubdCageEdit {
        let inputs: Vec<_> = inputs.into_iter().map(Cow::into_owned).collect();
        return checked_tree(
            crate::nurbs_nodes::run_cage_edit(node, &inputs, cancel)?,
            cancel,
        );
    }
    // Gコード nodes work on whole trees of G-code jobs (see `gcode_nodes.rs`).
    if crate::gcode_nodes::is_kind(node.kind) {
        let inputs: Vec<_> = inputs.into_iter().map(Cow::into_owned).collect();
        return checked_tree(crate::gcode_nodes::run(node, &inputs, cancel)?, cancel);
    }
    // ファイル読み込み: the path is in `script`; scale, centre and bed come from its inputs.
    if node.kind == NodeKind::ImportMesh {
        let scale = first_number(inputs.first().ok_or("倍率の入力がありません。")?)?;
        let center = first_number(inputs.get(1).ok_or("中心の入力がありません。")?)? != 0.;
        let bed = first_number(inputs.get(2).ok_or("床の入力がありません。")?)? != 0.;
        let mut mesh = crate::import::read_file(&node.script, cancel)?;
        crate::import::place(&mut mesh, scale, center, bed)?;
        let values = as_mesh(mesh, cancel)?;
        return checked_tree(
            Tree {
                branches: BTreeMap::from([(vec![0], values)]),
            },
            cancel,
        );
    }
    if node.kind == NodeKind::InsertItems
        && inputs
            .first()
            .is_some_and(|target| target.branches.is_empty())
    {
        // Index and payload settings cannot create a missing target path.
        // A present empty branch still accepts an insertion at index zero.
        return checked_tree(Tree::default(), cancel);
    }
    let formula = if node.kind == NodeKind::Expression {
        Some(expression_cache::compile_cached(&node.script)?)
    } else {
        None
    };
    // The implicit formula node parses its text once; every grid sample reuses it.
    let implicit_formula = if node.kind == NodeKind::ImplicitFormula {
        Some(crate::expr::parse(&node.script)?)
    } else {
        None
    };
    let curve_list = crate::curve_nodes::is_list_kind(node.kind);
    let list_kind = crate::node_access::uses_list_access(node.kind);
    let matching = node
        .params
        .get(dt::MATCH_PARAM)
        .copied()
        .map(dt::MatchMode::from_number)
        .transpose()?;
    let item_mode = matching.unwrap_or(dt::MatchMode::Longest);
    // A single branch is broadcast to the multi-branch input's paths. It does not add an
    // accidental extra root branch when one of the inputs has been grafted.
    // Old .morph files omit MATCH_PARAM and keep the original exact-path behaviour.
    // When a matching mode is selected, use ordinal branch matching instead.
    let use_ordinal = matching.is_some() || crate::node_access::uses_ordinal_matching(node.kind);
    let mut ordinal;
    let mut legacy;
    let matched: &mut dyn Iterator<Item = dt::BranchMatch<'_>> = if use_ordinal {
        let borrowed: Vec<_> = inputs.iter().map(|tree| tree.as_ref()).collect();
        ordinal = dt::branch_matches(&borrowed)?;
        &mut ordinal
    } else {
        let mut paths = BTreeSet::new();
        for tree in inputs
            .iter()
            .filter(|t| t.branches.len() > 1 || t.branches.keys().any(|p| p.as_slice() != [0]))
        {
            paths.extend(tree.branches.keys().cloned());
        }
        if paths.is_empty() {
            for tree in &inputs {
                paths.extend(tree.branches.keys().cloned());
            }
        }
        legacy = paths.into_iter().map(|path| {
            let lists: Vec<&[Value]> = inputs
                .iter()
                .map(|t| {
                    t.branches
                        .get(&path)
                        .or_else(|| {
                            if t.branches.len() == 1 {
                                t.branches.values().next()
                            } else {
                                None
                            }
                        })
                        .map(Vec::as_slice)
                        .unwrap_or(&[])
                })
                .collect();
            dt::BranchMatch { path, lists }
        });
        &mut legacy
    };
    // Both matchers yield unique paths in ascending order (master keys then
    // the extension past the last key, or a BTreeSet). Collect the branches
    // and bulk-build the map once instead of searching it twice per branch.
    // The reference-only `args` scratch is local to this node invocation. Its capacity
    // is bounded by ItemMatches' 64-port admission limit, and it drops on all exits.
    let mut args = Vec::new();
    let mut result: Vec<(dt::Path, Vec<Value>)> = Vec::new();
    let mut total_items = 0usize;
    let mut total_weight = 0usize;
    let mut divided_by_zero = false;
    for dt::BranchMatch { path, lists } in matched {
        cancelled(cancel)?;
        total_weight = total_weight.saturating_add(path.len() + 1);
        if total_weight > MAX_TOTAL_WEIGHT / 2 || result.len() >= MAX_ITEMS {
            return Err("データツリーの枝数または容量が上限を超えました。".into());
        }
        let values = (|| -> Result<Vec<Value>, String> {
            // Empty lists are data, including non-leading lists such as cut parameters
            // or edit indices. Only a missing FirstItem scalar setting suppresses a
            // list adapter. SingleItem adapters must validate their exact cardinality.
            let skip = if matches!(node.kind, NodeKind::Merge | NodeKind::Loft) {
                lists.iter().any(|v| v.is_empty())
            } else if list_kind {
                lists.iter().enumerate().any(|(index, values)| {
                    values.is_empty()
                        && crate::node_access::for_input(node.kind, index)
                            == Some(crate::node_access::InputAccess::FirstItem)
                })
            } else {
                lists.iter().any(|v| v.is_empty())
            };
            if skip {
                return Ok(Vec::new());
            }
            let values = if node.kind == NodeKind::Merge {
                vec![Value::Mesh(merge_meshes(lists[0], cancel)?)]
            } else if node.kind == NodeKind::Loft {
                let cap = lists
                    .get(1)
                    .and_then(|v| v.first())
                    .ok_or("端面の設定がありません。")?
                    .number()?
                    != 0.;
                vec![Value::Mesh(Arc::new(loft(lists[0], cap, cancel)?))]
            } else if crate::data_tree_nodes::is_list_kind(node.kind) {
                crate::data_tree_nodes::run_list(
                    node.kind,
                    &lists,
                    MAX_ITEMS.saturating_sub(total_items),
                    (MAX_TOTAL_WEIGHT / 2).saturating_sub(total_weight),
                    cancel,
                )?
            } else if crate::math_nodes::is_list_kind(node.kind) {
                crate::math_nodes::run_list(node.kind, &lists, cancel)?
            } else if let Some(batch) = crate::math_nodes::try_point_frame_batch(
                node.kind,
                &lists,
                item_mode,
                MAX_ITEMS.saturating_sub(total_items),
                (MAX_TOTAL_WEIGHT / 2).saturating_sub(total_weight),
                cancel,
            ) {
                let values = batch?;
                // Only weight-one, single-output point nodes enter this path.
                total_weight = total_weight.saturating_add(values.len());
                values
            } else if node.kind == NodeKind::BioSpaceColonization {
                crate::biomorph::run_colonization(
                    &lists,
                    (MAX_TOTAL_WEIGHT / 2).saturating_sub(total_weight),
                    MAX_ITEMS.saturating_sub(total_items),
                    cancel,
                )?
            } else if crate::generative::is_list(node.kind) {
                crate::generative::run_list(node.kind, &lists, cancel)?
            } else if node.kind == NodeKind::MeshConstruct {
                crate::mesh_fabrication::run_list(&lists, cancel)?
            } else if crate::mesh_generation::is_list_kind(node.kind) {
                crate::mesh_generation::run_list(node.kind, &lists, cancel)?
            } else if crate::physics_nodes::is_list_kind(node.kind) {
                crate::physics_nodes::run_list(node.kind, &lists, cancel)?
            } else if crate::nurbs_nodes::is_list_kind(node.kind) {
                crate::nurbs_nodes::run_list(node.kind, &lists, cancel)?
            } else if crate::nodes_shape::is_list_kind(node.kind) {
                crate::nodes_shape::run_list(node.kind, &lists, cancel)?
            } else if crate::gh_display::is_list_kind(node.kind) {
                crate::gh_display::run_list(node.kind, &lists, cancel)?
            } else if crate::gh_coordinates::is_list_kind(node.kind) {
                crate::gh_coordinates::run_list(node.kind, &lists, cancel)?
            } else if crate::gh_curve_surface::is_list_kind(node.kind) {
                crate::gh_curve_surface::run_list(node.kind, &lists, cancel)?
            } else if crate::gh_gaps2::is_list_kind(node.kind) {
                crate::gh_gaps2::run_list(node.kind, &lists, cancel)?
            } else if crate::point_cloud::is_list_kind(node.kind) {
                crate::point_cloud::run_list(node.kind, &lists, cancel)?
            } else if crate::gh_extra::is_list_kind(node.kind) {
                crate::gh_extra::run_list(node.kind, &lists, cancel)?
            } else if crate::scientific::is_kind(node.kind) {
                crate::scientific::run(node.kind, &lists, cancel)?
            } else if crate::gh_sets::is_list_kind(node.kind) {
                crate::gh_sets::run_list(node.kind, &lists, cancel)?
            } else if crate::gh_maths::is_list_kind(node.kind) {
                crate::gh_maths::run_list(node.kind, &lists, cancel)?
            } else if crate::gh_vector::is_list_kind(node.kind) {
                crate::gh_vector::run_list(node.kind, &lists, cancel)?
            } else if crate::text_nodes::is_list_kind(node.kind) {
                crate::text_nodes::run_list(node.kind, &lists, cancel)?
            } else if curve_list {
                crate::curve_nodes::run_list(node.kind, &lists, cancel)?
            } else if list_kind {
                crate::gh_nodes::run_list(node.kind, &lists, cancel)?
            } else {
                let mut matches =
                    dt::ItemMatches::new(&lists, item_mode, MAX_ITEMS.saturating_sub(total_items))?;
                let mut values = Vec::new();
                // The original matcher has already enforced cardinality and item
                // limits. Only dense, weight-one Maths/Vector results can bypass
                // item dispatch; every other operation uses the original path.
                let count = matches.cardinality();
                let batch = if item_mode != dt::MatchMode::Cross
                    && formula.is_none()
                    && implicit_formula.is_none()
                    && count <= (MAX_TOTAL_WEIGHT / 2).saturating_sub(total_weight)
                {
                    crate::math_nodes::batch::try_dense(node.kind, &lists, count, cancel)
                } else {
                    None
                };
                if let Some(batch) = batch {
                    values = batch?;
                    total_weight = total_weight.saturating_add(values.len());
                } else {
                    let exact_kernel = crate::nurbs_nodes::is_kind(node.kind);
                    let mut processed = 0usize;
                    while matches.next_into(&mut args) {
                        cancelled(cancel)?;
                        if passes_null(node.kind) {
                            let missing = args.iter().any(|value| matches!(value, Value::Null));
                            let by_zero = !missing
                                && node.kind == NodeKind::Divide
                                && num(&args, 1)? == 0.;
                            if missing || by_zero {
                                divided_by_zero |= by_zero;
                                total_weight = total_weight.saturating_add(Value::Null.weight());
                                values.push(Value::Null);
                                continue;
                            }
                        }
                        // Exact B-rep operations cost milliseconds per item; a huge list
                        // (for example a pattern with thousands of curves) would run for minutes.
                        processed += 1;
                        if exact_kernel && processed > MAX_EXACT_KERNEL_ITEMS {
                            return Err(format!(
                                "精密ノードで一度に処理できるのは {MAX_EXACT_KERNEL_ITEMS} 個までです。入力を減らしてください。"
                            ));
                        }
                        preflight_run(
                            node.kind,
                            &args,
                            (MAX_TOTAL_WEIGHT / 2).saturating_sub(total_weight),
                            MAX_ITEMS.saturating_sub(total_items.saturating_add(values.len())),
                        )?;
                        let made = match (&formula, &implicit_formula) {
                            (_, Some(f)) => crate::implicit::run_formula(f, &args, cancel)?,
                            (Some(f), None) => vec![Value::Number(f.eval([
                                num(&args, 0)?,
                                num(&args, 1)?,
                                num(&args, 2)?,
                                num(&args, 3)?,
                            ])?)],
                            (None, None) => run(node.kind, &args, cancel)?,
                        };
                        if values.len().saturating_add(made.len()) > MAX_ITEMS {
                            return Err(
                                "生成データが多すぎます。数列や配列の個数を減らしてください。".into(),
                            );
                        }
                        for value in &made {
                            total_weight = total_weight.saturating_add(value.weight());
                        }
                        if total_weight > MAX_TOTAL_WEIGHT / 2 {
                            return Err(
                            "1 つのノードの形状が大きすぎます。分割数や配列の個数を減らしてください。"
                                .into(),
                        );
                        }
                        values.extend(made);
                    }
                }
                values
            };
            if matches!(node.kind, NodeKind::Merge | NodeKind::Loft) || list_kind {
                for value in &values {
                    total_weight = total_weight.saturating_add(value.weight());
                }
                if total_weight > MAX_TOTAL_WEIGHT / 2 {
                    return Err("生成形状が大きすぎます。断面や分割数を減らしてください。".into());
                }
            }
            total_items = total_items.saturating_add(values.len());
            if total_items > MAX_ITEMS {
                return Err("生成データの個数が上限を超えました。".into());
            }
            Ok(values)
        })()
        .map_err(|e| format!("枝 {}: {e}", dt::path_text(&path)))?;
        result.push((path, values));
    }
    // With no usable value left, a division by zero stops the graph as it always has.
    if divided_by_zero
        && let Some((path, _)) = result.iter().find(|(_, values)| !values.is_empty())
        && result
            .iter()
            .flat_map(|(_, values)| values)
            .all(|value| matches!(value, Value::Null))
    {
        return Err(format!("枝 {}: {DIVISION_BY_ZERO}", dt::path_text(path)));
    }
    checked_tree(
        Tree {
            branches: result.into_iter().collect(),
        },
        cancel,
    )
}
const DIVISION_BY_ZERO: &str = "ゼロでは割れません。B を 0 以外にしてください。";
pub(crate) fn checked_tree(tree: Tree, cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    if tree.branches.len() > MAX_ITEMS || tree.branches.keys().any(|p| p.len() > 32) {
        return Err(
            "データツリーが大きすぎるか深すぎます。フラット化で階層を整理してください。".into(),
        );
    }
    if tree.item_count() > MAX_ITEMS || tree.weight() > MAX_TOTAL_WEIGHT / 2 {
        return Err("生成データが上限を超えました。分割数や配列の個数を減らしてください。".into());
    }
    for value in tree.branches.values().flatten() {
        cancelled(cancel)?;
        match value {
            Value::Number(v) if !v.is_finite() => {
                return Err("計算結果が有限の数値ではありません。".into());
            }
            Value::Point(p) if !finite_point(*p) => return Err("点の座標が無効です。".into()),
            Value::Curve(c)
                if c.points.len() > MAX_VERTICES || c.points.iter().any(|p| !finite_point(*p)) =>
            {
                return Err("曲線の座標または大きさが無効です。".into());
            }
            Value::Mesh(m) => validate_mesh(m, cancel)?,
            Value::Path(p) => dt::validate_path(p)?,
            _ => {}
        }
    }
    Ok(tree)
}

fn preflight_run(
    kind: NodeKind,
    args: &[&Value],
    remaining_weight: usize,
    remaining_items: usize,
) -> Result<(), String> {
    let (weight, items) = match kind {
        NodeKind::OrientThreePoints | NodeKind::ApplyAffineMatrix => (shape(args)?.weight(), 1),
        NodeKind::LinearArray | NodeKind::RadialArray => {
            let count = num(args, 1)? as usize;
            (shape(args)?.weight().saturating_mul(count), count)
        }
        NodeKind::Move
        | NodeKind::Rotate
        | NodeKind::Scale
        | NodeKind::ScaleXyz
        | NodeKind::OrientFrames
        | NodeKind::OrientDirectionAtPoints
        | NodeKind::ProjectPlane
        | NodeKind::ProjectAlongPlane
        | NodeKind::BoxMapAxisAligned
        | NodeKind::MoveByVector
        | NodeKind::RotateInPlane
        | NodeKind::ScaleAtPoint
        | NodeKind::ScaleInFrame
        | NodeKind::MirrorInPlane
        | NodeKind::ShearInFrame
        | NodeKind::BoxMapOriented
        | NodeKind::Twist
        | NodeKind::Wave => (shape(args)?.weight(), 1),
        NodeKind::Mirror => {
            let source = shape(args)?;
            let copies = if num(args, 2)? == 0. { 1 } else { 2 };
            // Mesh copies are merged into one value; point and curve copies
            // remain separate items. Reflect-only needs exactly one copy.
            let items = if matches!(source, Value::Mesh(_)) {
                1
            } else {
                copies
            };
            (source.weight().saturating_mul(copies), items)
        }
        NodeKind::BoxArray => {
            let count = (num(args, 1)? * num(args, 2)? * num(args, 3)?).clamp(0., 1024.) as usize;
            (shape(args)?.weight().saturating_mul(count), count)
        }
        NodeKind::Series | NodeKind::Range => {
            let count = generation_count(num(args, 2)?, MAX_ITEMS)?;
            (count, count)
        }
        NodeKind::GhRange => {
            let count = generation_count(num(args, 2)?, MAX_ITEMS - 1)? + 1;
            (count, count)
        }
        NodeKind::ConstructDomain => (2, 2),
        NodeKind::RandomNormal => {
            let count = num(args, 0)? as usize;
            (count, count)
        }
        NodeKind::Random | NodeKind::Populate => {
            let count = generation_count(num(args, 0)?, MAX_ITEMS)?;
            (count, count)
        }
        NodeKind::NoiseDeform
        | NodeKind::MeshFlip
        | NodeKind::MeshSmooth
        | NodeKind::MeshOnBed
        | NodeKind::MeshUnify => (shape(args)?.weight(), 1),
        NodeKind::CurveDivide => {
            // Saturate: a huge requested count must fail the budget below, not overflow.
            let count = (num(args, 1)? as usize).saturating_add(1);
            (count, count)
        }
        // Outer and inner copies plus the stitched rim.
        NodeKind::Shell => (shape(args)?.weight().saturating_mul(3), 1),
        k if crate::mesh_generation::is_item_kind(k) => crate::mesh_generation::estimate(k, args)?,
        k if crate::implicit_fields::is_kind(k) => crate::implicit_fields::estimate(k, args)?,
        k if crate::implicit::is_kind(k) => crate::implicit::estimate(k, args)?,
        k if crate::mathematical_surfaces::is_kind(k) => {
            crate::mathematical_surfaces::estimate(k, args)?
        }
        k if crate::matter::is_kind(k) => crate::matter::estimate(k, args)?,
        NodeKind::BioCoiledShell => crate::biomorph::estimate_shell(args)?,
        NodeKind::OrigamiMiura | NodeKind::OrigamiMiuraCreases => {
            crate::origami::estimate(kind, args)?
        }
        k if crate::generative::is_kind(k) => crate::generative::estimate(k, args)?,
        k if crate::bio_patterns::is_kind(k) => crate::bio_patterns::estimate(k, args)?,
        k if crate::field_nodes::is_kind(k) => crate::field_nodes::estimate(k, args)?,
        k if crate::genesis::is_kind(k) => crate::genesis::estimate(k, args)?,
        k if crate::nodes_shape::is_kind(k) => crate::nodes_shape::estimate(k, args)?,
        k if crate::mechanism_nodes::is_kind(k) => crate::mechanism_nodes::estimate(k, args)?,
        _ => (0, 1),
    };
    if weight > remaining_weight || items > remaining_items {
        return Err("配列や数列の結果が大きすぎます。生成前に停止しました。個数や分割数を減らしてください。".into());
    }
    Ok(())
}
fn first_number(tree: &Tree) -> Result<f64, String> {
    tree.branches
        .values()
        .flatten()
        .next()
        .ok_or("数値を入力してください。")?
        .number()
}
pub(crate) fn cancelled(stop: &dyn Fn() -> bool) -> Result<(), String> {
    if stop() {
        Err("計算を停止しました。".into())
    } else {
        Ok(())
    }
}
/// Check generator cardinality before casting or allocating.
pub(crate) fn generation_count(value: f64, max: usize) -> Result<usize, String> {
    if !value.is_finite() || value < 0. || value > max as f64 || value.fract() != 0. {
        return Err("生成個数が範囲外です。".into());
    }
    Ok(value as usize)
}

/// Reserve exactly once and surface capacity/allocation failures as node errors.
pub(crate) fn generation_buffer<T>(count: usize) -> Result<Vec<T>, String> {
    let mut out = Vec::new();
    out.try_reserve_exact(count)
        .map_err(|_| "生成データのメモリを確保できません。".to_owned())?;
    Ok(out)
}

pub(crate) fn num(a: &[&Value], i: usize) -> Result<f64, String> {
    a.get(i).ok_or("数値の入力がありません。")?.number()
}
pub(crate) fn shape<'a>(a: &[&'a Value]) -> Result<&'a Value, String> {
    a.first()
        .copied()
        .ok_or_else(|| "形状を接続してください。".into())
}
fn curve(a: &[&Value]) -> Result<Arc<Curve>, String> {
    match shape(a)? {
        Value::Curve(c) => Ok(c.clone()),
        _ => Err("曲線を接続してください。".into()),
    }
}
pub(crate) fn as_mesh(mesh: Mesh, cancel: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    validate_mesh(&mesh, cancel)?;
    Ok(vec![Value::Mesh(Arc::new(mesh))])
}
/// Validate and forward an already-owned immutable triangle preview without
/// cloning its vertices or faces. Other mesh producers still use `as_mesh`.
pub(crate) fn as_shared_mesh(
    mesh: &Arc<Mesh>,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    validate_mesh(mesh, cancel)?;
    Ok(vec![Value::Mesh(Arc::clone(mesh))])
}

#[cfg(test)]
mod shared_mesh_tests {
    use super::*;

    #[test]
    fn shared_preview_reuses_buffers_and_keeps_validation() {
        let mesh = Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        });
        let output = as_shared_mesh(&mesh, &|| false).unwrap();
        let [Value::Mesh(result)] = output.as_slice() else {
            panic!("one mesh expected");
        };
        assert!(Arc::ptr_eq(&mesh, result));
        assert!(as_shared_mesh(&mesh, &|| true).is_err());

        let bad_index = Arc::new(Mesh {
            vertices: mesh.vertices.clone(),
            triangles: vec![[0, 1, 3]],
        });
        assert!(as_shared_mesh(&bad_index, &|| false).is_err());
        let degenerate = Arc::new(Mesh {
            vertices: mesh.vertices.clone(),
            triangles: vec![[0, 1, 1]],
        });
        assert!(as_shared_mesh(&degenerate, &|| false).is_err());
    }
}

pub(crate) fn as_curve(points: Vec<[f64; 3]>, closed: bool) -> Result<Vec<Value>, String> {
    if points.iter().any(|p| !finite_point(*p)) {
        return Err("曲線の座標が大きすぎます。".into());
    }
    let geometry = crate::curve_geometry::CurveGeometry::nurbs(
        crate::curve_geometry::NurbsCurve::polyline(points.clone(), closed)?,
    );
    Ok(vec![Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(geometry),
    }))])
}

pub(crate) fn run(
    kind: NodeKind,
    a: &[&Value],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    use NodeKind::*;
    match kind {
        k if crate::implicit_fields::is_kind(k) => crate::implicit_fields::run(k, a, cancel),
        k if crate::implicit::is_kind(k) => crate::implicit::run(k, a, cancel),
        k if crate::mesh_generation::is_item_kind(k) => {
            crate::mesh_generation::run_item(k, a, cancel)
        }
        k if crate::mesh_fields::is_kind(k) => crate::mesh_fields::run(k, a, cancel),
        k if crate::mathematical_surfaces::is_kind(k) => {
            crate::mathematical_surfaces::run(k, a, cancel)
        }
        k if crate::curve_nodes::is_curve_kind(k) => crate::curve_nodes::run_item(k, a, cancel),
        k if crate::gh_gaps::is_kind(k) => crate::gh_gaps::run_item(k, a, cancel),
        k if crate::gh_gaps2::is_item_kind(k) => crate::gh_gaps2::run_item(k, a, cancel),
        k if crate::gh_coordinates::is_item_kind(k) => {
            crate::gh_coordinates::run_item(k, a, cancel)
        }
        k if crate::gh_params_mesh::is_kind(k) => crate::gh_params_mesh::run_item(k, a, cancel),
        k if crate::gh_display::is_item_kind(k) => crate::gh_display::run_item(k, a, cancel),
        k if crate::gh_curve_surface::is_item_kind(k) => {
            crate::gh_curve_surface::run_item(k, a, cancel)
        }
        k if crate::gh_flow::is_item_kind(k) => crate::gh_flow::run_item(k, a, cancel),
        k if crate::gh_extra::is_item_kind(k) => crate::gh_extra::run_item(k, a, cancel),
        k if crate::gh_maths::is_item_kind(k) => crate::gh_maths::run_item(k, a, cancel),
        k if crate::gh_vector::is_item_kind(k) => crate::gh_vector::run_item(k, a, cancel),
        k if crate::text_nodes::is_kind(k) => crate::text_nodes::run_item(k, a, cancel),
        k if crate::time_view_nodes::is_kind(k) => crate::time_view_nodes::run(k, a, cancel),
        k if crate::nurbs_nodes::is_kind(k) => crate::nurbs_nodes::run(k, a, cancel),
        k if crate::bio_patterns::is_kind(k) => crate::bio_patterns::run_item(k, a, cancel),
        k if crate::field_nodes::is_kind(k) => crate::field_nodes::run_item(k, a, cancel),
        k if crate::matter::is_kind(k) => crate::matter::run(k, a, cancel),
        k if crate::physics_nodes::is_item_kind(k) => crate::physics_nodes::run_item(k, a, cancel),
        k if crate::mechanism_nodes::is_kind(k) => crate::mechanism_nodes::run(k, a, cancel),
        GenesisScopes | GenesisScopeIds | GenesisRelief => {
            crate::genesis::run_item(kind, a, cancel)
        }
        OrigamiMiura | OrigamiMiuraCreases => crate::origami::run(kind, a, cancel),
        BioCoiledShell => crate::biomorph::run_shell(a, cancel),
        Number => Ok(vec![Value::Number(num(a, 0)?)]),
        Add | Multiply | Divide => {
            let x = num(a, 0)?;
            let y = num(a, 1)?;
            if kind == Divide && y == 0. {
                return Err(DIVISION_BY_ZERO.into());
            }
            let v = match kind {
                Add => x + y,
                Multiply => x * y,
                _ => x / y,
            };
            if !v.is_finite() {
                return Err("計算結果が大きすぎます。".into());
            }
            Ok(vec![Value::Number(v)])
        }
        Subtract | Power | Min | Max | Modulo => {
            let x = num(a, 0)?;
            let y = num(a, 1)?;
            let v = match kind {
                Subtract => x - y,
                Min => ordered_min(x, y),
                Max => ordered_max(x, y),
                Modulo => {
                    if y == 0. {
                        return Err(
                            "ゼロでの剰余は計算できません。B を 0 以外にしてください。".into()
                        );
                    }
                    let remainder = x.rem_euclid(y);
                    let bound = y.abs();
                    // A negative tiny remainder can round up to the divisor.
                    // Keep the closest representable value inside [0, |B|).
                    if remainder == bound {
                        bound.next_down()
                    } else {
                        remainder
                    }
                }
                _ => {
                    if x == 0. && y < 0. {
                        return Err(
                            "0 を負の指数でべき乗できません。底か指数を変えてください。".into()
                        );
                    }
                    if x < 0. && (y - y.round()).abs() > 1e-9 {
                        return Err("負の数は整数の指数でだけ累乗できます。".into());
                    }
                    x.powf(y)
                }
            };
            if !v.is_finite() {
                return Err("計算結果が大きすぎます。".into());
            }
            Ok(vec![Value::Number(v)])
        }
        Abs => Ok(vec![Value::Number(num(a, 0)?.abs())]),
        Sine => {
            let x = num(a, 0)?;
            let amp = num(a, 1)?;
            let frequency = num(a, 2)?;
            let phase = num(a, 3)?.to_radians();
            let v = amp * (TAU * frequency * x + phase).sin();
            if !v.is_finite() {
                return Err("計算結果が大きすぎます。".into());
            }
            Ok(vec![Value::Number(v)])
        }
        Range => {
            let start = num(a, 0)?;
            let end = num(a, 1)?;
            let count = generation_count(num(a, 2)?, MAX_ITEMS)?;
            let mut out = generation_buffer(count)?;
            let span = end - start;
            for i in 0..count {
                if i % 256 == 0 {
                    cancelled(cancel)?;
                }
                let value = if count == 1 {
                    start
                } else if i + 1 == count {
                    end
                } else {
                    let offset = span * i as f64 / (count - 1) as f64;
                    // An underflowed offset can lose the correct rounding of
                    // the final value. Keep the legacy formula elsewhere.
                    if i != 0 && span != 0. && offset.abs() < f64::MIN_POSITIVE {
                        crate::number_interpolation::lerp(start, end, i as f64 / (count - 1) as f64)
                    } else {
                        start + offset
                    }
                };
                if !value.is_finite() {
                    return Err("計算結果が有限の数値ではありません。".into());
                }
                out.push(Value::Number(value));
            }
            Ok(out)
        }
        Series => {
            let start = num(a, 0)?;
            let step = num(a, 1)?;
            let count = generation_count(num(a, 2)?, MAX_ITEMS)?;
            let mut out = generation_buffer(count)?;
            for i in 0..count {
                if i % 256 == 0 {
                    cancelled(cancel)?;
                }
                // A subnormal step may round when its product becomes normal,
                // before cancellation by start. Fuse only that exceptional
                // path; ordinary Series results retain their old rounding.
                let value = if step.is_subnormal() {
                    step.mul_add(i as f64, start)
                } else {
                    start + step * i as f64
                };
                if !value.is_finite() {
                    return Err("計算結果が有限の数値ではありません。".into());
                }
                out.push(Value::Number(value));
            }
            Ok(out)
        }
        Point => Ok(vec![Value::Point([num(a, 0)?, num(a, 1)?, num(a, 2)?])]),
        Circle => {
            let r = num(a, 0)?;
            if !r.is_finite() || r <= 0. {
                return Err("円の半径には正の有限値が必要です。".into());
            }
            let n = generation_count(num(a, 1)?, MAX_VERTICES)?;
            if n < 1 {
                return Err("円の分割数は 1 以上にしてください。".into());
            }
            let geom = crate::curve_geometry::CurveGeometry::circle([0.; 3], [0., 0., 1.], r)?;
            // Keep the legacy angular sampling and vertex count for existing lofts/exports.
            let points = (0..n)
                .map(|i| {
                    let t = TAU * i as f64 / n as f64;
                    [r * t.cos(), r * t.sin(), 0.]
                })
                .collect();
            Ok(vec![Value::Curve(Arc::new(Curve {
                points,
                closed: true,
                geometry: Some(geom),
            }))])
        }
        Polygon => {
            let r = num(a, 0)?;
            if !r.is_finite() {
                return Err("多角形の半径には有限値が必要です。".into());
            }
            let n = generation_count(num(a, 1)?, MAX_VERTICES)?;
            if n < 1 {
                return Err("多角形の分割数は 1 以上にしてください。".into());
            }
            as_curve(
                (0..n)
                    .map(|i| {
                        let t = TAU * i as f64 / n as f64;
                        [r * t.cos(), r * t.sin(), 0.]
                    })
                    .collect(),
                true,
            )
        }
        Star => {
            let r = num(a, 0)?;
            let inner = num(a, 1)?;
            if !r.is_finite() || !inner.is_finite() {
                return Err("星形の半径と内半径には有限値が必要です。".into());
            }
            // A star emits two points per division; cap the doubled count.
            let n = generation_count(num(a, 2)?, MAX_VERTICES / 2)?;
            if n < 1 {
                return Err("星形の分割数は 1 以上にしてください。".into());
            }
            if inner >= r {
                return Err("内半径は外半径より小さくしてください。".into());
            }
            let points = n.saturating_mul(2);
            as_curve(
                (0..points)
                    .map(|i| {
                        let t = TAU * i as f64 / points as f64;
                        let radius = if i % 2 == 0 { r } else { inner };
                        [radius * t.cos(), radius * t.sin(), 0.]
                    })
                    .collect(),
                true,
            )
        }
        Rectangle => {
            let x = num(a, 0)? / 2.;
            let y = num(a, 1)? / 2.;
            as_curve(
                vec![[-x, -y, 0.], [x, -y, 0.], [x, y, 0.], [-x, y, 0.]],
                true,
            )
        }
        Helix => {
            let r = num(a, 0)?;
            let h = num(a, 1)?;
            let turns = num(a, 2)?;
            if !r.is_finite() || !h.is_finite() || !turns.is_finite() {
                return Err("螺旋の半径・高さ・回転数には有限値が必要です。".into());
            }
            // n + 1 sampled points; n is also the angle denominator.
            let n = generation_count(num(a, 3)?, MAX_VERTICES.saturating_sub(1))?;
            if n < 1 {
                return Err("螺旋の分割数は 1 以上にしてください。".into());
            }
            let geometry = crate::curve_geometry::CurveGeometry::helix(
                [0.; 3],
                [r, 0., 0.],
                [0., r, 0.],
                [0., 0., h],
                turns,
                0.,
            )?;
            let points = (0..=n)
                .map(|i| {
                    let t = i as f64 / n as f64;
                    let ang = t * turns * TAU;
                    [r * ang.cos(), r * ang.sin(), t * h]
                })
                .collect();
            Ok(vec![Value::Curve(Arc::new(Curve {
                points,
                closed: false,
                geometry: Some(geometry),
            }))])
        }
        Extrude => as_mesh(
            extrude(curve(a)?.as_ref(), num(a, 1)?, num(a, 2)? as usize, cancel)?,
            cancel,
        ),
        Revolve => as_mesh(
            revolve(curve(a)?.as_ref(), num(a, 1)?, num(a, 2)? as usize, cancel)?,
            cancel,
        ),
        Vase => as_mesh(
            vase(
                num(a, 0)?,
                num(a, 1)?,
                num(a, 2)?,
                num(a, 3)? as usize,
                num(a, 4)?,
                num(a, 5)? as usize,
                num(a, 6)? as usize,
                cancel,
            )?,
            cancel,
        ),
        Weave => as_mesh(
            crate::weave::generate(
                num(a, 0)? as usize,
                num(a, 1)? as usize,
                num(a, 2)?,
                num(a, 3)?,
                num(a, 4)? as u32,
                num(a, 5)? as usize,
                cancel,
            )?,
            cancel,
        ),
        Sphere => as_mesh(
            sphere(num(a, 0)?, num(a, 1)? as usize, num(a, 2)? as usize, cancel)?,
            cancel,
        ),
        Box => as_mesh(box_mesh(num(a, 0)?, num(a, 1)?, num(a, 2)?), cancel),
        Cylinder => as_mesh(
            cylinder(num(a, 0)?, num(a, 1)?, num(a, 2)? as usize, cancel)?,
            cancel,
        ),
        Cone => as_mesh(
            cone(num(a, 0)?, num(a, 1)?, num(a, 2)? as usize, cancel)?,
            cancel,
        ),
        Torus => as_mesh(
            torus(
                num(a, 0)?,
                num(a, 1)?,
                num(a, 2)? as usize,
                num(a, 3)? as usize,
                cancel,
            )?,
            cancel,
        ),
        Plane => as_mesh(
            plane(num(a, 0)?, num(a, 1)?, num(a, 2)? as usize, cancel)?,
            cancel,
        ),
        Move => {
            let d = [num(a, 1)?, num(a, 2)?, num(a, 3)?];
            Ok(vec![map_affine_shape(
                shape(a)?,
                |p| [p[0] + d[0], p[1] + d[1], p[2] + d[2]],
                cancel,
            )?])
        }
        Rotate => {
            let angle = num(a, 1)?;
            let rad = angle.to_radians();
            let axis = num(a, 2)? as usize;
            // Whole turns are the identity. A residual sine at 360 degrees
            // can otherwise push valid boundary coordinates beyond 1e9.
            if angle % 360. == 0. {
                return Ok(vec![map_affine_shape(shape(a)?, |p| p, cancel)?]);
            }
            Ok(vec![map_affine_shape(
                shape(a)?,
                axis_rotation(rad, axis),
                cancel,
            )?])
        }
        Scale => {
            let factor = num(a, 1)?;
            crate::gh_affine::validate_legacy_scale([factor; 3])?;
            Ok(vec![crate::gh_affine::map_oriented(
                shape(a)?,
                |p| [p[0] * factor, p[1] * factor, p[2] * factor],
                factor < 0.,
                cancel,
            )?])
        }
        ScaleXyz => {
            let f = [num(a, 1)?, num(a, 2)?, num(a, 3)?];
            crate::gh_affine::validate_legacy_scale(f)?;
            Ok(vec![crate::gh_affine::map_oriented(
                shape(a)?,
                |p| [p[0] * f[0], p[1] * f[1], p[2] * f[2]],
                crate::gh_affine::reverses(f),
                cancel,
            )?])
        }
        Mirror => mirror(shape(a)?, num(a, 1)? as usize, num(a, 2)? != 0., cancel),
        Twist => Ok(vec![crate::nodes_shape::deformation::legacy_twist(
            shape(a)?,
            num(a, 1)?.to_radians(),
            cancel,
        )?]),
        Wave => {
            let amp = num(a, 1)?;
            let wavelength = num(a, 2)?;
            let phase = num(a, 3)?.to_radians();
            Ok(vec![map_shape(
                shape(a)?,
                |p| {
                    [
                        p[0],
                        p[1],
                        p[2] + amp * (TAU * p[0] / wavelength + phase).sin(),
                    ]
                },
                cancel,
            )?])
        }
        LinearArray | RadialArray => {
            let source = shape(a)?;
            let count = num(a, 1)? as usize;
            if source.weight().saturating_mul(count) > MAX_TOTAL_WEIGHT / 2 {
                return Err(
                    "配列が大きすぎます。個数または元の形状の分割数を減らしてください。".into(),
                );
            }
            let mut values = Vec::with_capacity(count);
            for index in 0..count {
                cancelled(cancel)?;
                if index == 0 {
                    values.push(source.clone());
                    continue;
                }
                if kind == LinearArray {
                    let d = [
                        num(a, 2)? * index as f64,
                        num(a, 3)? * index as f64,
                        num(a, 4)? * index as f64,
                    ];
                    values.push(map_affine_shape(
                        source,
                        |p| [p[0] + d[0], p[1] + d[1], p[2] + d[2]],
                        cancel,
                    )?);
                } else {
                    let total = num(a, 2)?;
                    let divisor = if (total - 360.).abs() < 1e-9 {
                        count
                    } else {
                        count.saturating_sub(1).max(1)
                    };
                    let rad = total.to_radians() * index as f64 / divisor as f64;
                    values.push(map_affine_shape(source, axis_rotation(rad, 2), cancel)?);
                }
            }
            Ok(values)
        }
        RectGrid | TriangularGrid | HexGrid | RadialGrid | HexPanels | TriPanels | Voronoi2d
        | ConvexHull2d | ClosestPoint | MultiAttractor | CurveAttractor | GridArray
        | PointArray | Rotate3d | Shear | Taper | FractalTree | CylinderWrap | Delaunay2d
        | PopulateMesh | CurveArray | NoiseField | LifeGrid | ShapeMorph | InsetCell
        | MeshFacePanels | TruchetPattern | AsanohaPattern | ShippoPattern | PowerDiagram2d
        | LloydRelax2d | CrystalGrid | PenroseTriangles | TextilePlainWeave => {
            crate::generative::run_item(kind, a, cancel)
        }
        Random | Populate | Noise | NoiseDeform | Shell | OverhangCheck | Distance
        | PointComponent => crate::gh_nodes::run_item(kind, a, cancel),
        ArcCurve | Polyline | SmoothCurve | OffsetCurve | PointOnCurve | DivideCurve | Pipe
        | Sweep | SmoothMesh | Subdivide | WeldMesh | UnifyNormals | MeshInfo | TaperScale
        | Bend | GridArray3d | Gyroid | RevolvePoints => {
            crate::nodes_shape::run_item(kind, a, cancel)
        }
        PlaneSurface
        | NurbsPanel
        | SurfaceSoftMove
        | BilinearSurface
        | CylinderSurface
        | FrustumSurface
        | SphereSurface
        | TorusSurface
        | EvaluateSurface
        | SurfaceDirection
        | SurfaceNormalLine
        | SurfaceArea
        | SurfaceClosestPoint
        | SurfaceIsoCurve
        | DivideSurface
        | SurfaceMesh
        | BrepBox
        | BrepVolume
        | BrepArea
        | BrepIntersection
        | BrepMove
        | BrepFaces
        | BrepEdges
        | BrepVertices
        | BrepMesh
        | NurbsVase
        | RuledSurface
        | SurfaceExtrude
        | BrepUnion
        | BrepDifference
        | BrepOffset
        | SurfaceGaussianCurvature
        | SurfaceMeanCurvature
        | SurfacePrincipalCurvatures
        | SurfacePrincipalLines
        | SurfaceCurvatureDirections
        | SurfacePrincipalTrace
        | SurfaceNormalCurvature
        | SurfaceGeodesic
        | SurfaceUvCondition
        | SurfaceInsertKnot
        | SurfaceTranspose
        | SurfaceDomain
        | SurfaceDomainV
        | SurfaceFrameAt
        | SurfaceClosestDistance
        | SurfaceDomainBounds
        | SurfacePrincipalDirection
        | SurfaceReverseUv
        | SurfaceReparameterize => crate::surface_nodes::run(kind, a, cancel),
        MeshArea
        | MeshVolume
        | MeshCenter
        | MeshDimensions
        | MeshMass
        | MeshAudit
        | MeshVertices
        | MeshFaces
        | MeshNormals
        | MeshEdges
        | MeshBoundary
        | MeshClosest
        | MeshFlip
        | MeshWeldExact
        | MeshUnweld
        | MeshUnify
        | MeshSmooth
        | MeshTolerance
        | MeshSubdivide
        | MeshCatmullClark
        | MeshOnBed
        | MeshDeleteFace
        | MeshSelfContact
        | MeshThicknessSample
        | MeshBedFit
        | MeshCompact
        | MeshNonManifold
        | MeshContactPairs
        | MeshSplitPlane
        | MeshOrthogonalUnion
        | MeshOrthogonalDifference
        | MeshOrthogonalIntersection
        | MeshExactContactPairs
        | MeshBoundaryLoops
        | MeshIslands
        | MeshTopologyStats
        | MeshMinThickness => crate::mesh_fabrication::run_item(kind, a, cancel),
        PrintPreflight | PrintRiskFaces => crate::print_preflight::run(kind, a, cancel),
        MeshVertexNeighbours
        | MeshVertexFacets
        | MeshEdgeFacets
        | MeshFacetNeighbours
        | MeshVertexValenceAt
        | MeshFaceComponentIds
        | MeshBoundaryLoopIndices => crate::mesh_topology_queries::run(kind, a, cancel),
        MeshConstruct | Loft | Merge | Flatten | Graft | Output | Reroute | Script | Cluster
        | ListItem | ListLength | ReverseList | SortList | CullPattern | ShiftList | ConcatList
        | SubList | Bounds | Remap | Expression | GraphProfile | ImportMesh | Exact3dmImport
        | SimplifyTree | TrimTree | PruneTree | MergeTree | EntwineTree | FlipMatrix
        | UnflattenTree | PathMapper | PartitionList | TreeBranch | TreeItem | TreeStatistics
        | CullNth | CullIndex | DuplicateData | RepeatData | MassAddition | MassMultiplication
        | ReplaceItems | InsertItems | MemberIndex | RandomReduce | Jitter => {
            Err("このノードはリスト評価が必要です。".into())
        }
        other => crate::math_nodes::run_item(other, a, cancel),
    }
}

/// IEEE 754-2019 `minimum` for non-NaN inputs: equal zeros order -0 below +0.
/// `f64::min` leaves the sign of a zero tie unspecified.
pub(crate) fn ordered_min(a: f64, b: f64) -> f64 {
    if a == b {
        if a.is_sign_negative() { a } else { b }
    } else {
        a.min(b)
    }
}
/// IEEE 754-2019 `maximum` for non-NaN inputs: equal zeros order +0 above -0.
pub(crate) fn ordered_max(a: f64, b: f64) -> f64 {
    if a == b {
        if a.is_sign_negative() { b } else { a }
    } else {
        a.max(b)
    }
}
pub(crate) fn finite_point(p: [f64; 3]) -> bool {
    p.into_iter().all(|v| v.is_finite() && v.abs() <= 1e9)
}
pub(crate) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
pub(crate) fn validate_mesh(m: &Mesh, cancel: &dyn Fn() -> bool) -> Result<(), String> {
    validate_mesh_impl(m, cancel, false)
}

// Only the affine mapper may skip the vertex scan: it has already checked every
// output point with finite_point before constructing the mesh. The size, index
// and degeneracy checks are always performed, even for identity transforms.
fn validate_mesh_impl(
    m: &Mesh,
    cancel: &dyn Fn() -> bool,
    vertices_already_checked: bool,
) -> Result<(), String> {
    if m.vertices.len() > MAX_VERTICES || m.triangles.len() > MAX_TRIANGLES {
        return Err("メッシュが上限を超えています。分割数を減らしてください。".into());
    }
    if vertices_already_checked {
        // Preserve a cancellation checkpoint at the start of mesh validation.
        // Mapping checked cancellation every 256 vertices; faces check every 512.
        if !m.vertices.is_empty() {
            cancelled(cancel)?;
        }
    } else {
        for chunk in m.vertices.chunks(512) {
            cancelled(cancel)?;
            if chunk.iter().any(|p| !finite_point(*p)) {
                return Err("メッシュに無効な座標があります。".into());
            }
        }
    }
    for (index, t) in m.triangles.iter().enumerate() {
        if index % 512 == 0 {
            cancelled(cancel)?;
        }
        let [Some(a), Some(b), Some(c)] = t.map(|i| m.vertices.get(i as usize)) else {
            return Err("メッシュの頂点番号が無効です。".into());
        };
        if length(cross(sub(*b, *a), sub(*c, *a))) < 1e-12 {
            return Err("面積がゼロの面ができました。寸法や分割数を調整してください。".into());
        }
    }
    Ok(())
}
pub(crate) fn map_shape(
    v: &Value,
    f: impl Fn([f64; 3]) -> [f64; 3],
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    map_shape_impl(v, f, cancel, false)
}

fn map_shape_impl(
    v: &Value,
    f: impl Fn([f64; 3]) -> [f64; 3],
    cancel: &dyn Fn() -> bool,
    affine: bool,
) -> Result<Value, String> {
    let map = |points: &[[f64; 3]]| -> Result<Vec<[f64; 3]>, String> {
        let mut out = Vec::with_capacity(points.len());
        // Keep the exact old cancellation stride and point order. Hoist the
        // checkpoint out of the inner loop, with no intermediate point buffer.
        for chunk in points.chunks(256) {
            cancelled(cancel)?;
            for p in chunk {
                let q = f(*p);
                if !finite_point(q) {
                    return Err("変形後の座標が大きすぎます。値を小さくしてください。".into());
                }
                out.push(q);
            }
        }
        Ok(out)
    };
    match v {
        Value::Point(p) => {
            let q = f(*p);
            if !finite_point(q) {
                return Err("変形後の座標が無効です。".into());
            }
            Ok(Value::Point(q))
        }
        Value::Curve(c) => Ok(Value::Curve(Arc::new(Curve {
            points: map(&c.points)?,
            closed: c.closed,
            // Generic map may be nonlinear (twist, wave, noise). Never retain stale precision.
            geometry: None,
        }))),
        Value::Mesh(m) => {
            let mesh = Mesh {
                vertices: map(&m.vertices)?,
                triangles: m.triangles.clone(),
            };
            validate_mesh_impl(&mesh, cancel, affine)?;
            Ok(Value::Mesh(Arc::new(mesh)))
        }
        Value::Number(_) => Err("点・曲線・メッシュのいずれかを接続してください。".into()),
        Value::Surface(_) | Value::Solid(_) | Value::Brep(_) | Value::Cage(_) => Err(
            "精密曲面・B-rep・ケージは専用ノードで変換するか、明示的にメッシュ化してください。"
                .into(),
        ),
        Value::Gcode(_) | Value::Plane(_) | Value::Path(_) | Value::Null | Value::Text(_) => {
            Err("点・曲線・メッシュのいずれかを接続してください。".into())
        }
    }
}
pub(crate) fn map_affine_shape(
    v: &Value,
    f: impl Fn([f64; 3]) -> [f64; 3],
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    let mut mapped = map_shape_impl(v, &f, cancel, true)?;
    if let (Value::Curve(before), Value::Curve(after)) = (v, &mut mapped)
        && let Some(g) = &before.geometry
    {
        Arc::make_mut(after).geometry = Some(g.affine(&f)?);
    }
    Ok(mapped)
}
// Prepare invariant trigonometry once per affine operation, not per vertex or
// exact-curve control point. Keep the original arithmetic (including untouched
// axes and signed zero); a generic dense matrix would change those semantics.
fn axis_rotation(r: f64, axis: usize) -> impl Fn([f64; 3]) -> [f64; 3] {
    let (s, c) = r.sin_cos();
    move |p| rotate_with_trig(p, s, c, axis)
}
fn rotate(p: [f64; 3], r: f64, axis: usize) -> [f64; 3] {
    // Non-affine Twist has a different angle at every point.
    let (s, c) = r.sin_cos();
    rotate_with_trig(p, s, c, axis)
}
fn rotate_with_trig(p: [f64; 3], s: f64, c: f64, axis: usize) -> [f64; 3] {
    match axis {
        0 => [p[0], p[1] * c - p[2] * s, p[1] * s + p[2] * c],
        1 => [p[0] * c + p[2] * s, p[1], -p[0] * s + p[2] * c],
        _ => [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]],
    }
}
pub(crate) fn checked_size(vertices: usize, triangles: usize) -> Result<(), String> {
    if vertices > MAX_VERTICES || triangles > MAX_TRIANGLES {
        Err("形状が大きすぎます。分割数を減らしてください。".into())
    } else {
        Ok(())
    }
}
fn cylinder(
    radius: f64,
    height: f64,
    segments: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if segments < 3 {
        return Err("周の分割は 3 以上にしてください。".into());
    }
    if !radius.is_finite() || !height.is_finite() || radius <= 0. || height <= 0. {
        return Err("半径と高さには正の有限値が必要です。".into());
    }
    let vertex_count = segments.saturating_mul(2).saturating_add(2);
    let triangle_count = segments.saturating_mul(4);
    checked_size(vertex_count, triangle_count)?;
    cancelled(cancel)?;
    let mut m = Mesh {
        vertices: Vec::with_capacity(vertex_count),
        triangles: Vec::with_capacity(triangle_count),
    };
    // The two rings have identical XY positions. Reuse the first ring
    // without changing the legacy vertex or triangle order.
    for j in 0..segments {
        if j % 512 == 0 {
            cancelled(cancel)?;
        }
        let angle = TAU * j as f64 / segments as f64;
        m.vertices
            .push([radius * angle.cos(), radius * angle.sin(), 0.]);
    }
    for j in 0..segments {
        if j % 512 == 0 {
            cancelled(cancel)?;
        }
        let [x, y, _] = m.vertices[j];
        m.vertices.push([x, y, height]);
    }
    let bottom = (segments * 2) as u32;
    m.vertices.push([0., 0., 0.]);
    let top = bottom + 1;
    m.vertices.push([0., 0., height]);
    for j in 0..segments {
        if j % 512 == 0 {
            cancelled(cancel)?;
        }
        let a = j as u32;
        let b = ((j + 1) % segments) as u32;
        let c = a + segments as u32;
        let d = b + segments as u32;
        m.triangles.extend([[a, b, c], [b, d, c]]);
        m.triangles.push([bottom, b, a]);
        m.triangles.push([top, c, d]);
    }
    Ok(m)
}
fn cone(
    radius: f64,
    height: f64,
    segments: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if segments < 3 {
        return Err("周の分割は 3 以上にしてください。".into());
    }
    checked_size(segments.saturating_add(2), segments.saturating_mul(2))?;
    cancelled(cancel)?;
    let mut m = Mesh::default();
    for j in 0..segments {
        let angle = TAU * j as f64 / segments as f64;
        m.vertices
            .push([radius * angle.cos(), radius * angle.sin(), 0.]);
    }
    let apex = segments as u32;
    m.vertices.push([0., 0., height]);
    let center = apex + 1;
    m.vertices.push([0., 0., 0.]);
    for j in 0..segments {
        let a = j as u32;
        let b = ((j + 1) % segments) as u32;
        m.triangles.push([a, b, apex]);
        m.triangles.push([center, b, a]);
    }
    Ok(m)
}
fn torus(
    major: f64,
    minor: f64,
    segments: usize,
    tube: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if segments < 3 || tube < 3 {
        return Err("分割数は 3 以上にしてください。".into());
    }
    if minor >= major {
        return Err("副半径は主半径より小さくしてください。".into());
    }
    let count = segments.saturating_mul(tube);
    checked_size(count, count.saturating_mul(2))?;
    let mut m = Mesh::default();
    for i in 0..segments {
        cancelled(cancel)?;
        let u = TAU * i as f64 / segments as f64;
        for j in 0..tube {
            let v = TAU * j as f64 / tube as f64;
            let ring = major + minor * v.cos();
            m.vertices
                .push([ring * u.cos(), ring * u.sin(), minor * v.sin()]);
        }
    }
    let index = |i: usize, j: usize| ((i % segments) * tube + (j % tube)) as u32;
    for i in 0..segments {
        for j in 0..tube {
            let a = index(i, j);
            let b = index(i + 1, j);
            let c = index(i, j + 1);
            let d = index(i + 1, j + 1);
            m.triangles.extend([[a, b, c], [b, d, c]]);
        }
    }
    Ok(m)
}
fn plane(
    width: f64,
    depth: f64,
    divisions: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if divisions < 1 {
        return Err("分割数は 1 以上にしてください。".into());
    }
    if !width.is_finite() || !depth.is_finite() || width <= 0. || depth <= 0. {
        return Err("幅と奥行には正の有限値が必要です。".into());
    }
    let side = divisions.saturating_add(1);
    let vertex_count = side.saturating_mul(side);
    let triangle_count = divisions.saturating_mul(divisions).saturating_mul(2);
    checked_size(vertex_count, triangle_count)?;
    cancelled(cancel)?;
    let mut m = Mesh {
        vertices: Vec::with_capacity(vertex_count),
        triangles: Vec::with_capacity(triangle_count),
    };
    // X is identical in every row. Keep the legacy arithmetic and order,
    // reusing the first row rather than recomputing all X coordinates.
    for iy in 0..side {
        cancelled(cancel)?;
        let y = -depth / 2. + depth * iy as f64 / divisions as f64;
        for ix in 0..side {
            let x = if iy == 0 {
                -width / 2. + width * ix as f64 / divisions as f64
            } else {
                m.vertices[ix][0]
            };
            m.vertices.push([x, y, 0.]);
        }
    }
    for iy in 0..divisions {
        cancelled(cancel)?;
        for ix in 0..divisions {
            let a = (iy * side + ix) as u32;
            let b = a + 1;
            let c = a + side as u32;
            let d = c + 1;
            m.triangles.extend([[a, b, c], [b, d, c]]);
        }
    }
    Ok(m)
}
fn reflect(p: [f64; 3], axis: usize) -> [f64; 3] {
    let mut q = p;
    let k = axis.min(2);
    q[k] = -q[k];
    q
}
// A reflection reverses the triangle winding, so the mirrored copy swaps two indices to
// keep outward normals. With `keep`, a mesh becomes one merged mesh (the two halves are
// not welded); points and curves return the original and the mirrored copy.
fn mirror(
    source: &Value,
    axis: usize,
    keep: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    match source {
        Value::Mesh(m) => {
            let copies = if keep { 2 } else { 1 };
            let vertex_count = m.vertices.len().saturating_mul(copies);
            let triangle_count = m.triangles.len().saturating_mul(copies);
            if keep {
                checked_size(vertex_count, triangle_count)?;
            }
            // The final sizes are known; avoid geometric Vec growth while
            // copying or reflecting a large mesh. Keep the existing validation.
            let mut mesh = Mesh {
                vertices: Vec::with_capacity(vertex_count),
                triangles: Vec::with_capacity(triangle_count),
            };
            if keep {
                mesh.vertices.extend(&m.vertices);
                mesh.triangles.extend(&m.triangles);
            }
            let offset = mesh.vertices.len() as u32;
            for (i, p) in m.vertices.iter().enumerate() {
                if i % 256 == 0 {
                    cancelled(cancel)?;
                }
                mesh.vertices.push(reflect(*p, axis));
            }
            mesh.triangles.extend(
                m.triangles
                    .iter()
                    .map(|t| [t[0] + offset, t[2] + offset, t[1] + offset]),
            );
            as_mesh(mesh, cancel)
        }
        Value::Number(_) => Err("点・曲線・メッシュのいずれかを接続してください。".into()),
        other => {
            let mirrored = map_affine_shape(other, |p| reflect(p, axis), cancel)?;
            if keep {
                Ok(vec![other.clone(), mirrored])
            } else {
                Ok(vec![mirrored])
            }
        }
    }
}
pub(crate) fn box_mesh(w: f64, d: f64, h: f64) -> Mesh {
    let (x, y) = (w / 2., d / 2.);
    Mesh {
        vertices: vec![
            [-x, -y, 0.],
            [x, -y, 0.],
            [x, y, 0.],
            [-x, y, 0.],
            [-x, -y, h],
            [x, -y, h],
            [x, y, h],
            [-x, y, h],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 4],
            [1, 5, 4],
            [1, 2, 5],
            [2, 6, 5],
            [2, 3, 6],
            [3, 7, 6],
            [3, 0, 7],
            [0, 4, 7],
        ],
    }
}
fn sphere(
    radius: f64,
    segments: usize,
    rings: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if segments < 3 || rings < 2 || !radius.is_finite() || radius <= 0. {
        return Err("球には正の半径、周3以上、縦2以上の分割が必要です。".into());
    }
    let count = segments.saturating_mul(rings - 1);
    let vertices = count.saturating_add(2);
    let triangles = count.saturating_mul(2);
    checked_size(vertices, triangles)?;
    cancelled(cancel)?;
    let mut m = Mesh {
        vertices: Vec::with_capacity(vertices),
        triangles: Vec::with_capacity(triangles),
    };
    m.vertices.push([0., 0., radius]);
    let mut angles = Vec::with_capacity(segments);
    for j in 0..segments {
        if j % 512 == 0 {
            cancelled(cancel)?;
        }
        let a = TAU * j as f64 / segments as f64;
        angles.push((a.cos(), a.sin()));
    }
    for row in 1..rings {
        cancelled(cancel)?;
        let p = PI * row as f64 / rings as f64;
        let r = radius * p.sin();
        let z = radius * p.cos();
        for (j, &(cos, sin)) in angles.iter().enumerate() {
            if j % 512 == 0 {
                cancelled(cancel)?;
            }
            m.vertices.push([r * cos, r * sin, z]);
        }
    }
    let south = m.vertices.len() as u32;
    m.vertices.push([0., 0., -radius]);
    for j in 0..segments {
        m.triangles
            .push([0, (1 + j) as u32, (1 + (j + 1) % segments) as u32]);
    }
    for row in 0..rings - 2 {
        cancelled(cancel)?;
        for j in 0..segments {
            if j % 512 == 0 {
                cancelled(cancel)?;
            }
            let a = (1 + row * segments + j) as u32;
            let b = (1 + row * segments + (j + 1) % segments) as u32;
            let c = a + segments as u32;
            let d = b + segments as u32;
            m.triangles.extend([[a, c, b], [b, c, d]]);
        }
    }
    let last = 1 + (rings - 2) * segments;
    for j in 0..segments {
        m.triangles
            .push([south, (last + (j + 1) % segments) as u32, (last + j) as u32]);
    }
    Ok(m)
}

#[allow(clippy::too_many_arguments)]
fn vase(
    radius: f64,
    height: f64,
    thickness: f64,
    lobes: usize,
    amplitude: f64,
    segments: usize,
    layers: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if !radius.is_finite() || !height.is_finite() || radius <= 0. || height <= 0. {
        return Err("花瓶の半径と高さには正の有限値が必要です。".into());
    }
    if !thickness.is_finite() || thickness < 0. || !amplitude.is_finite() {
        return Err("花瓶の肉厚には 0 以上の有限値、波の大きさには有限値が必要です。".into());
    }
    if thickness >= height * 0.5 || thickness >= radius * 0.65 * (1. - amplitude) {
        return Err("肉厚が大きすぎます。高さの半分・最小半径より十分小さくしてください。".into());
    }
    // Unbounded loaded counts must not reach `layers + 1`, `layers * segments`
    // or the `0..=layers` loop with a zero divisor.
    if segments < 3 || layers < 1 {
        return Err("花瓶の分割は周 3 以上・高さ方向 1 以上にしてください。".into());
    }
    if lobes > 0 && segments < lobes.saturating_mul(4) {
        return Err("周の分割を波の数の 4 倍以上にしてください。".into());
    }
    let ring_size = layers.saturating_add(1).saturating_mul(segments);
    checked_size(
        ring_size.saturating_mul(2).saturating_add(2),
        layers
            .saturating_mul(segments)
            .saturating_mul(4)
            .saturating_add(segments.saturating_mul(4)),
    )?;
    let profile = |z: f64, a: f64| {
        let t = z / height;
        radius
            * (0.82 + 0.18 * (PI * t).sin() + 0.12 * t)
            * (1.
                + if lobes == 0 {
                    0.
                } else {
                    amplitude * (lobes as f64 * a).cos()
                })
    };
    let mut m = Mesh::default();
    for inner in [false, true] {
        for row in 0..=layers {
            cancelled(cancel)?;
            let t = row as f64 / layers as f64;
            let z = if inner {
                thickness + (height - thickness) * t
            } else {
                height * t
            };
            for j in 0..segments {
                let a = TAU * j as f64 / segments as f64;
                let r = profile(z, a) - if inner { thickness } else { 0. };
                m.vertices.push([r * a.cos(), r * a.sin(), z]);
            }
        }
    }
    for row in 0..layers {
        cancelled(cancel)?;
        for j in 0..segments {
            let a = (row * segments + j) as u32;
            let b = (row * segments + (j + 1) % segments) as u32;
            let c = a + segments as u32;
            let d = b + segments as u32;
            m.triangles.extend([[a, b, c], [b, d, c]]);
            let o = ring_size as u32;
            m.triangles
                .extend([[a + o, c + o, b + o], [b + o, c + o, d + o]]);
        }
    }
    let bottom = m.vertices.len() as u32;
    m.vertices.push([0., 0., 0.]);
    let inner_bottom = m.vertices.len() as u32;
    m.vertices.push([0., 0., thickness]);
    for j in 0..segments {
        let next = (j + 1) % segments;
        m.triangles.push([bottom, next as u32, j as u32]);
        m.triangles.push([
            inner_bottom,
            (ring_size + j) as u32,
            (ring_size + next) as u32,
        ]);
        let a = (layers * segments + j) as u32;
        let b = (layers * segments + next) as u32;
        let c = a + ring_size as u32;
        let d = b + ring_size as u32;
        m.triangles.extend([[a, b, c], [b, d, c]]);
    }
    Ok(m)
}

fn extrude(
    curve: &Curve,
    height: f64,
    layers: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if !height.is_finite() {
        return Err("押し出しの高さには有限値が必要です。".into());
    }
    if !curve.closed || curve.points.len() < 3 {
        return Err(
            "押し出しには閉じた断面が必要です。円・星形・長方形などを接続してください。".into(),
        );
    }
    // Loaded parameters are not clamped to the inspector range. Zero layers
    // would divide by zero and a huge value would overflow `layers + 1`.
    if layers < 1 {
        return Err("押し出しの層数は 1 以上にしてください。".into());
    }
    let mut points = curve.points.clone();
    let z = points[0][2];
    if points.iter().any(|p| (p[2] - z).abs() > 1e-6) {
        return Err("押し出しの断面は XY 平面に平行にしてください。".into());
    }
    if signed_xy_area(&points) < 0. {
        points.reverse();
    }
    let caps = triangulate_polygon(&points, cancel)?;
    let n = points.len();
    let rows = layers.saturating_add(1);
    checked_size(
        n.saturating_mul(rows),
        2usize
            .saturating_mul(n)
            .saturating_mul(layers)
            .saturating_add(2usize.saturating_mul(caps.len())),
    )?;
    let mut m = Mesh::default();
    for row in 0..=layers {
        cancelled(cancel)?;
        let dz = height * row as f64 / layers as f64;
        m.vertices
            .extend(points.iter().map(|p| [p[0], p[1], p[2] + dz]));
    }
    for row in 0..layers {
        for j in 0..n {
            let a = (row * n + j) as u32;
            let b = (row * n + (j + 1) % n) as u32;
            let c = a + n as u32;
            let d = b + n as u32;
            m.triangles.extend([[a, b, c], [b, d, c]]);
        }
    }
    let last = (layers * n) as u32;
    for [a, b, c] in caps {
        m.triangles.push([c, b, a]);
        m.triangles.push([a + last, b + last, c + last]);
    }
    Ok(m)
}
fn signed_xy_area(points: &[[f64; 3]]) -> f64 {
    (0..points.len())
        .map(|i| {
            let p = points[i];
            let q = points[(i + 1) % points.len()];
            p[0] * q[1] - q[0] * p[1]
        })
        .sum::<f64>()
        / 2.
}

/// Matches each closed loft section to the one before it: the same winding and the
/// cyclic start point (seam) that best lines the points up, so the walls join
/// corresponding points instead of twisting round. The score is the correlation of the
/// centred points, which ignores a section's size and position; ties keep the given
/// order, so already-matched sections are unchanged.
fn align_closed_sections(
    sections: &mut [Vec<[f64; 3]>],
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    fn centred(points: &[[f64; 3]]) -> Vec<[f64; 3]> {
        let n = points.len().max(1) as f64;
        let c = points.iter().fold([0.; 3], |a, p| {
            [a[0] + p[0] / n, a[1] + p[1] / n, a[2] + p[2] / n]
        });
        points.iter().map(|p| sub(*p, c)).collect()
    }
    for row in 1..sections.len() {
        let previous = centred(&sections[row - 1]);
        let current = centred(&sections[row]);
        let n = current.len();
        let score = |reversed: bool, shift: usize| -> f64 {
            (0..n)
                .map(|j| {
                    let k = if reversed {
                        (n + shift - j % n) % n
                    } else {
                        (j + shift) % n
                    };
                    dot(previous[j], current[k])
                })
                .sum()
        };
        let mut best = (false, 0, score(false, 0));
        for reversed in [false, true] {
            for shift in 0..n {
                cancelled(cancel)?;
                let s = score(reversed, shift);
                if s > best.2 + 1e-9 * best.2.abs().max(1e-300) {
                    best = (reversed, shift, s);
                }
            }
        }
        let (reversed, shift, _) = best;
        if reversed || shift != 0 {
            let old = std::mem::take(&mut sections[row]);
            sections[row] = (0..n)
                .map(|j| {
                    if reversed {
                        old[(n + shift - j % n) % n]
                    } else {
                        old[(j + shift) % n]
                    }
                })
                .collect();
        }
    }
    Ok(())
}

fn loft(values: &[Value], cap: bool, cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    if values.len() < 2 {
        return Err(
            "ロフトには同じブランチに 2 本以上の断面が必要です。数列と移動で断面を並べてください。"
                .into(),
        );
    }
    let curves: Vec<_> = values
        .iter()
        .map(|v| match v {
            Value::Curve(c) => Ok(c.clone()),
            _ => Err("ロフトには曲線のリストを接続してください。".to_string()),
        })
        .collect::<Result<_, _>>()?;
    let n = curves[0].points.len();
    let closed = curves[0].closed;
    if n < 2
        || curves
            .iter()
            .any(|c| c.points.len() != n || c.closed != closed)
    {
        return Err("ロフトの断面は点数と開閉状態をそろえてください。".into());
    }
    checked_size(n * curves.len(), n * (curves.len() - 1) * 2 + n * 2)?;
    let mut sections: Vec<Vec<[f64; 3]>> = curves.iter().map(|c| c.points.clone()).collect();
    if closed {
        align_closed_sections(&mut sections, cancel)?;
    }
    let mut m = Mesh::default();
    for section in &sections {
        cancelled(cancel)?;
        m.vertices.extend(section);
    }
    let edges = if closed { n } else { n - 1 };
    for row in 0..curves.len() - 1 {
        cancelled(cancel)?;
        for j in 0..edges {
            let a = (row * n + j) as u32;
            let b = (row * n + (j + 1) % n) as u32;
            let c = a + n as u32;
            let d = b + n as u32;
            m.triangles.extend([[a, b, c], [b, d, c]]);
        }
    }
    if cap && closed {
        let first = triangulate_polygon(&sections[0], cancel)?;
        let last = triangulate_polygon(&sections[sections.len() - 1], cancel)?;
        for [a, b, c] in first {
            m.triangles.push([c, b, a]);
        }
        let offset = ((curves.len() - 1) * n) as u32;
        for [a, b, c] in last {
            m.triangles.push([a + offset, b + offset, c + offset]);
        }
        orient_outward(&mut m);
    }
    validate_mesh(&m, cancel)?;
    Ok(m)
}
fn revolve(
    curve: &Curve,
    angle: f64,
    steps: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if !angle.is_finite() {
        return Err("回転角度には有限値が必要です。".into());
    }
    if curve.points.len() < 2 {
        return Err("回転する断面に 2 点以上が必要です。".into());
    }
    if steps < 1 {
        return Err("回転の分割数は 1 以上にしてください。".into());
    }
    if curve
        .points
        .iter()
        .any(|p| p[1].abs() > 1e-6 || p[0] <= 1e-6)
    {
        return Err("断面を XZ 平面に置き、全ての X 座標を 0 より大きくしてください。移動と X 軸回転を使えます。".into());
    }
    let full = (angle - 360.).abs() < 1e-8;
    let columns = if full { steps } else { steps.saturating_add(1) };
    let n = curve.points.len();
    checked_size(
        n.saturating_mul(columns),
        steps
            .saturating_mul(n)
            .saturating_mul(2)
            .saturating_add(n.saturating_mul(2)),
    )?;
    let mut m = Mesh::default();
    for column in 0..columns {
        cancelled(cancel)?;
        let a = angle.to_radians() * column as f64 / steps as f64;
        for p in &curve.points {
            m.vertices.push(rotate(*p, a, 2));
        }
    }
    let edges = if curve.closed { n } else { n - 1 };
    for column in 0..steps {
        cancelled(cancel)?;
        for j in 0..edges {
            let a = (column * n + j) as u32;
            let b = (column * n + (j + 1) % n) as u32;
            let c = (((column + 1) % columns) * n + j) as u32;
            let d = (((column + 1) % columns) * n + (j + 1) % n) as u32;
            m.triangles.extend([[a, b, c], [b, d, c]]);
        }
    }
    if curve.closed && !full {
        let triangles = triangulate_polygon(&curve.points, cancel)?;
        let offset = ((columns - 1) * n) as u32;
        for [a, b, c] in triangles {
            m.triangles.push([c, b, a]);
            m.triangles.push([a + offset, b + offset, c + offset]);
        }
    }
    if curve.closed {
        orient_outward(&mut m);
    }
    validate_mesh(&m, cancel)?;
    Ok(m)
}
pub(crate) fn orient_outward(m: &mut Mesh) {
    let volume = m
        .triangles
        .iter()
        .map(|t| {
            dot(
                m.vertices[t[0] as usize],
                cross(m.vertices[t[1] as usize], m.vertices[t[2] as usize]),
            )
        })
        .sum::<f64>();
    if volume < 0. {
        for t in &mut m.triangles {
            t.swap(1, 2);
        }
    }
}
fn merge_meshes(values: &[Value], cancel: &dyn Fn() -> bool) -> Result<Arc<Mesh>, String> {
    // A one-mesh branch is an identity operation. Keep the immutable payload
    // shared with upstream and siblings; checked_tree still validates the result.
    if let [Value::Mesh(part)] = values {
        cancelled(cancel)?;
        checked_size(part.vertices.len(), part.triangles.len())?;
        return Ok(Arc::clone(part));
    }

    // Validate the combined size before allocating or copying any payload.
    // With multiple meshes an independent result is necessary, but we can
    // reserve its final capacity once rather than growing both vectors.
    let (mut vertices, mut triangles) = (0usize, 0usize);
    for value in values {
        cancelled(cancel)?;
        let Value::Mesh(part) = value else {
            return Err("メッシュだけを接続してください。".into());
        };
        vertices = vertices.saturating_add(part.vertices.len());
        triangles = triangles.saturating_add(part.triangles.len());
        checked_size(vertices, triangles)?;
    }
    let mut m = Mesh {
        vertices: Vec::with_capacity(vertices),
        triangles: Vec::with_capacity(triangles),
    };
    for value in values {
        cancelled(cancel)?;
        let Value::Mesh(part) = value else {
            return Err("メッシュだけを接続してください。".into());
        };
        let offset = m.vertices.len() as u32;
        m.vertices.extend_from_slice(&part.vertices);
        m.triangles.extend(
            part.triangles
                .iter()
                .map(|t| [t[0] + offset, t[1] + offset, t[2] + offset]),
        );
    }
    Ok(Arc::new(m))
}

// Ear clipping supports concave profiles; a fan would incorrectly fill star-shaped cutouts.
fn triangulate_polygon(
    points: &[[f64; 3]],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<[u32; 3]>, String> {
    let n = points.len();
    if !(3..=2048).contains(&n) {
        return Err("断面の頂点数は 3 〜 2048 にしてください。".into());
    }
    let mut normal = [0.; 3];
    for i in 0..n {
        let p = points[i];
        let q = points[(i + 1) % n];
        normal[0] += (p[1] - q[1]) * (p[2] + q[2]);
        normal[1] += (p[2] - q[2]) * (p[0] + q[0]);
        normal[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    let norm = length(normal);
    if norm < 1e-10 {
        return Err("断面の面積がゼロ、または自己交差しています。".into());
    }
    let origin = points[0];
    let scale = points
        .iter()
        .map(|p| length(sub(*p, origin)))
        .fold(1., f64::max);
    if points
        .iter()
        .any(|p| dot(normal, sub(*p, origin)).abs() / norm > 1e-6 * scale)
    {
        return Err("断面の点が 1 つの平面上にありません。".into());
    }
    let axis = if normal[0].abs() > normal[1].abs() && normal[0].abs() > normal[2].abs() {
        0
    } else if normal[1].abs() > normal[2].abs() {
        1
    } else {
        2
    };
    let p: Vec<[f64; 2]> = points
        .iter()
        .map(|p| match axis {
            0 => [p[1], p[2]],
            1 => [p[2], p[0]],
            _ => [p[0], p[1]],
        })
        .collect();
    let eps = 1e-10 * scale * scale;
    let signed = (0..n)
        .map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1])
        .sum::<f64>();
    let orientation = if signed >= 0. { 1. } else { -1. };
    for i in 0..n {
        if i % 32 == 0 {
            cancelled(cancel)?;
        }
        let next = (i + 1) % n;
        if dist2(p[i], p[next]) < eps * 1e-4 {
            return Err("断面に重複する点があります。".into());
        }
        for j in i + 1..n {
            let jnext = (j + 1) % n;
            if i == j || next == j || jnext == i {
                continue;
            }
            if segments_intersect(p[i], p[next], p[j], p[jnext], eps) {
                return Err("断面が自己交差しています。".into());
            }
        }
    }
    let mut indices: Vec<usize> = (0..n).collect();
    let mut triangles = Vec::with_capacity(n - 2);
    while indices.len() > 3 {
        cancelled(cancel)?;
        let mut ear = None;
        for k in 0..indices.len() {
            if k % 16 == 0 {
                cancelled(cancel)?;
            }
            let a = indices[(k + indices.len() - 1) % indices.len()];
            let b = indices[k];
            let c = indices[(k + 1) % indices.len()];
            if orient2(p[a], p[b], p[c]) * orientation <= eps {
                continue;
            }
            if indices
                .iter()
                .copied()
                .filter(|q| *q != a && *q != b && *q != c)
                .any(|q| point_in_triangle(p[q], p[a], p[b], p[c], orientation, eps))
            {
                continue;
            }
            ear = Some((k, [a as u32, b as u32, c as u32]));
            break;
        }
        let Some((index, t)) = ear else {
            return Err("断面を三角形に分割できません。形状を単純にしてください。".into());
        };
        triangles.push(t);
        indices.remove(index);
    }
    triangles.push([indices[0] as u32, indices[1] as u32, indices[2] as u32]);
    Ok(triangles)
}
fn orient2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}
fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}
fn point_in_triangle(
    p: [f64; 2],
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    orientation: f64,
    eps: f64,
) -> bool {
    orient2(a, b, p) * orientation >= -eps
        && orient2(b, c, p) * orientation >= -eps
        && orient2(c, a, p) * orientation >= -eps
}
fn segments_intersect(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2], eps: f64) -> bool {
    let o = [
        orient2(a, b, c),
        orient2(a, b, d),
        orient2(c, d, a),
        orient2(c, d, b),
    ];
    if ((o[0] > eps && o[1] < -eps) || (o[0] < -eps && o[1] > eps))
        && ((o[2] > eps && o[3] < -eps) || (o[2] < -eps && o[3] > eps))
    {
        return true;
    }
    let on = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        r[0] >= p[0].min(q[0]) - 1e-9
            && r[0] <= p[0].max(q[0]) + 1e-9
            && r[1] >= p[1].min(q[1]) - 1e-9
            && r[1] <= p[1].max(q[1]) + 1e-9
    };
    (o[0].abs() <= eps && on(a, b, c))
        || (o[1].abs() <= eps && on(a, b, d))
        || (o[2].abs() <= eps && on(c, d, a))
        || (o[3].abs() <= eps && on(c, d, b))
}

#[cfg(test)]
mod affine_perf_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::AtomicUsize;
    fn add(g: &mut Graph, k: NodeKind) -> NodeId {
        g.add(k, [0., 0.]).unwrap()
    }
    #[test]
    fn dam_stops_downstream_revisions_and_releases_latest_tree() {
        let mut graph = Graph::default();
        let source = add(&mut graph, NodeKind::Number);
        let dam = add(&mut graph, NodeKind::DataDam);
        let sink = add(&mut graph, NodeKind::Add);
        graph.connect(source, dam, "data").unwrap();
        graph.connect(dam, sink, "a").unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 2.);
        let mut evaluator = Evaluator::default();
        let eval = evaluator.evaluate(&graph, &|| false);
        let initial = eval.outputs[&sink].as_ref().unwrap().clone();
        graph
            .node_mut(dam)
            .unwrap()
            .params
            .insert("pass".into(), 0.);
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 7.);
        let held = evaluator.evaluate(&graph, &|| false);
        assert_eq!(held.outputs[&sink].as_ref().unwrap(), &initial);
        assert!(held.node_timings[&sink].cached);
        // An evicted cache entry does not erase the session-local held tree.
        evaluator.remove_cached(dam);
        let held = evaluator.evaluate(&graph, &|| false);
        assert_eq!(
            held.outputs[&dam].as_ref().unwrap(),
            &Tree::single(Value::Number(2.))
        );
        let reset = Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(reset.outputs[&dam].as_ref().unwrap(), &Tree::default());
        graph
            .node_mut(dam)
            .unwrap()
            .params
            .insert("pass".into(), 1.);
        let released = evaluator.evaluate(&graph, &|| false);
        assert_eq!(
            released.outputs[&dam].as_ref().unwrap(),
            &Tree::single(Value::Number(7.))
        );
        assert!(!released.node_timings[&sink].cached);
        graph.validate().unwrap();
        let serialized = serde_json::to_string(&graph).unwrap();
        let restored: Graph = serde_json::from_str(&serialized).unwrap();
        assert_eq!(restored, graph);
    }

    #[test]
    fn dam_cancelled_cleanup_does_not_discard_last_release() {
        use std::sync::atomic::AtomicUsize;

        let mut graph = Graph::default();
        let source = add(&mut graph, NodeKind::Number);
        let dam = add(&mut graph, NodeKind::DataDam);
        graph.connect(source, dam, "data").unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 2.);
        let mut evaluator = Evaluator::default();
        let initial = evaluator.evaluate(&graph, &|| false);
        let expected = Tree::single(Value::Number(2.));
        assert_eq!(initial.outputs[&dam].as_ref().unwrap(), &expected);

        // First cancellation probe passes; the next happens after the live
        // dam set has been built. The old implementation pruned here.
        graph.node_mut(dam).unwrap().off = true;
        let probes = AtomicUsize::new(0);
        let cancelled = evaluator.evaluate(&graph, &|| probes.fetch_add(1, Ordering::Relaxed) > 0);
        assert!(cancelled.cancelled);
        let node = graph.node_mut(dam).unwrap();
        node.off = false;
        node.params.insert("pass".into(), 0.);
        evaluator.clear_cache();
        let held = evaluator.evaluate(&graph, &|| false);
        assert_eq!(held.outputs[&dam].as_ref().unwrap(), &expected);

        // An accepted disable, unlike an obsolete one, clears the hold.
        graph.node_mut(dam).unwrap().off = true;
        assert!(!evaluator.evaluate(&graph, &|| false).cancelled);
        graph.node_mut(dam).unwrap().off = false;
        let cleared = evaluator.evaluate(&graph, &|| false);
        assert_eq!(cleared.outputs[&dam].as_ref().unwrap(), &Tree::default());
    }

    #[test]
    fn dam_disconnect_error_empty_release_and_fanout_recover() {
        let mut graph = Graph::default();
        let source = add(&mut graph, NodeKind::Number);
        let dam = add(&mut graph, NodeKind::DataDam);
        let left = add(&mut graph, NodeKind::Reroute);
        let right = add(&mut graph, NodeKind::Reroute);
        graph.connect(source, dam, "data").unwrap();
        graph.connect(dam, left, "value").unwrap();
        graph.connect(dam, right, "value").unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 3.);
        let mut evaluator = Evaluator::default();
        let initial = evaluator.evaluate(&graph, &|| false);
        let expected = Tree::single(Value::Number(3.));
        for id in [dam, left, right] {
            assert_eq!(initial.outputs[&id].as_ref().unwrap(), &expected);
        }

        graph
            .node_mut(dam)
            .unwrap()
            .params
            .insert("pass".into(), 0.);
        graph.disconnect(dam, "data");
        for _ in 0..2 {
            let held = evaluator.evaluate(&graph, &|| false);
            for id in [dam, left, right] {
                assert_eq!(held.outputs[&id].as_ref().unwrap(), &expected);
            }
        }
        graph
            .node_mut(dam)
            .unwrap()
            .params
            .insert("pass".into(), 1.);
        let failed = evaluator.evaluate(&graph, &|| false);
        assert!(failed.outputs[&dam].is_err());
        graph
            .node_mut(dam)
            .unwrap()
            .params
            .insert("pass".into(), 0.);
        let recovered = evaluator.evaluate(&graph, &|| false);
        for id in [dam, left, right] {
            assert_eq!(recovered.outputs[&id].as_ref().unwrap(), &expected);
        }

        graph.connect(source, dam, "data").unwrap();
        graph.node_mut(source).unwrap().off = true;
        graph
            .node_mut(dam)
            .unwrap()
            .params
            .insert("pass".into(), 1.);
        let empty = evaluator.evaluate(&graph, &|| false);
        assert_eq!(empty.outputs[&dam].as_ref().unwrap(), &Tree::default());
        graph.node_mut(source).unwrap().off = false;
        graph
            .node_mut(dam)
            .unwrap()
            .params
            .insert("pass".into(), 0.);
        let held_empty = evaluator.evaluate(&graph, &|| false);
        assert_eq!(held_empty.outputs[&dam].as_ref().unwrap(), &Tree::default());
    }

    #[test]
    fn manual_trigger_and_timer_recompute_without_implicit_ticks() {
        let mut graph = Graph::default();
        let trigger = add(&mut graph, NodeKind::ManualTrigger);
        let timer = add(&mut graph, NodeKind::Timer);
        graph.connect(trigger, timer, "elapsed").unwrap();
        graph
            .node_mut(timer)
            .unwrap()
            .params
            .insert("run".into(), 1.);
        let mut evaluator = Evaluator::default();
        for (press, pass, expected) in [(1., 1., 1.), (3., 1., 3.), (3., 0., 0.), (3., 1., 3.)] {
            let node = graph.node_mut(trigger).unwrap();
            node.params.insert("press".into(), press);
            node.params.insert("pass".into(), pass);
            let expected = Tree::single(Value::Number(expected));
            for _ in 0..2 {
                let result = evaluator.evaluate(&graph, &|| false);
                assert_eq!(result.outputs[&timer].as_ref().unwrap(), &expected);
            }
        }
    }

    #[test]
    fn numeric_port_invert_is_opt_in_and_round_trips() {
        let mut graph = Graph::default();
        let source = add(&mut graph, NodeKind::Number);
        let target = add(&mut graph, NodeKind::Add);
        graph.connect(source, target, "a").unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), -2.);
        let key = format!("{}a", crate::data_tree_nodes::INVERT_PREFIX);
        graph
            .node_mut(target)
            .unwrap()
            .params
            .insert(key.clone(), 1.);
        graph.validate().unwrap();
        let json = serde_json::to_string(&graph).unwrap();
        let restored: Graph = serde_json::from_str(&json).unwrap();
        let mut evaluator = Evaluator::default();
        let inverted = evaluator.evaluate(&restored, &|| false);
        assert_eq!(
            inverted.outputs[&target].as_ref().unwrap(),
            &Tree::single(Value::Number(10.))
        );
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), 0.);
        let inverted = evaluator.evaluate(&graph, &|| false);
        assert_eq!(
            inverted.outputs[&target].as_ref().unwrap(),
            &Tree::single(Value::Number(11.))
        );
        graph.node_mut(target).unwrap().params.remove(&key);
        let normal = evaluator.evaluate(&graph, &|| false);
        assert_eq!(
            normal.outputs[&target].as_ref().unwrap(),
            &Tree::single(Value::Number(10.))
        );
        graph.node_mut(target).unwrap().params.insert(key, 2.);
        assert!(graph.validate().is_err());
    }

    fn mesh_of(ev: &Evaluation, id: NodeId) -> Arc<Mesh> {
        let t = ev.outputs[&id].as_ref().unwrap();
        match t.branches.values().flatten().next().unwrap() {
            Value::Mesh(m) => m.clone(),
            v => panic!("mesh expected, got {:?}", v),
        }
    }
    fn curve_len(values: &[Value]) -> usize {
        match &values[0] {
            Value::Curve(c) => c.points.len(),
            v => panic!("curve expected, got {:?}", v),
        }
    }
    fn closed_positive(m: &Mesh) {
        let mut edges: BTreeMap<(u32, u32), (usize, i32)> = BTreeMap::new();
        for t in &m.triangles {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let e = edges.entry((a.min(b), a.max(b))).or_default();
                e.0 += 1;
                e.1 += if a < b { 1 } else { -1 };
            }
        }
        assert!(
            edges.values().all(|e| *e == (2, 0)),
            "non-manifold or inconsistent edge"
        );
        let v = m
            .triangles
            .iter()
            .map(|t| {
                dot(
                    m.vertices[t[0] as usize],
                    cross(m.vertices[t[1] as usize], m.vertices[t[2] as usize]),
                ) / 6.
            })
            .sum::<f64>();
        assert!(v > 0., "negative volume {v}");
    }

    // A deterministic non-degenerate triangle soup, with exact representable coordinates.
    fn merge_fixture(face_count: usize) -> Arc<Mesh> {
        let mut mesh = Mesh {
            vertices: Vec::with_capacity(face_count * 3),
            triangles: Vec::with_capacity(face_count),
        };
        for i in 0..face_count {
            let x = 2. * i as f64;
            let base = mesh.vertices.len() as u32;
            mesh.vertices
                .extend([[x, -0.0, 0.], [x + 1., 0., 0.], [x, 1., 0.]]);
            mesh.triangles.push([base, base + 1, base + 2]);
        }
        Arc::new(mesh)
    }

    #[test]
    fn mesh_merge_single_branch_shares_payload_and_preserves_upstream() {
        let mut graph = Graph::default();
        let source = add(&mut graph, NodeKind::Vase);
        let merge = add(&mut graph, NodeKind::Merge);
        let sibling = add(&mut graph, NodeKind::Merge);
        graph.connect(source, merge, "geometry").unwrap();
        graph.connect(source, sibling, "geometry").unwrap();
        let input = merge_fixture(4096);
        let input_tree = Tree::single(Value::Mesh(Arc::clone(&input)));
        let outputs = Outputs::from([(source, Ok(input_tree))]);
        let mut a = evaluate_node(graph.node(merge).unwrap(), &outputs, &|| false).unwrap();
        let b = evaluate_node(graph.node(sibling).unwrap(), &outputs, &|| false).unwrap();
        let path = vec![0];
        let Value::Mesh(a_mesh) = &mut a.branches.get_mut(&path).unwrap()[0] else {
            panic!("expected a mesh")
        };
        let Value::Mesh(b_mesh) = &b.branches[&path][0] else {
            panic!("expected a mesh")
        };
        assert!(Arc::ptr_eq(a_mesh, &input));
        assert!(Arc::ptr_eq(b_mesh, &input));
        assert_eq!(a_mesh.vertices[0][1].to_bits(), (-0.0f64).to_bits());
        // A downstream copy-on-write edit must not mutate either retained input.
        Arc::make_mut(a_mesh).vertices[0][0] = 42.;
        assert!(!Arc::ptr_eq(a_mesh, &input));
        assert_eq!(input.vertices[0][0], 0.);
        assert_eq!(b_mesh.vertices[0][0], 0.);
    }

    #[test]
    fn mesh_merge_multiple_parts_offsets_indices_and_keeps_inputs() {
        let a = merge_fixture(2);
        let b = merge_fixture(3);
        let result = merge_meshes(
            &[Value::Mesh(Arc::clone(&a)), Value::Mesh(Arc::clone(&b))],
            &|| false,
        )
        .unwrap();
        assert!(!Arc::ptr_eq(&result, &a));
        assert!(!Arc::ptr_eq(&result, &b));
        assert_eq!(result.vertices.len(), 15);
        assert_eq!(&result.vertices[..6], a.vertices.as_slice());
        assert_eq!(&result.vertices[6..], b.vertices.as_slice());
        assert_eq!(
            result.triangles,
            vec![[0, 1, 2], [3, 4, 5], [6, 7, 8], [9, 10, 11], [12, 13, 14]]
        );
        assert_eq!(b.triangles[0], [0, 1, 2]);
        assert!(validate_mesh(&result, &|| false).is_ok());
    }

    #[test]
    fn mesh_merge_keeps_type_size_validation_and_cancellation() {
        let input = merge_fixture(1);
        assert!(merge_meshes(&[Value::Mesh(Arc::clone(&input))], &|| true).is_err());
        assert!(
            merge_meshes(
                &[Value::Mesh(Arc::clone(&input)), Value::Number(1.)],
                &|| false
            )
            .is_err()
        );
        let large = Arc::new(Mesh {
            vertices: vec![[0.; 3]; MAX_VERTICES / 2 + 1],
            triangles: Vec::new(),
        });
        assert!(
            merge_meshes(
                &[Value::Mesh(Arc::clone(&large)), Value::Mesh(large)],
                &|| false
            )
            .is_err()
        );
        let invalid = Arc::new(Mesh {
            vertices: vec![[0.; 3]; 3],
            triangles: vec![[0, 1, 9]],
        });
        let shared = merge_meshes(&[Value::Mesh(invalid)], &|| false).unwrap();
        assert!(checked_tree(Tree::single(Value::Mesh(shared)), &|| false).is_err());
        let empty = merge_meshes(&[], &|| false).unwrap();
        assert!(empty.vertices.is_empty() && empty.triangles.is_empty());
    }

    /// Run explicitly with:
    /// cargo test --locked --release --lib mesh_merge_payload_benchmark -- --ignored --nocapture
    /// Compare the old copy loop with the production merge path, with all input
    /// and output payloads live at the measurement point. Payload capacity is
    /// reported separately from wall time; it is not whole-process RSS.
    #[test]
    #[ignore = "opt-in timing comparison; no machine-dependent timing assertions"]
    fn mesh_merge_payload_benchmark() {
        fn baseline(values: &[Value]) -> Arc<Mesh> {
            let mut mesh = Mesh::default();
            for value in values {
                let Value::Mesh(part) = value else {
                    panic!("mesh fixture")
                };
                checked_size(
                    mesh.vertices.len().saturating_add(part.vertices.len()),
                    mesh.triangles.len().saturating_add(part.triangles.len()),
                )
                .unwrap();
                let offset = mesh.vertices.len() as u32;
                mesh.vertices.extend(&part.vertices);
                mesh.triangles.extend(
                    part.triangles
                        .iter()
                        .map(|t| [t[0] + offset, t[1] + offset, t[2] + offset]),
                );
            }
            Arc::new(mesh)
        }
        fn bytes(m: &Mesh) -> usize {
            m.vertices.capacity() * std::mem::size_of::<[f64; 3]>()
                + m.triangles.capacity() * std::mem::size_of::<[u32; 3]>()
        }
        fn sample<T>(mut f: impl FnMut() -> T) -> f64 {
            for _ in 0..5 {
                drop(std::hint::black_box(f()));
            }
            let mut times: Vec<f64> = (0..41)
                .map(|_| {
                    let start = Instant::now();
                    let output = std::hint::black_box(f());
                    let elapsed = start.elapsed().as_secs_f64() * 1000.;
                    drop(output);
                    elapsed
                })
                .collect();
            times.sort_by(f64::total_cmp);
            times[20]
        }
        for (parts, faces) in [(1, 1000), (1, 40000), (8, 5000)] {
            let inputs: Vec<Value> = (0..parts)
                .map(|_| Value::Mesh(merge_fixture(faces)))
                .collect();
            let old = baseline(&inputs);
            let new = merge_meshes(&inputs, &|| false).unwrap();
            assert_eq!(old.as_ref(), new.as_ref());
            let input_bytes: usize = inputs
                .iter()
                .map(|v| match v {
                    Value::Mesh(m) => bytes(m),
                    _ => unreachable!(),
                })
                .sum();
            let shared = inputs
                .iter()
                .any(|v| matches!(v, Value::Mesh(m) if Arc::ptr_eq(m, &new)));
            let new_extra = if shared { 0 } else { bytes(&new) };
            let old_live_payload = input_bytes + bytes(&old);
            let new_live_payload = input_bytes + new_extra;
            drop((old, new));
            let old_ms = sample(|| baseline(std::hint::black_box(&inputs)));
            let new_ms = sample(|| {
                let inputs = std::hint::black_box(&inputs);
                merge_meshes(inputs, &|| false).unwrap()
            });
            let old_checked_ms = sample(|| {
                let merged = baseline(std::hint::black_box(&inputs));
                checked_tree(Tree::single(Value::Mesh(merged)), &|| false).unwrap()
            });
            let new_checked_ms = sample(|| {
                let merged = merge_meshes(std::hint::black_box(&inputs), &|| false).unwrap();
                checked_tree(Tree::single(Value::Mesh(merged)), &|| false).unwrap()
            });
            println!(
                "parts={parts} faces_per_part={faces} old_ms={old_ms:.6} new_ms={new_ms:.6} old_checked_ms={old_checked_ms:.6} new_checked_ms={new_checked_ms:.6} old_live_payload_bytes={old_live_payload} new_live_payload_bytes={new_live_payload}"
            );
        }
    }

    #[test]
    fn sphere_generation_preserves_closed_poles_and_rejects_invalid_counts() {
        for (u, v) in [(3, 2), (16, 8), (192, 96)] {
            let m = sphere(2., u, v, &|| false).unwrap();
            assert_eq!(m.vertices.len(), u * (v - 1) + 2);
            assert_eq!(m.triangles.len(), 2 * u * (v - 1));
            closed_positive(&m);
            assert!(m.vertices.iter().all(|p| (length(*p) - 2.).abs() < 1e-12));
        }
        assert!(sphere(2., 3, 0, &|| false).is_err());
        assert!(sphere(2., usize::MAX, 2, &|| false).is_err());
        assert!(sphere(0., 8, 4, &|| false).is_err());
        assert!(sphere(2., 8, 4, &|| true).is_err());
    }

    #[test]
    fn wide_levels_are_batched_without_crossing_dependency_boundaries() {
        let mut graph = Graph::default();
        let roots: Vec<_> = (0..(MAX_LEVEL_BATCH_NODES * 3 + 1))
            .map(|_| add(&mut graph, NodeKind::Number))
            .collect();
        let tip = add(&mut graph, NodeKind::Add);
        graph.connect(roots[0], tip, "a").unwrap();
        let order = graph.topological_nodes().unwrap();
        let batches = levels(&order, &BTreeMap::new());
        assert!(
            batches
                .iter()
                .all(|batch| batch.len() <= MAX_LEVEL_BATCH_NODES)
        );
        assert_eq!(batches.last().unwrap()[0].id, tip);
        assert_eq!(batches.last().unwrap().len(), 1);
        assert_eq!(
            batches
                .iter()
                .flatten()
                .map(|node| node.id)
                .collect::<Vec<_>>(),
            roots.into_iter().chain([tip]).collect::<Vec<_>>()
        );
    }

    #[test]
    fn dense_and_sparse_levels_preserve_hidden_and_duplicate_wire_order() {
        let mut graph = Graph::default();
        let root = add(&mut graph, NodeKind::Number);
        let independent = add(&mut graph, NodeKind::Number);
        let send = add(&mut graph, NodeKind::RemoteSend);
        let receive = add(&mut graph, NodeKind::RemoteReceive);
        let tip = add(&mut graph, NodeKind::Add);
        graph.node_mut(send).unwrap().script = "level".into();
        graph.node_mut(receive).unwrap().script = "level".into();
        graph.connect(root, send, "value").unwrap();
        graph.connect(receive, tip, "a").unwrap();
        graph.connect(receive, tip, "b").unwrap();
        let batches = |graph: &Graph| {
            let order = graph.topological_nodes().unwrap();
            let hidden = crate::remote_nodes::sources(graph);
            levels(&order, &hidden)
                .into_iter()
                .map(|batch| batch.into_iter().map(|node| node.id).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        let dense = batches(&graph);
        assert_eq!(
            dense,
            vec![vec![root, independent], vec![send, receive], vec![tip]]
        );

        // Extremely sparse IDs must not lead to allocations of their maximum.
        let sparse_id = |id: NodeId| NodeId::MAX - 100 + id * 3;
        for node in &mut graph.nodes {
            node.id = sparse_id(node.id);
            for source in node.inputs.values_mut() {
                *source = sparse_id(*source);
            }
        }
        graph.next_id = NodeId::MAX;
        graph.nodes.reverse();
        let expected = dense
            .into_iter()
            .map(|batch| batch.into_iter().map(sparse_id).collect::<Vec<_>>())
            .collect::<Vec<_>>();
        assert_eq!(batches(&graph), expected);
    }

    #[test]
    fn wide_mesh_budget_is_deterministic_and_cancelled_runs_recover() {
        let mut graph = Graph::default();
        for _ in 0..24 {
            let id = add(&mut graph, NodeKind::Vase);
            let node = graph.node_mut(id).unwrap();
            node.params.insert("segments".into(), 192.);
            node.params.insert("layers".into(), 128.);
        }
        let mut serial = Evaluator::default();
        serial.set_max_threads(1);
        let expected = serial.evaluate(&graph, &|| false);
        let mut parallel = Evaluator::default();
        parallel.set_max_threads(MAX_THREADS);
        let calls = AtomicUsize::new(0);
        let stopped = parallel.evaluate(&graph, &|| calls.fetch_add(1, Ordering::Relaxed) > 100);
        assert!(stopped.cancelled);
        drop(stopped);
        let actual = parallel.evaluate(&graph, &|| false);
        assert!(!actual.cancelled);
        assert_eq!(actual.outputs, expected.outputs);
        assert!(parallel.cache_weight <= MAX_TOTAL_WEIGHT);
    }

    #[test]
    fn vase_triangle_construction_observes_cancellation() {
        const LAYERS: usize = 32;
        let calls = Cell::new(0);
        let result = vase(20., 80., 2., 0, 0., 64, LAYERS, &|| {
            calls.set(calls.get() + 1);
            calls.get() > 2 * (LAYERS + 1)
        });
        assert!(result.is_err());
    }

    #[test]
    fn interrupted_evaluation_also_bounds_unvisited_cached_meshes() {
        let mut graph = Graph::default();
        for _ in 0..24 {
            add(&mut graph, NodeKind::Vase);
        }
        let mut engine = Evaluator::default();
        engine.set_max_threads(1); // call counts below must be deterministic
        assert!(
            engine
                .evaluate(&graph, &|| false)
                .outputs
                .values()
                .all(Result::is_ok)
        );
        for node in graph.nodes.iter_mut().take(8) {
            node.params.insert("segments".into(), 192.);
            node.params.insert("layers".into(), 128.);
        }
        // Count a deterministic eight-node prefix, then interrupt the real graph
        // before its sixteen old cached meshes are visited or replaced.
        let mut prefix = graph.clone();
        prefix.nodes.truncate(8);
        let calls = AtomicUsize::new(0);
        let mut prefix_engine = Evaluator::default();
        prefix_engine.set_max_threads(1);
        let prefix_result = prefix_engine.evaluate(&prefix, &|| {
            calls.fetch_add(1, Ordering::SeqCst);
            false
        });
        assert!(prefix_result.outputs.values().all(Result::is_ok));
        let allowed = calls.load(Ordering::SeqCst);
        drop(prefix_result);
        calls.store(0, Ordering::SeqCst);
        let result = engine.evaluate(&graph, &|| {
            calls.fetch_add(1, Ordering::SeqCst) + 1 > allowed / 2
        });
        assert!(result.cancelled);
        assert!(
            result.computed > 0 && result.computed < 24,
            "{}",
            result.computed
        );
        assert!(engine.cache_weight <= MAX_TOTAL_WEIGHT);
        assert_eq!(engine.cache_order.len(), engine.cache.len());
        for (id, cached) in &engine.cache {
            assert!(engine.cache_order.contains(&(cached.last_access, *id)));
            assert_eq!(
                cached.weight,
                (*cached.result).as_ref().map(Tree::weight).unwrap_or(0)
            );
        }
        assert_eq!(
            engine.cache_weight,
            engine
                .cache
                .values()
                .map(|c| (*c.result).as_ref().map(Tree::weight).unwrap_or(0))
                .sum::<usize>()
        );
        assert_eq!(
            engine.cache_bytes,
            engine
                .cache
                .values()
                .map(|c| c.estimated_bytes)
                .sum::<usize>()
        );
        assert!(engine.cache_bytes <= engine.cache_budget_bytes());
    }

    #[test]
    fn cache_recency_is_not_the_semantic_revision() {
        let mut graph = Graph::default();
        let first = add(&mut graph, NodeKind::Number);
        let second = add(&mut graph, NodeKind::Number);
        let mut engine = Evaluator::default();
        engine.evaluate(&graph, &|| false);
        let revision = engine.cache[&first].revision;
        let bytes = engine.cache[&first].estimated_bytes;
        engine.touch_cached(first);
        assert_eq!(engine.cache[&first].revision, revision);
        engine.set_cache_budget_bytes(bytes);
        assert!(engine.cache.contains_key(&first));
        assert!(!engine.cache.contains_key(&second));
        assert_eq!(engine.cache_stats().evictions, 1);
    }

    #[test]
    fn error_entries_and_baked_keys_are_charged() {
        let mut graph = Graph::default();
        let id = add(&mut graph, NodeKind::Number);
        let node = graph.node_mut(id).unwrap();
        let extra = crate::cluster::CacheExtra::Text(String::new());
        let base_bytes = cache_key_bytes(node, &extra);
        node.baked = Some(Baked {
            inputs: BTreeMap::new(),
            data: serde_json::json!({"branches": [], "padding": "x".repeat(8192)}).into(),
        });
        let bytes = cache_key_bytes(node, &extra);
        assert!(bytes >= base_bytes + 8192);
        let mut engine = Evaluator::default();
        let key = Key::new(node, &BTreeMap::new(), extra, None);
        let result = Arc::new(Err("x".repeat(4096)));
        engine.set_cache_budget_bytes(bytes + 4095);
        engine.store_cached(id, key, 1, &result, 0, bytes);
        assert!(engine.cache.is_empty());

        let extra = crate::cluster::CacheExtra::Text(String::new());
        let key = Key::new(node, &BTreeMap::new(), extra, None);
        engine.set_cache_budget_bytes(bytes + 4096);
        engine.store_cached(id, key, 1, &result, 0, bytes);
        assert_eq!(engine.cache_stats().estimated_bytes, bytes + 4096);
        assert_eq!(engine.cache_stats().logical_weight, 0);
        engine.set_cache_budget_bytes(0);
        assert_eq!(engine.cache_stats().entries, 0);
        assert_eq!(engine.cache_stats().estimated_bytes, 0);
    }

    #[test]
    fn nested_arrays_observe_the_remaining_budget_before_each_expansion() {
        let mut graph = Graph::default();
        let vase = add(&mut graph, NodeKind::Vase);
        let first = add(&mut graph, NodeKind::LinearArray);
        graph
            .node_mut(first)
            .unwrap()
            .params
            .insert("count".into(), 32.);
        let second = add(&mut graph, NodeKind::LinearArray);
        graph
            .node_mut(second)
            .unwrap()
            .params
            .insert("count".into(), 4.);
        graph.connect(vase, first, "geometry").unwrap();
        graph.connect(first, second, "geometry").unwrap();
        let result = Evaluator::default().evaluate(&graph, &|| false);
        assert!(result.outputs[&first].is_ok());
        assert!(
            result.outputs[&second]
                .as_ref()
                .unwrap_err()
                .contains("生成前")
        );
    }

    #[test]
    fn mesh_validation_cooperates_with_cancellation() {
        let mesh = sphere(20., 192, 96, &|| false).unwrap();
        let calls = Cell::new(0usize);
        let error = validate_mesh(&mesh, &|| {
            calls.set(calls.get() + 1);
            calls.get() >= 3
        })
        .unwrap_err();
        assert!(error.contains("停止"));
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn a_one_shot_cancel_signal_is_latched_and_not_cached_as_an_error() {
        let mut graph = Graph::default();
        let id = add(&mut graph, NodeKind::Vase);
        let mut engine = Evaluator::default();
        let calls = AtomicUsize::new(0);
        let result = engine.evaluate(&graph, &|| calls.fetch_add(1, Ordering::SeqCst) + 1 == 10);
        assert!(result.cancelled);
        assert!(result.outputs.is_empty());
        assert!(engine.cache.is_empty());
        assert!(engine.evaluate(&graph, &|| false).outputs[&id].is_ok());
    }
    #[test]
    fn vase_and_twisted_vase_are_watertight() {
        let mut g = Graph::default();
        let v = add(&mut g, NodeKind::Vase);
        let t = add(&mut g, NodeKind::Twist);
        g.connect(v, t, "geometry").unwrap();
        let ev = Evaluator::default().evaluate(&g, &|| false);
        closed_positive(&mesh_of(&ev, v));
        closed_positive(&mesh_of(&ev, t));
    }
    #[test]
    fn sphere_is_closed_without_duplicate_poles() {
        let mut g = Graph::default();
        let id = add(&mut g, NodeKind::Sphere);
        let ev = Evaluator::default().evaluate(&g, &|| false);
        let m = mesh_of(&ev, id);
        closed_positive(&m);
        assert_eq!(m.vertices.len(), 48 * 23 + 2);
    }
    #[test]
    fn legacy_mesh_generation_plane_order_normals_and_boundary() {
        for divisions in [1usize, 7, 128, 499] {
            let m = plane(12., 8., divisions, &|| false).unwrap();
            validate_mesh(&m, &|| false).unwrap();
            let side = divisions + 1;
            assert_eq!(m.vertices.len(), side * side);
            assert_eq!(m.triangles.len(), 2 * divisions * divisions);
            for (i, p) in m.vertices.iter().enumerate() {
                let ix = i % side;
                let iy = i / side;
                assert_eq!(
                    *p,
                    [
                        -6. + 12. * ix as f64 / divisions as f64,
                        -4. + 8. * iy as f64 / divisions as f64,
                        0.,
                    ]
                );
            }
            let mut edges = BTreeMap::<(u32, u32), usize>::new();
            let mut area = 0.;
            for (i, pair) in m.triangles.as_chunks::<2>().0.iter().enumerate() {
                let a = ((i / divisions) * side + i % divisions) as u32;
                let b = a + 1;
                let c = a + side as u32;
                let d = c + 1;
                assert_eq!(pair, &[[a, b, c], [b, d, c]]);
                for &t in pair {
                    let [a, b, c] = t.map(|j| m.vertices[j as usize]);
                    let normal = cross(sub(b, a), sub(c, a));
                    assert!(normal[2] > 0.);
                    area += normal[2] / 2.;
                    for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        *edges.entry((u.min(v), u.max(v))).or_default() += 1;
                    }
                }
            }
            assert!((area - 96.).abs() < 1e-7);
            assert_eq!(edges.values().filter(|&&n| n == 1).count(), 4 * divisions);
            assert!(edges.values().all(|&n| n == 1 || n == 2));
            assert_eq!(m.vertices.len() + m.triangles.len(), edges.len() + 1);
        }
    }

    #[test]
    fn legacy_mesh_generation_cylinder_order_caps_and_volume() {
        for n in [3usize, 4, 17, 256, 4096] {
            let m = cylinder(2., 3., n, &|| false).unwrap();
            validate_mesh(&m, &|| false).unwrap();
            closed_positive(&m);
            assert_eq!(m.vertices.len(), 2 * n + 2);
            assert_eq!(m.triangles.len(), 4 * n);
            let bottom = (2 * n) as u32;
            let top = bottom + 1;
            assert_eq!(m.vertices[bottom as usize], [0., 0., 0.]);
            assert_eq!(m.vertices[top as usize], [0., 0., 3.]);
            let mut volume = 0.;
            for j in 0..n {
                let angle = TAU * j as f64 / n as f64;
                assert_eq!(m.vertices[j], [2. * angle.cos(), 2. * angle.sin(), 0.]);
                assert_eq!(m.vertices[n + j], [2. * angle.cos(), 2. * angle.sin(), 3.]);
                let a = j as u32;
                let b = ((j + 1) % n) as u32;
                let c = a + n as u32;
                let d = b + n as u32;
                let faces = &m.triangles[4 * j..4 * j + 4];
                assert_eq!(faces, &[[a, b, c], [b, d, c], [bottom, b, a], [top, c, d]]);
                for (k, &t) in faces.iter().enumerate() {
                    let [p, q, r] = t.map(|i| m.vertices[i as usize]);
                    let normal = cross(sub(q, p), sub(r, p));
                    match k {
                        0 | 1 => assert!(dot(normal, [p[0], p[1], 0.]) > 0.),
                        2 => assert!(normal[2] < 0.),
                        3 => assert!(normal[2] > 0.),
                        _ => unreachable!(),
                    }
                    volume += dot(p, cross(q, r)) / 6.;
                }
            }
            let expected = n as f64 * 2. * 3. * (TAU / n as f64).sin();
            assert!((volume - expected).abs() < expected * 1e-10);
        }
    }

    #[test]
    fn legacy_mesh_generation_box_has_outward_faces() {
        let m = box_mesh(2., 3., 4.);
        validate_mesh(&m, &|| false).unwrap();
        closed_positive(&m);
        assert_eq!(m.vertices.len(), 8);
        assert_eq!(m.triangles.len(), 12);
        let center = [0., 0., 2.];
        for t in &m.triangles {
            let [a, b, c] = t.map(|i| m.vertices[i as usize]);
            assert!(dot(cross(sub(b, a), sub(c, a)), sub(a, center)) > 0.);
        }
    }

    #[test]
    fn legacy_mesh_generation_invalid_counts_dimensions_and_face_phase_cancel() {
        assert!(plane(1., 1., 0, &|| false).is_err());
        assert!(plane(1., 1., usize::MAX, &|| false).is_err());
        assert!(plane(1., 1., 500, &|| false).is_err());
        assert!(plane(-1., 1., 1, &|| false).is_err());
        assert!(plane(1., f64::NAN, 1, &|| false).is_err());
        assert!(cylinder(1., 1., 2, &|| false).is_err());
        assert!(cylinder(1., 1., usize::MAX, &|| false).is_err());
        assert!(cylinder(0., 1., 3, &|| false).is_err());
        assert!(cylinder(1., -1., 3, &|| false).is_err());
        assert!(cylinder(f64::INFINITY, 1., 3, &|| false).is_err());
        assert!(plane(1., 1., 4, &|| true).is_err());
        assert!(cylinder(1., 1., 16, &|| true).is_err());

        // Initial check + 17 vertex rows, followed by the first face row.
        let calls = Cell::new(0);
        assert!(
            plane(12., 8., 16, &|| {
                calls.set(calls.get() + 1);
                calls.get() == 19
            })
            .is_err()
        );
        assert_eq!(calls.get(), 19);

        // Initial check + two polls in each 1024-vertex ring, then faces.
        calls.set(0);
        assert!(
            cylinder(2., 3., 1024, &|| {
                calls.set(calls.get() + 1);
                calls.get() == 6
            })
            .is_err()
        );
        assert_eq!(calls.get(), 6);
    }

    #[test]
    fn curve_primitives_reject_unbounded_point_counts() {
        // Circle, Polygon and Helix previously sampled `0..n` points with no
        // cap, so a loaded count above the mesh budget could run for a very
        // long time. One point over the limit must be a fast error instead.
        let over = Value::Number((MAX_VERTICES + 1) as f64);
        for kind in [NodeKind::Circle, NodeKind::Polygon] {
            let radius = Value::Number(10.);
            assert!(run(kind, &[&radius, &over], &|| false).is_err(), "{kind:?}");
        }
        let (radius, height, turns) = (Value::Number(10.), Value::Number(10.), Value::Number(2.));
        let over = Value::Number(MAX_VERTICES as f64);
        assert!(
            run(NodeKind::Helix, &[&radius, &height, &turns, &over], &|| {
                false
            })
            .is_err()
        );
    }

    #[test]
    fn star_rejects_overflowing_division_counts_before_doubling() {
        let (radius, inner) = (Value::Number(10.), Value::Number(5.));
        let count = Value::Number(f64::MAX);
        assert!(run(NodeKind::Star, &[&radius, &inner, &count], &|| false).is_err());
    }

    #[test]
    fn extrude_rejects_zero_or_overflowing_layer_counts() {
        let profile = Curve {
            points: vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.], [0., 10., 0.]],
            closed: true,
            geometry: None,
        };
        assert!(extrude(&profile, 10., 0, &|| false).is_err());
        assert!(extrude(&profile, 10., usize::MAX, &|| false).is_err());
    }

    #[test]
    fn revolve_rejects_zero_or_overflowing_step_counts() {
        let axial = Curve {
            points: vec![[10., 0., 0.], [10., 0., 10.]],
            closed: false,
            geometry: None,
        };
        assert!(revolve(&axial, 90., 0, &|| false).is_err());
        assert!(revolve(&axial, 90., usize::MAX, &|| false).is_err());
    }

    #[test]
    fn vase_rejects_zero_or_overflowing_layer_counts() {
        assert!(vase(20., 80., 2., 0, 0., 64, 0, &|| false).is_err());
        assert!(vase(20., 80., 2., 0, 0., 64, usize::MAX, &|| false).is_err());
    }

    #[test]
    fn curve_primitives_reject_non_finite_or_negative_radii() {
        let segments = Value::Number(8.);
        // Value::number() rejects non-finite numbers before run() reaches any
        // node-specific guard, so NaN/±inf stop at the generic input error.
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let radius = Value::Number(bad);
            let err = run(NodeKind::Circle, &[&radius, &segments], &|| false).unwrap_err();
            assert!(
                err.contains("数値を接続してください。"),
                "circle {bad}: {err}"
            );
            let err = run(NodeKind::Polygon, &[&radius, &segments], &|| false).unwrap_err();
            assert!(
                err.contains("数値を接続してください。"),
                "polygon {bad}: {err}"
            );
        }
        // Circle radii must stay positive: finite zero/negative values reach
        // the new early guard (main only failed later in CurveGeometry::circle).
        for bad in [0., -1.] {
            let radius = Value::Number(bad);
            let err = run(NodeKind::Circle, &[&radius, &segments], &|| false).unwrap_err();
            assert!(
                err.contains("円の半径には正の有限値が必要です。"),
                "circle {bad}: {err}"
            );
        }
        // Polygon radii only require finiteness: a negative radius produced a
        // valid rotated polygon before, so keep accepting it.
        let neg_radius = Value::Number(-10.);
        assert!(run(NodeKind::Polygon, &[&neg_radius, &segments], &|| false).is_ok());
        let inner = Value::Number(5.);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let radius = Value::Number(bad);
            let err = run(NodeKind::Star, &[&radius, &inner, &segments], &|| false).unwrap_err();
            assert!(
                err.contains("数値を接続してください。"),
                "star outer {bad}: {err}"
            );
        }
        // Finite outer radii at or below the inner radius are still rejected by
        // the existing inner < outer check, not by a sign restriction.
        for bad in [0., -1.] {
            let radius = Value::Number(bad);
            let err = run(NodeKind::Star, &[&radius, &inner, &segments], &|| false).unwrap_err();
            assert!(
                err.contains("内半径は外半径より小さくしてください。"),
                "star outer {bad}: {err}"
            );
        }
        let radius = Value::Number(10.);
        for bad_inner in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let inner = Value::Number(bad_inner);
            let err = run(NodeKind::Star, &[&radius, &inner, &segments], &|| false).unwrap_err();
            assert!(
                err.contains("数値を接続してください。"),
                "star inner {bad_inner}: {err}"
            );
        }
        // Both radii negative (with inner < outer) is a rotated star, as before.
        let neg_outer = Value::Number(-5.);
        let neg_inner = Value::Number(-10.);
        assert!(
            run(
                NodeKind::Star,
                &[&neg_outer, &neg_inner, &segments],
                &|| false
            )
            .is_ok()
        );
    }

    #[test]
    fn helix_rejects_non_finite_shape_parameters_but_keeps_signed_values() {
        let (radius, height, turns, segments) = (
            Value::Number(10.),
            Value::Number(10.),
            Value::Number(2.),
            Value::Number(16.),
        );
        // Value::number() rejects non-finite inputs before the Helix guard.
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let value = Value::Number(bad);
            let err = run(
                NodeKind::Helix,
                &[&value, &height, &turns, &segments],
                &|| false,
            )
            .unwrap_err();
            assert!(
                err.contains("数値を接続してください。"),
                "helix radius {bad}: {err}"
            );
            let err = run(
                NodeKind::Helix,
                &[&radius, &value, &turns, &segments],
                &|| false,
            )
            .unwrap_err();
            assert!(
                err.contains("数値を接続してください。"),
                "helix height {bad}: {err}"
            );
            let err = run(
                NodeKind::Helix,
                &[&radius, &height, &value, &segments],
                &|| false,
            )
            .unwrap_err();
            assert!(
                err.contains("数値を接続してください。"),
                "helix turns {bad}: {err}"
            );
        }
        // Negative radius, height and turns are signed geometric choices.
        let neg_radius = Value::Number(-10.);
        assert!(
            run(
                NodeKind::Helix,
                &[&neg_radius, &height, &turns, &segments],
                &|| false
            )
            .is_ok()
        );
        let neg_height = Value::Number(-10.);
        assert!(
            run(
                NodeKind::Helix,
                &[&radius, &neg_height, &turns, &segments],
                &|| false
            )
            .is_ok()
        );
        let neg_turns = Value::Number(-2.);
        assert!(
            run(
                NodeKind::Helix,
                &[&radius, &height, &neg_turns, &segments],
                &|| false
            )
            .is_ok()
        );
    }

    #[test]
    fn extrude_and_revolve_reject_non_finite_shape_parameters() {
        let profile = Curve {
            points: vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.], [0., 10., 0.]],
            closed: true,
            geometry: None,
        };
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let err = extrude(&profile, bad, 1, &|| false).unwrap_err();
            assert!(
                err.contains("押し出しの高さには有限値が必要です。"),
                "height {bad}: {err}"
            );
        }
        assert!(extrude(&profile, -10., 1, &|| false).is_ok());
        let axial = Curve {
            points: vec![[10., 0., 0.], [10., 0., 10.]],
            closed: false,
            geometry: None,
        };
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let err = revolve(&axial, bad, 4, &|| false).unwrap_err();
            assert!(
                err.contains("回転角度には有限値が必要です。"),
                "angle {bad}: {err}"
            );
        }
        assert!(revolve(&axial, -90., 4, &|| false).is_ok());
    }

    #[test]
    fn vase_rejects_non_finite_or_negative_shape_parameters() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0., -1.] {
            let err = vase(bad, 80., 2., 0, 0., 64, 4, &|| false).unwrap_err();
            assert!(
                err.contains("花瓶の半径と高さには正の有限値が必要です。"),
                "radius {bad}: {err}"
            );
            let err = vase(20., bad, 2., 0, 0., 64, 4, &|| false).unwrap_err();
            assert!(
                err.contains("花瓶の半径と高さには正の有限値が必要です。"),
                "height {bad}: {err}"
            );
        }
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.] {
            let err = vase(20., 80., bad, 0, 0., 64, 4, &|| false).unwrap_err();
            assert!(
                err.contains("花瓶の肉厚には 0 以上の有限値、波の大きさには有限値が必要です。"),
                "thickness {bad}: {err}"
            );
        }
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let err = vase(20., 80., 2., 0, bad, 64, 4, &|| false).unwrap_err();
            assert!(
                err.contains("花瓶の肉厚には 0 以上の有限値、波の大きさには有限値が必要です。"),
                "amplitude {bad}: {err}"
            );
        }
        // Negative amplitude only flips the lobe phase.
        assert!(vase(20., 80., 2., 3, -0.2, 64, 4, &|| false).is_ok());
    }

    #[test]
    fn generation_count_accepts_exact_limit_and_rejects_fractional_or_outside() {
        assert_eq!(generation_count(0., 7).unwrap(), 0);
        assert_eq!(generation_count(7., 7).unwrap(), 7);
        assert_eq!(
            generation_count(MAX_VERTICES as f64, MAX_VERTICES).unwrap(),
            MAX_VERTICES
        );
        assert!(generation_count(8., 7).is_err());
        assert!(generation_count(1.5, 7).is_err());
        assert!(generation_count(-1., 7).is_err());
        assert!(generation_count(f64::NAN, 7).is_err());
        assert!(generation_count(f64::INFINITY, 7).is_err());
    }

    #[test]
    fn curve_primitive_spec_boundaries_still_generate() {
        let radius = Value::Number(10.);
        for n in [8., 256.] {
            let made = run(NodeKind::Circle, &[&radius, &Value::Number(n)], &|| false).unwrap();
            assert_eq!(curve_len(&made), n as usize);
        }
        for n in [3., 64.] {
            let made = run(NodeKind::Polygon, &[&radius, &Value::Number(n)], &|| false).unwrap();
            assert_eq!(curve_len(&made), n as usize);
        }
        let inner = Value::Number(5.);
        for n in [3., 48.] {
            let made = run(
                NodeKind::Star,
                &[&radius, &inner, &Value::Number(n)],
                &|| false,
            )
            .unwrap();
            assert_eq!(curve_len(&made), (n as usize) * 2);
        }
        let (height, turns) = (Value::Number(10.), Value::Number(2.));
        for n in [16., 1024.] {
            let made = run(
                NodeKind::Helix,
                &[&radius, &height, &turns, &Value::Number(n)],
                &|| false,
            )
            .unwrap();
            assert_eq!(curve_len(&made), n as usize + 1);
        }
    }

    #[test]
    fn positive_minimum_counts_are_accepted_by_curve_guards() {
        let radius = Value::Number(10.);
        let one = Value::Number(1.);
        let made = run(NodeKind::Circle, &[&radius, &one], &|| false).unwrap();
        assert_eq!(curve_len(&made), 1);
        let made = run(
            NodeKind::Star,
            &[&radius, &Value::Number(5.), &one],
            &|| false,
        )
        .unwrap();
        assert_eq!(curve_len(&made), 2);
        let made = run(
            NodeKind::Helix,
            &[&radius, &Value::Number(10.), &Value::Number(1.), &one],
            &|| false,
        )
        .unwrap();
        assert_eq!(curve_len(&made), 2);
    }

    #[test]
    fn fractional_count_is_rejected_by_normal_graph_before_generation() {
        // The graph input contract already rejects fractions for integer ports;
        // the generation guard never sees them. Keep that legacy behavior.
        let mut g = Graph::default();
        let number = g.add(NodeKind::Number, [0., 0.]).unwrap();
        g.node_mut(number)
            .unwrap()
            .params
            .insert("value".into(), 8.5);
        let circle = add(&mut g, NodeKind::Circle);
        g.connect(number, circle, "segments").unwrap();
        let ev = Evaluator::default().evaluate(&g, &|| false);
        let err = ev.outputs[&circle].as_ref().unwrap_err();
        assert!(err.contains("整数"), "{err}");

        // Stored parameters, including loaded-file values, use the same check.
        let mut g = Graph::default();
        let circle = add(&mut g, NodeKind::Circle);
        g.node_mut(circle)
            .unwrap()
            .params
            .insert("segments".into(), 8.5);
        let ev = Evaluator::default().evaluate(&g, &|| false);
        let err = ev.outputs[&circle].as_ref().unwrap_err();
        assert!(err.contains("整数"), "{err}");
    }

    #[test]
    fn out_of_range_count_is_rejected_before_generation_cap() {
        let mut g = Graph::default();
        let circle = add(&mut g, NodeKind::Circle);
        g.node_mut(circle)
            .unwrap()
            .params
            .insert("segments".into(), 1e300);
        let ev = Evaluator::default().evaluate(&g, &|| false);
        let err = ev.outputs[&circle].as_ref().unwrap_err();
        assert!(err.contains("256"), "{err}");
    }

    #[test]
    #[ignore = "manual release timing; no machine-dependent assertion"]
    fn legacy_mesh_generation_benchmark() {
        use std::hint::black_box;
        use std::time::Instant;

        for (label, size) in [("plane", 499), ("cylinder", 100_000)] {
            let generate = || {
                if label == "plane" {
                    plane(100., 100., size, &|| false)
                } else {
                    cylinder(1000., 100., size, &|| false)
                }
                .unwrap()
            };
            let warm = generate();
            validate_mesh(&warm, &|| false).unwrap();
            let (vertices, triangles) = (warm.vertices.len(), warm.triangles.len());
            drop(warm);
            let mut times = Vec::with_capacity(7);
            for _ in 0..7 {
                let start = Instant::now();
                let m = generate();
                validate_mesh(&m, &|| false).unwrap();
                times.push(start.elapsed());
                black_box(m);
            }
            times.sort_unstable();
            eprintln!(
                "{label}: {vertices} vertices, {triangles} triangles, median {:?}",
                times[3]
            );
        }
    }

    #[test]
    fn concave_star_extrusion_has_expected_volume() {
        let mut g = Graph::default();
        let s = add(&mut g, NodeKind::Star);
        let e = add(&mut g, NodeKind::Extrude);
        g.connect(s, e, "curve").unwrap();
        let ev = Evaluator::default().evaluate(&g, &|| false);
        let m = mesh_of(&ev, e);
        closed_positive(&m);
        let volume = m
            .triangles
            .iter()
            .map(|t| {
                dot(
                    m.vertices[t[0] as usize],
                    cross(m.vertices[t[1] as usize], m.vertices[t[2] as usize]),
                ) / 6.
            })
            .sum::<f64>();
        let expected = 7. * 30. * 16. * (PI / 7.).sin() * 40.;
        assert!((volume - expected).abs() < expected * 1e-9);
    }
    #[test]
    fn changed_parameter_only_recomputes_descendants() {
        let mut g = Graph::default();
        let n = add(&mut g, NodeKind::Number);
        let a = add(&mut g, NodeKind::Add);
        let b = add(&mut g, NodeKind::Box);
        g.connect(n, a, "a").unwrap();
        let mut engine = Evaluator::default();
        assert_eq!(engine.evaluate(&g, &|| false).computed, 3);
        g.node_mut(n).unwrap().params.insert("value".into(), 8.);
        let ev = engine.evaluate(&g, &|| false);
        assert_eq!((ev.computed, ev.cached), (2, 1));
        assert!(ev.outputs[&b].is_ok());
    }
    #[test]
    fn moving_renaming_and_hiding_cards_do_not_invalidate_cache() {
        let mut g = Graph::default();
        let id = add(&mut g, NodeKind::Vase);
        let mut engine = Evaluator::default();
        engine.evaluate(&g, &|| false);
        let n = g.node_mut(id).unwrap();
        n.position = [20., 30.];
        n.name = "作品".into();
        n.preview = false;
        let ev = engine.evaluate(&g, &|| false);
        assert_eq!((ev.computed, ev.cached), (0, 1));
    }
    #[test]
    fn error_does_not_leave_previous_geometry_in_output() {
        let mut g = Graph::default();
        let v = add(&mut g, NodeKind::Vase);
        let o = add(&mut g, NodeKind::Output);
        g.connect(v, o, "geometry").unwrap();
        let mut engine = Evaluator::default();
        assert!(engine.evaluate(&g, &|| false).outputs[&o].is_ok());
        g.node_mut(v)
            .unwrap()
            .params
            .insert("thickness".into(), 40.);
        let ev = engine.evaluate(&g, &|| false);
        assert!(ev.outputs[&v].is_err());
        assert!(ev.outputs[&o].is_err());
    }
    #[test]
    fn dense_math_graph_preserves_matching_and_paths() {
        let mut g = Graph::default();
        let a = add(&mut g, NodeKind::Series);
        let b = add(&mut g, NodeKind::Series);
        let target = add(&mut g, NodeKind::Add);
        g.node_mut(a).unwrap().params.insert("count".into(), 257.);
        g.node_mut(b).unwrap().params.insert("count".into(), 1.);
        g.connect(a, target, "a").unwrap();
        g.connect(b, target, "b").unwrap();
        for (mode, n) in [(0., 257), (1., 1), (2., 257)] {
            g.node_mut(target)
                .unwrap()
                .params
                .insert(dt::MATCH_PARAM.into(), mode);
            let ev = Evaluator::default().evaluate(&g, &|| false);
            let x = &ev.outputs[&a].as_ref().unwrap().branches[&vec![0]];
            let y = &ev.outputs[&b].as_ref().unwrap().branches[&vec![0]];
            let result = ev.outputs[&target].as_ref().unwrap();
            assert_eq!(result.branches.len(), 1);
            let actual = &result.branches[&vec![0]];
            assert_eq!(actual.len(), n);
            for (i, v) in actual.iter().enumerate() {
                let expected = run(NodeKind::Add, &[&x[i], &y[0]], &|| false).unwrap();
                assert_eq!(v, &expected[0]);
            }
        }
        g.node_mut(b).unwrap().params.insert("count".into(), 0.);
        let ev = Evaluator::default().evaluate(&g, &|| false);
        assert_eq!(ev.outputs[&target].as_ref().unwrap().item_count(), 0);
    }

    #[test]
    #[ignore = "release benchmark of streamed dense node batches"]
    fn benchmark_dense_math_vector_nodes() {
        use std::hint::black_box;
        const CHUNK: usize = 4096;
        let numbers: Vec<_> = (0..CHUNK)
            .map(|i| Value::Number(i as f64 / 17. - 20.))
            .collect();
        let numbers_b: Vec<_> = (0..CHUNK)
            .map(|i| Value::Number((i % 97 + 1) as f64 / 19.))
            .collect();
        let points: Vec<_> = (0..CHUNK)
            .map(|i| Value::Point([i as f64 / 17., -2., 0.125]))
            .collect();
        let points_b: Vec<_> = (0..CHUNK)
            .map(|i| Value::Point([1., (i % 97) as f64 / 19., -0.25]))
            .collect();
        for kind in [
            NodeKind::Add,
            NodeKind::Subtract,
            NodeKind::Multiply,
            NodeKind::Divide,
            NodeKind::DotProduct,
            NodeKind::CrossProduct,
            NodeKind::VectorLength,
            NodeKind::Unitize,
            NodeKind::VectorAddition,
            NodeKind::VectorSubtraction,
            NodeKind::VectorMultiply,
            NodeKind::VectorDivide,
        ] {
            let (a, b): (&[Value], Option<&[Value]>) = match kind {
                NodeKind::Add | NodeKind::Subtract | NodeKind::Multiply | NodeKind::Divide => {
                    (&numbers, Some(&numbers_b))
                }
                NodeKind::VectorLength | NodeKind::Unitize => (&points, None),
                NodeKind::VectorMultiply | NodeKind::VectorDivide => (&points, Some(&numbers_b)),
                _ => (&points, Some(&points_b)),
            };
            let scalar = |size: usize| {
                let mut out = Vec::with_capacity(size);
                for i in 0..size {
                    let made = if let Some(b) = b {
                        run(kind, &[&a[i], &b[i]], &|| false)
                    } else {
                        run(kind, &[&a[i]], &|| false)
                    };
                    out.extend(made.unwrap());
                }
                out
            };
            let batch = |size: usize| {
                let lists: Vec<&[Value]> = if let Some(b) = b {
                    vec![&a[..size], &b[..size]]
                } else {
                    vec![&a[..size]]
                };
                crate::math_nodes::batch::try_dense(kind, &lists, size, &|| false)
                    .unwrap()
                    .unwrap()
            };
            // Compare every lane of a representative batch before timing.
            assert_eq!(scalar(CHUNK), batch(CHUNK));
            for count in [100_000usize, 1_000_000, 10_000_000] {
                let time = |evaluate: &dyn Fn(usize) -> Vec<Value>| {
                    let start = std::time::Instant::now();
                    for offset in (0..count).step_by(CHUNK) {
                        black_box(evaluate((count - offset).min(CHUNK)));
                    }
                    start.elapsed().as_secs_f64() * 1000.
                };
                let mut before = [0.; 3];
                let mut after = [0.; 3];
                for trial in 0..3 {
                    before[trial] = time(&scalar);
                    after[trial] = time(&batch);
                }
                before.sort_by(f64::total_cmp);
                after.sort_by(f64::total_cmp);
                println!(
                    "{kind:?} streamed n={count}: scalar={:.3} ms batch={:.3} ms ratio={:.3}x",
                    before[1],
                    after[1],
                    before[1] / after[1]
                );
            }
        }
    }

    #[test]
    fn lists_repeat_last_item_and_empty_branches_survive() {
        let mut g = Graph::default();
        let s = add(&mut g, NodeKind::Series);
        let a = add(&mut g, NodeKind::Add);
        g.node_mut(s).unwrap().params.insert("count".into(), 3.);
        g.connect(s, a, "a").unwrap();
        let mut engine = Evaluator::default();
        let ev = engine.evaluate(&g, &|| false);
        let t = ev.outputs[&a].as_ref().unwrap();
        assert_eq!(
            t.branches[&vec![0]],
            vec![Value::Number(10.), Value::Number(20.), Value::Number(30.)]
        );
        g.node_mut(s).unwrap().params.insert("count".into(), 0.);
        let gr = add(&mut g, NodeKind::Graft);
        g.connect(a, gr, "geometry").unwrap();
        let ev = engine.evaluate(&g, &|| false);
        let t = ev.outputs[&gr].as_ref().unwrap();
        assert_eq!(t.item_count(), 0);
        assert_eq!(t.branches.len(), 1);
    }
    #[test]
    fn graft_broadcast_does_not_add_spurious_root_branch() {
        let mut g = Graph::default();
        let s = add(&mut g, NodeKind::Series);
        g.node_mut(s).unwrap().params.insert("count".into(), 3.);
        let gr = add(&mut g, NodeKind::Graft);
        let a = add(&mut g, NodeKind::Add);
        g.connect(s, gr, "geometry").unwrap();
        g.connect(gr, a, "a").unwrap();
        let ev = Evaluator::default().evaluate(&g, &|| false);
        let t = ev.outputs[&a].as_ref().unwrap();
        assert_eq!(t.branches.len(), 3);
        assert!(!t.branches.contains_key(&vec![0]));
    }
    #[test]
    fn connected_inputs_borrow_until_a_transform_is_needed() {
        let mut graph = Graph::default();
        let source = add(&mut graph, NodeKind::Number);
        let target = add(&mut graph, NodeKind::Add);
        graph.connect(source, target, "a").unwrap();
        let original = Tree {
            branches: BTreeMap::from([
                (vec![1], vec![Value::Number(3.)]),
                (vec![2], vec![Value::Number(4.)]),
            ]),
        };
        let outputs = Outputs::from([(source, Ok(original))]);
        let original = outputs[&source].as_ref().unwrap();
        let inputs = node_inputs(graph.node(target).unwrap(), &outputs, &|| false).unwrap();
        assert!(matches!(&inputs[0], Cow::Borrowed(t) if std::ptr::eq(*t, original)));

        graph
            .node_mut(target)
            .unwrap()
            .params
            .insert(format!("{}a", dt::PORT_PREFIX), 1.);
        let inputs = node_inputs(graph.node(target).unwrap(), &outputs, &|| false).unwrap();
        assert!(matches!(&inputs[0], Cow::Owned(_)));
        assert_eq!(*inputs[0], dt::flatten(original).unwrap());
        assert_eq!(original.branches.len(), 2);
    }

    #[test]
    fn graft_preserves_value_when_deeper_empty_path_collides() {
        // Construct a valid mixed-depth tree at the evaluator boundary; do not
        // depend on a particular graph's path-matching rules to create it.
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let graft = graph.add(NodeKind::Graft, [0., 0.]).unwrap();
        graph.connect(source, graft, "geometry").unwrap();
        let input = Tree {
            branches: BTreeMap::from([
                (vec![0], vec![Value::Number(42.), Value::Number(17.)]),
                (vec![0, 0], vec![]),
                (vec![3], vec![]),
                (vec![4, 2], vec![Value::Number(8.)]),
            ]),
        };
        let outputs = Outputs::from([(source, Ok(input.clone()))]);
        let result = evaluate_node(graph.node(graft).unwrap(), &outputs, &|| false).unwrap();
        assert_eq!(result.item_count(), input.item_count());
        assert_eq!(result.branches[&vec![0, 0]], vec![Value::Number(42.)]);
        assert_eq!(result.branches[&vec![0, 1]], vec![Value::Number(17.)]);
        assert_eq!(result.branches[&vec![3]], Vec::<Value>::new());
        assert_eq!(result.branches[&vec![4, 2, 0]], vec![Value::Number(8.)]);
    }

    #[test]
    fn singleton_grafted_branch_is_not_duplicated_by_constants() {
        let mut g = Graph::default();
        let n = add(&mut g, NodeKind::Number);
        let gr = add(&mut g, NodeKind::Graft);
        let a = add(&mut g, NodeKind::Add);
        g.connect(n, gr, "geometry").unwrap();
        g.connect(gr, a, "a").unwrap();
        let ev = Evaluator::default().evaluate(&g, &|| false);
        let t = ev.outputs[&a].as_ref().unwrap();
        assert_eq!(t.branches.len(), 1);
        assert_eq!(t.item_count(), 1);
        assert!(t.branches.contains_key(&vec![0, 0]));
    }
    #[test]
    fn separate_radius_and_height_lists_produce_a_closed_loft() {
        let mut g = Graph::default();
        let rs = add(&mut g, NodeKind::Series);
        g.node_mut(rs).unwrap().params.extend([
            ("start".into(), 14.),
            ("step".into(), 3.),
            ("count".into(), 6.),
        ]);
        let zs = add(&mut g, NodeKind::Series);
        g.node_mut(zs).unwrap().params.extend([
            ("start".into(), 0.),
            ("step".into(), 20.),
            ("count".into(), 6.),
        ]);
        let c = add(&mut g, NodeKind::Circle);
        let mv = add(&mut g, NodeKind::Move);
        let l = add(&mut g, NodeKind::Loft);
        g.connect(rs, c, "radius").unwrap();
        g.connect(c, mv, "geometry").unwrap();
        g.connect(zs, mv, "z").unwrap();
        g.connect(mv, l, "curves").unwrap();
        let ev = Evaluator::default().evaluate(&g, &|| false);
        closed_positive(&mesh_of(&ev, l));
    }
    #[test]
    fn cancelling_does_not_poison_cache() {
        let mut g = Graph::default();
        let id = add(&mut g, NodeKind::Vase);
        let mut engine = Evaluator::default();
        let ev = engine.evaluate(&g, &|| true);
        assert!(ev.cancelled);
        assert!(ev.outputs.is_empty());
        let ev = engine.evaluate(&g, &|| false);
        assert!(ev.outputs[&id].is_ok());
        assert_eq!(ev.computed, 1);
    }
    #[test]
    fn oversized_array_is_rejected_before_allocating() {
        let mut g = Graph::default();
        let v = add(&mut g, NodeKind::Vase);
        let a = add(&mut g, NodeKind::LinearArray);
        g.node_mut(a).unwrap().params.insert("count".into(), 128.);
        g.connect(v, a, "geometry").unwrap();
        let ev = Evaluator::default().evaluate(&g, &|| false);
        assert!(ev.outputs[&a].is_err());
    }
    #[test]
    fn self_intersecting_profile_is_rejected() {
        let c = Curve {
            points: vec![[0., 0., 0.], [10., 10., 0.], [0., 10., 0.], [10., 0., 0.]],
            closed: true,
            geometry: None,
        };
        assert!(extrude(&c, 10., 1, &|| false).is_err());
    }
    #[test]
    fn bad_division_is_local_to_its_descendants() {
        let mut g = Graph::default();
        let d = add(&mut g, NodeKind::Divide);
        g.node_mut(d).unwrap().params.insert("b".into(), 0.);
        let a = add(&mut g, NodeKind::Add);
        let b = add(&mut g, NodeKind::Box);
        g.connect(d, a, "a").unwrap();
        let ev = Evaluator::default().evaluate(&g, &|| false);
        assert!(ev.outputs[&d].is_err());
        assert!(ev.outputs[&a].is_err());
        assert!(ev.outputs[&b].is_ok());
    }
}

#[cfg(test)]
mod generation_regressions {
    use super::*;

    #[test]
    fn series_and_range_at_graph_limit_and_invalid_counts() {
        let start = Value::Number(2.5);
        let step = Value::Number(-0.125);
        let count = Value::Number(MAX_ITEMS as f64);
        let args = [&start, &step, &count];
        let series = run(NodeKind::Series, &args, &|| false).unwrap();
        assert_eq!(series.len(), MAX_ITEMS);
        for (i, value) in series.iter().enumerate() {
            assert_eq!(*value, Value::Number(2.5 - 0.125 * i as f64));
        }
        let range = run(NodeKind::Range, &args, &|| false).unwrap();
        assert_eq!(range.len(), MAX_ITEMS);
        assert_eq!(range[0], start);
        assert_eq!(range[MAX_ITEMS - 1], step);
        for bad in [f64::MAX, -1., 1.5, f64::NAN, 1_000_000.] {
            let count = Value::Number(bad);
            assert!(run(NodeKind::Series, &[&start, &step, &count], &|| false).is_err());
        }
        assert!(run(NodeKind::Series, &args, &|| true).is_err());
        assert!(generation_buffer::<Value>(usize::MAX).is_err());
    }
}

#[cfg(test)]
mod output_identity_tests;
