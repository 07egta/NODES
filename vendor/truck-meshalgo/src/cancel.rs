//! SolidCraft: cooperative cancellation of long meshing and set operations.
//!
//! The caller installs a check with [`with`]; tessellation (and `truck-shapeops`, which uses
//! this module) looks at it every so often and, once it says stop, gives up at once with a
//! result that is not to be used (empty or missing meshes, no set operation). The caller must
//! look at its check afterwards and throw such a result away. Without a check nothing changes:
//! the checks only read, so results are the same bit for bit.
//!
//! The check is held per thread. Work handed to other threads carries it there ([`current`] and
//! [`with`] around each item), and every such item installs its own, so a worker that steals an
//! unrelated job while it waits runs that job under the job's own check.
//!
//! The parallel steps of a job under a check run on a worker pool of that job's own
//! ([`isolated`]): a worker of a cancelled job never waits for a long piece of another job that
//! it stole, and a job is never queued behind another job's pieces.

use std::cell::RefCell;
use std::sync::Arc;

/// Says whether the work should stop. Called often: keep it to a load or two.
pub type Check = Arc<dyn Fn() -> bool + Send + Sync>;

thread_local! {
    static CHECK: RefCell<Option<Check>> = const { RefCell::new(None) };
}

/// Run `f` with `check` (or with none: work that must not stop) over the work it does on this
/// thread; the previous check is back afterwards, also when `f` panics.
pub fn with<R>(check: Option<Check>, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Option<Check>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                let _ = CHECK.try_with(|c| *c.borrow_mut() = previous);
            }
        }
    }
    let previous = CHECK.try_with(|c| c.replace(check)).ok();
    let _restore = Restore(previous);
    f()
}

/// The check over this thread's work, to carry to the threads it hands work to.
pub fn current() -> Option<Check> {
    CHECK.try_with(|c| c.borrow().clone()).ok().flatten()
}

/// Whether the check over this thread's work says stop (`false` without one).
pub fn cancelled() -> bool {
    CHECK
        .try_with(|c| c.borrow().as_ref().is_some_and(|check| check()))
        .unwrap_or(false)
}

/// Whether `check` says stop (`false` for none); for work that holds its check itself.
pub fn says_stop(check: &Option<Check>) -> bool {
    check.as_ref().is_some_and(|check| check())
}

/// SolidCraft: run `op`, one parallel step of the work under this thread's check, on worker
/// threads that no other job's parallel work uses.
///
/// Rayon's workers steal: a worker that waits inside one job's parallel step runs whatever it
/// finds meanwhile, also a long piece of another job (one face's mesh, a second or more), and it
/// cannot get back to its own job before that piece is done. A cancelled job then waits for the
/// other job's work, and a job started while another runs queues behind that job's pieces. So,
/// when `op` starts off the worker pools under a check, it runs on a pool kept for that check
/// alone (the pieces of one job on several threads carry the same check and share one pool; a
/// pool is kept for the next job once its job is done). Nested steps already run on that pool's
/// workers. Work without a check, and work started on a pool's worker, runs where it did before.
/// Which threads run the pieces changes nothing in the results.
#[cfg(not(target_arch = "wasm32"))]
pub fn isolated<R: Send>(op: impl FnOnce() -> R + Send) -> R {
    if rayon::current_thread_index().is_none() {
        if let Some(check) = current() {
            if let Some(pool) = pools::lease(&check) {
                struct GiveBack(Check);
                impl Drop for GiveBack {
                    fn drop(&mut self) {
                        pools::give_back(&self.0);
                    }
                }
                let _give_back = GiveBack(check.clone());
                return pool.install(move || with(Some(check), op));
            }
        }
    }
    op()
}

/// SolidCraft: the worker pools of the jobs under a check (see [`isolated`]).
#[cfg(not(target_arch = "wasm32"))]
mod pools {
    use super::Check;
    use rayon::{ThreadPool, ThreadPoolBuilder};
    use std::sync::{Arc, Mutex};

    /// A pool in use by the job whose check is at `key`, from `users` threads.
    struct Lease {
        key: usize,
        pool: Arc<ThreadPool>,
        users: usize,
    }

    struct Pools {
        leased: Vec<Lease>,
        idle: Vec<Arc<ThreadPool>>,
    }

    static POOLS: Mutex<Pools> = Mutex::new(Pools { leased: Vec::new(), idle: Vec::new() });

    /// Idle pools kept for the next jobs (their threads sleep); more are let go.
    const KEEP_IDLE: usize = 4;

    /// A job's key: its check, which every piece of the job carries (the same `Arc`). The check
    /// lives at least as long as a lease taken for it, so no other job has its key meanwhile.
    fn key(check: &Check) -> usize {
        Arc::as_ptr(check) as *const () as usize
    }

    fn pools() -> std::sync::MutexGuard<'static, Pools> {
        POOLS.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The pool of `check`'s job (an idle or new one if the job has none yet); `None` when no
    /// pool can be started (the work then runs on the shared pool, as before).
    pub(super) fn lease(check: &Check) -> Option<Arc<ThreadPool>> {
        let key = key(check);
        let mut pools = pools();
        if let Some(lease) = pools.leased.iter_mut().find(|l| l.key == key) {
            lease.users += 1;
            return Some(lease.pool.clone());
        }
        let pool = match pools.idle.pop() {
            Some(pool) => pool,
            None => Arc::new(
                ThreadPoolBuilder::new()
                    // As many workers as the shared pool (asked off the pools: its size).
                    .num_threads(rayon::current_num_threads())
                    .thread_name(|i| format!("kernel-job-{i}"))
                    .build()
                    .ok()?,
            ),
        };
        pools.leased.push(Lease { key, pool: pool.clone(), users: 1 });
        Some(pool)
    }

    /// One thread of `check`'s job is done with its pool; the last one makes it idle.
    pub(super) fn give_back(check: &Check) {
        let key = key(check);
        let mut pools = pools();
        let Some(at) = pools.leased.iter().position(|l| l.key == key) else {
            return;
        };
        pools.leased[at].users -= 1;
        if pools.leased[at].users == 0 {
            let lease = pools.leased.swap_remove(at);
            if pools.idle.len() < KEEP_IDLE {
                pools.idle.push(lease.pool);
            }
        }
    }
}
