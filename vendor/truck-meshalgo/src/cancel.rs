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
