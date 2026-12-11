//! Bounded, reusable CPU dispatch for the evaluator's existing independent batches.
//! Dependency discovery, revision/cache bookkeeping and publication stay in engine.rs.
use crate::model::{Node, NodeId, NodeKind, Tree, Value};
use rayon::ThreadPool;
use rayon::prelude::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

// Reserve logical CPU capacity rather than guessing which core is a P/E core.
// The OS remains responsible for placement, priority and power management.
pub(super) fn worker_limit(logical: usize, maximum: usize) -> usize {
    let reserved = if logical >= 12 { 2 } else { 1 };
    logical.saturating_sub(reserved).clamp(1, maximum.max(1))
}

struct LaneBudget(AtomicUsize);

impl LaneBudget {
    const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    fn try_acquire(&self, lanes: usize, limit: usize) -> Option<LanePermit<'_>> {
        let mut used = self.0.load(Ordering::Acquire);
        loop {
            let total = used.checked_add(lanes).filter(|&total| total <= limit)?;
            match self
                .0
                .compare_exchange_weak(used, total, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => break,
                Err(actual) => used = actual,
            }
        }
        Some(LanePermit {
            budget: self,
            lanes,
        })
    }
}

struct LanePermit<'a> {
    budget: &'a LaneBudget,
    lanes: usize,
}

impl Drop for LanePermit<'_> {
    fn drop(&mut self) {
        self.budget.0.fetch_sub(self.lanes, Ordering::AcqRel);
    }
}

// Bounds admitted private Rayon pool capacity across callers, not unrelated
// application threads or caller threads taking the serial fallback.
static ACTIVE_LANES: LaneBudget = LaneBudget::new();

struct CachedPool {
    lanes: usize,
    pool: Option<ThreadPool>,
}

// The GUI compute thread runs many evaluations. Keep at most one private pool
// per calling thread, not one pool per graph, level or Evaluator instance.
// A failed build is remembered at the same capacity to avoid retrying every batch.
thread_local! {
    static POOL: RefCell<Option<CachedPool>> = const { RefCell::new(None) };
}

/// Only bypass parallel dispatch for provably small arithmetic work. Unknown
/// node kinds, fixed values and non-scalar inputs remain eligible; do not walk
/// large trees or estimate the cost of geometry in the scheduling hot path.
fn cheap_scalar(node: &Node, outputs: &BTreeMap<NodeId, Result<Tree, String>>) -> bool {
    if node.baked.is_some()
        || !matches!(
            node.kind,
            NodeKind::Number
                | NodeKind::Add
                | NodeKind::Subtract
                | NodeKind::Multiply
                | NodeKind::Divide
        )
    {
        return false;
    }
    node.inputs.values().all(|source| {
        outputs
            .get(source)
            .and_then(|result| result.as_ref().ok())
            .is_some_and(|tree| {
                tree.branches.len() == 1
                    && tree.branches.first_key_value().is_some_and(|(_, values)| {
                        values.len() == 1 && matches!(values.first(), Some(Value::Number(_)))
                    })
            })
    })
}

pub(super) fn should_parallelize<'a>(
    threads: usize,
    nodes: impl Iterator<Item = &'a Node>,
    outputs: &BTreeMap<NodeId, Result<Tree, String>>,
) -> bool {
    // A single expensive miss plus a handful of scalar operations does not
    // justify dispatch. Two expensive misses can benefit even in a tiny graph.
    threads > 1
        && nodes
            .filter(|node| !cheap_scalar(node, outputs))
            .take(2)
            .count()
            == 2
}

pub(super) fn with_pool(
    threads: usize,
    width: usize,
    limit: usize,
    run: impl FnOnce(Option<&ThreadPool>),
) {
    with_pool_budget(&ACTIVE_LANES, threads, width, limit, run);
}

fn with_pool_budget(
    budget: &LaneBudget,
    threads: usize,
    width: usize,
    limit: usize,
    run: impl FnOnce(Option<&ThreadPool>),
) {
    let threads = threads.min(limit);
    let lanes = threads.min(width);
    // Avoid nested pools when invoked from another Rayon worker, and never
    // spawn on the serial path. A reentrant borrow also falls back safely.
    if lanes < 2 || rayon::current_thread_index().is_some() {
        run(None);
        return;
    }
    POOL.with(|cache| {
        let Ok(mut cache) = cache.try_borrow_mut() else {
            run(None);
            return;
        };
        let reuse = cache
            .as_ref()
            .is_some_and(|cached| cached.lanes >= lanes && cached.lanes <= threads);
        // Account for the full capacity of a reused pool, including nested
        // Rayon work. Never wait for a permit on an evaluation/UI caller.
        let capacity = if reuse {
            cache.as_ref().map_or(lanes, |cached| cached.lanes)
        } else {
            lanes
        };
        let Some(permit) = budget.try_acquire(capacity, limit) else {
            run(None);
            return;
        };
        if !reuse {
            // Release the previous pool before creating a larger/smaller one.
            *cache = None;
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(lanes)
                .thread_name(|index| format!("nodes-eval-{index}"))
                .build()
                .ok();
            *cache = Some(CachedPool { lanes, pool });
        }
        if let Some(pool) = cache.as_ref().and_then(|cached| cached.pool.as_ref()) {
            run(Some(pool));
        } else {
            // Failed builds and serial fallback need no parallel permits.
            drop(permit);
            run(None);
        }
    });
}

/// Indexed, disjoint result slots let Rayon steal work without locking or
/// changing output order. Install joins every borrowed task before returning.
pub(super) fn for_each<T: Send>(
    pool: Option<&ThreadPool>,
    tasks: &mut [T],
    work: impl Fn(usize, &mut T) + Send + Sync,
) {
    if let Some(pool) = pool {
        pool.install(|| {
            tasks
                .par_iter_mut()
                .with_max_len(1)
                .enumerate()
                .for_each(|(index, task)| work(index, task));
        });
    } else {
        for (index, task) in tasks.iter_mut().enumerate() {
            work(index, task);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Graph;

    #[test]
    fn reserve_cpu_headroom_without_assuming_core_types() {
        let cases = [(0, 1), (1, 1), (2, 1), (4, 3), (8, 7), (12, 8), (32, 8)];
        for (logical, expected) in cases {
            assert_eq!(worker_limit(logical, 8), expected);
        }
        assert_eq!(worker_limit(64, 3), 3);
    }

    #[test]
    fn budget_never_waits_and_is_released_on_unwind() {
        let budget = LaneBudget::new();
        let first = budget.try_acquire(3, 4).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert!(budget.try_acquire(2, 4).is_none());
                assert!(budget.try_acquire(1, 4).is_some());
            });
        });
        drop(first);
        assert_eq!(budget.0.load(Ordering::Acquire), 0);
        let result = std::panic::catch_unwind(|| {
            let _permit = budget.try_acquire(4, 4).unwrap();
            panic!("test permit release");
        });
        assert!(result.is_err());
        assert_eq!(budget.0.load(Ordering::Acquire), 0);
        assert!(budget.try_acquire(4, 4).is_some());
    }

    #[test]
    fn busy_budget_uses_serial_without_churning_cached_pool() {
        let budget = LaneBudget::new();
        let mut original = Vec::new();
        with_pool_budget(&budget, 4, 4, 4, |pool| {
            original = pool.unwrap().broadcast(|_| std::thread::current().id());
        });
        let permit = budget.try_acquire(1, 4).unwrap();
        with_pool_budget(&budget, 4, 2, 4, |pool| assert!(pool.is_none()));
        drop(permit);
        with_pool_budget(&budget, 4, 2, 4, |pool| {
            assert_eq!(
                original,
                pool.unwrap().broadcast(|_| std::thread::current().id())
            );
        });
        assert_eq!(budget.0.load(Ordering::Acquire), 0);
    }

    #[test]
    fn scalar_batches_and_single_heavy_misses_stay_serial() {
        let mut graph = Graph::default();
        let scalar = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let add = graph.add(NodeKind::Add, [0., 0.]).unwrap();
        let first = graph.add(NodeKind::Sphere, [0., 0.]).unwrap();
        let second = graph.add(NodeKind::Sphere, [0., 0.]).unwrap();
        graph.connect(scalar, add, "a").unwrap();
        let outputs = BTreeMap::from([(scalar, Ok(Tree::single(Value::Number(2.))))]);
        let nodes = |ids: [NodeId; 2]| ids.map(|id| graph.node(id).unwrap()).into_iter();
        assert!(!should_parallelize(8, nodes([scalar, add]), &outputs));
        assert!(!should_parallelize(8, nodes([add, first]), &outputs));
        assert!(!should_parallelize(1, nodes([first, second]), &outputs));
        assert!(should_parallelize(2, nodes([first, second]), &outputs));
        // Missing or non-scalar inputs are deliberately not assumed cheap.
        assert!(should_parallelize(2, nodes([add, first]), &BTreeMap::new()));
    }

    #[test]
    fn private_pool_reuses_workers_and_respects_lower_caps() {
        let budget = LaneBudget::new();
        let mut first = Vec::new();
        with_pool_budget(&budget, 4, 4, 8, |pool| {
            let pool = pool.expect("four worker threads");
            assert_eq!(pool.current_num_threads(), 4);
            first = pool.broadcast(|_| std::thread::current().id());
        });
        with_pool_budget(&budget, 4, 2, 8, |pool| {
            let pool = pool.expect("reused worker threads");
            assert_eq!(pool.current_num_threads(), 4);
            let again = pool.broadcast(|_| std::thread::current().id());
            assert_eq!(again.len(), first.len());
            assert!(again.iter().all(|id| first.contains(id)));
        });
        with_pool_budget(&budget, 2, 4, 8, |pool| {
            assert_eq!(pool.expect("two worker threads").current_num_threads(), 2);
        });
        with_pool_budget(&budget, 1, 8, 8, |pool| assert!(pool.is_none()));
    }

    #[test]
    fn serial_fallback_and_work_stealing_write_each_index_once() {
        let budget = LaneBudget::new();
        let mut serial = [0usize; 8];
        for_each(None, &mut serial, |index, slot| *slot += index + 1);
        with_pool_budget(&budget, 4, 8, 8, |pool| {
            let pool = pool.expect("four worker threads");
            let mut parallel = [0usize; 8];
            for_each(Some(pool), &mut parallel, |index, slot| {
                assert!(rayon::current_thread_index().is_some_and(|i| i < 4));
                *slot += index + 1;
                // Recursive dispatch cannot create another pool or deadlock.
                with_pool_budget(&budget, 8, 8, 8, |nested| assert!(nested.is_none()));
            });
            assert_eq!(parallel, serial);
        });
    }
}
