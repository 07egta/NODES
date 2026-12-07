//! Bounded, reusable CPU dispatch for the evaluator's existing independent batches.
//! Dependency discovery, revision/cache bookkeeping and publication stay in engine.rs.
use crate::model::{Node, NodeId, NodeKind, Tree, Value};
use rayon::ThreadPool;
use rayon::prelude::*;
use std::cell::RefCell;
use std::collections::BTreeMap;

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

pub(super) fn with_pool(threads: usize, width: usize, run: impl FnOnce(Option<&ThreadPool>)) {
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
        run(cache.as_ref().and_then(|cached| cached.pool.as_ref()));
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
        let mut first = Vec::new();
        with_pool(4, 4, |pool| {
            let pool = pool.expect("four worker threads");
            assert_eq!(pool.current_num_threads(), 4);
            first = pool.broadcast(|_| std::thread::current().id());
        });
        with_pool(4, 2, |pool| {
            let pool = pool.expect("reused worker threads");
            assert_eq!(pool.current_num_threads(), 4);
            let again = pool.broadcast(|_| std::thread::current().id());
            assert_eq!(again.len(), first.len());
            assert!(again.iter().all(|id| first.contains(id)));
        });
        with_pool(2, 4, |pool| {
            assert_eq!(pool.expect("two worker threads").current_num_threads(), 2);
        });
        with_pool(1, 8, |pool| assert!(pool.is_none()));
    }

    #[test]
    fn serial_fallback_and_work_stealing_write_each_index_once() {
        let mut serial = [0usize; 8];
        for_each(None, &mut serial, |index, slot| *slot += index + 1);
        with_pool(4, 8, |pool| {
            let pool = pool.expect("four worker threads");
            let mut parallel = [0usize; 8];
            for_each(Some(pool), &mut parallel, |index, slot| {
                assert!(rayon::current_thread_index().is_some_and(|i| i < 4));
                *slot += index + 1;
                // Recursive dispatch cannot create another pool or deadlock.
                with_pool(8, 8, |nested| assert!(nested.is_none()));
            });
            assert_eq!(parallel, serial);
        });
    }
}
