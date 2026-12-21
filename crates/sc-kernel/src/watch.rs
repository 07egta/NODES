//! Progress and cooperative cancellation for long kernel work (reading a large STEP file) run
//! off the window thread. The caller installs a [`Watch`] around the work with [`watching`];
//! the work reports how far it is and stops at its next check once the watch says so. Work
//! that nobody watches runs as before.

use std::cell::RefCell;
use std::sync::Arc;

/// Someone waiting for long work: told how far it is, and able to stop it.
pub trait Watch: Send + Sync {
    /// Stop at the next check.
    fn cancelled(&self) -> bool;
    /// `done` of `total` units of the current step (`stage`, such as "reading" or "converting").
    fn progress(&self, stage: &'static str, done: usize, total: usize);
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<dyn Watch>>> = const { RefCell::new(None) };
}

/// Run `f` with `watch` seeing the kernel work it does on this thread. Its [`Watch::cancelled`]
/// also stops tessellation and booleans inside the kernel, as [`cancellable`] does.
pub fn watching<R>(watch: Arc<dyn Watch>, f: impl FnOnce() -> R) -> R {
    let check = watch.clone();
    let check = latched(Arc::new(move || check.cancelled()));
    let previous = CURRENT.with(|c| c.replace(Some(watch)));
    struct Restore(Option<Option<Arc<dyn Watch>>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                CURRENT.with(|c| *c.borrow_mut() = previous);
            }
        }
    }
    let _restore = Restore(Some(previous));
    truck_meshalgo::cancel::with(Some(check), f)
}

/// The watch over this thread's work, to hand to the worker threads it starts.
pub fn current() -> Option<Arc<dyn Watch>> {
    CURRENT.with(|c| c.borrow().clone())
}

/// The error long work returns when its watch cancelled it.
pub(crate) fn cancelled_error(what: &str) -> crate::KernelError {
    crate::KernelError::Failed(format!("{what} cancelled"))
}

/// Run `f` with `check` able to stop the long kernel work it does: tessellation (inside a
/// face's triangulation too), booleans (between face pairs and face divisions) and their
/// retries. Once `check` says stop, that work gives up soon with an error, and [`is_cancelled`]
/// says why; nothing it made half-way is kept in a body's caches. `check` is called often (keep
/// it to a load or two), also from worker threads; once it has said stop, the kernel takes it as
/// stopped for the rest of `f`. An outer cancellation still holds inside. Without a check, and
/// while it says go on, the work and its results are the same as before, bit for bit.
pub fn cancellable<R>(check: Arc<dyn Fn() -> bool + Send + Sync>, f: impl FnOnce() -> R) -> R {
    truck_meshalgo::cancel::with(Some(latched(check)), f)
}

/// Whether the work on this thread was asked to stop (by [`cancellable`] or a [`watching`]
/// watch). An error the kernel returns while this is true is a cancellation, not a failure.
pub fn is_cancelled() -> bool {
    truck_meshalgo::cancel::cancelled()
}

/// This thread's cancellation, to carry to work that runs on other threads (a worker pool the
/// caller owns): run each piece of that work with [`Cancel::run`].
#[derive(Clone, Default)]
pub struct Cancel(Option<truck_meshalgo::cancel::Check>);

impl std::fmt::Debug for Cancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Cancel").field(&self.0.is_some()).finish()
    }
}

impl Cancel {
    /// The cancellation over this thread's work (none outside [`cancellable`] and [`watching`]).
    pub fn current() -> Self {
        Cancel(truck_meshalgo::cancel::current())
    }
    /// Run `f` under this cancellation, on whatever thread runs it.
    pub fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        truck_meshalgo::cancel::with(self.0.clone(), f)
    }
}

/// `f`, which must finish whatever the caller's cancellation says: work whose result a cache
/// shared beyond this call keeps.
pub(crate) fn uncancellable<R>(f: impl FnOnce() -> R) -> R {
    truck_meshalgo::cancel::with(None, f)
}

/// `check`, or the cancellation already over this thread's work (an outer [`cancellable`]), kept
/// at stop once it has said stop: the kernel looks again after work it cut short and must see
/// the same answer.
fn latched(check: Arc<dyn Fn() -> bool + Send + Sync>) -> truck_meshalgo::cancel::Check {
    use std::sync::atomic::{AtomicBool, Ordering};
    let outer = truck_meshalgo::cancel::current();
    let stopped = AtomicBool::new(false);
    Arc::new(move || {
        if stopped.load(Ordering::Relaxed) {
            return true;
        }
        let stop = check() || truck_meshalgo::cancel::says_stop(&outer);
        if stop {
            stopped.store(true, Ordering::Relaxed);
        }
        stop
    })
}
