//! Presentation-only toast lifecycle. The existing NodesApp::notify(message, error)
//! API remains the entry point; this module does not classify errors or log them.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MAX_PENDING: usize = 16;

#[derive(Clone, Debug)]
pub(super) struct Toast {
    pub message: String,
    pub error: bool,
    started: Instant,
}

impl Toast {
    pub fn remaining(&self, now: Instant) -> Duration {
        // Same deadline as the app's wake scheduling (see toast_wake_delay).
        super::toast_wake_delay(self.error, now.saturating_duration_since(self.started))
            .unwrap_or(Duration::ZERO)
    }
}

#[derive(Default)]
pub(super) struct ToastQueue {
    active: Option<Toast>,
    pending: VecDeque<Toast>,
}

impl ToastQueue {
    /// Repeated text at the same severity does not restart the timer or grow the queue.
    /// Errors interrupt success messages. A bounded queue prevents unlimited growth.
    pub fn notify(&mut self, message: impl Into<String>, error: bool, now: Instant) {
        self.tick(now);
        let message = message.into();
        if message.is_empty() {
            return;
        }
        if self
            .active
            .as_ref()
            .is_some_and(|t| t.message == message && t.error == error)
            || self
                .pending
                .iter()
                .any(|t| t.message == message && t.error == error)
        {
            return;
        }
        let toast = Toast {
            message,
            error,
            started: now,
        };
        if self.active.is_none() {
            self.active = Some(toast);
        } else if error && self.active.as_ref().is_some_and(|t| !t.error) {
            // Preserve interrupted success, including queue capacity.
            self.ensure_room();
            if let Some(previous) = self.active.take() {
                self.pending.push_front(previous);
            }
            self.active = Some(toast);
        } else {
            self.ensure_room();
            self.pending.push_back(toast);
        }
    }

    /// A newer direct user action supersedes an older success message so its
    /// own feedback is shown immediately. Errors keep their preemption rules,
    /// and an identical active message does not restart its timer.
    pub fn notify_latest_success(&mut self, message: impl Into<String>, now: Instant) {
        self.tick(now);
        if !self.active.as_ref().is_some_and(|t| !t.error) {
            self.notify(message, false, now);
            return;
        }
        let message = message.into();
        if message.is_empty()
            || self
                .active
                .as_ref()
                .is_some_and(|t| !t.error && t.message == message)
        {
            return;
        }
        self.pending.retain(|t| t.error || t.message != message);
        self.active = Some(Toast {
            message,
            error: false,
            started: now,
        });
    }

    fn ensure_room(&mut self) {
        if self.pending.len() == MAX_PENDING {
            let victim = self.pending.iter().position(|t| !t.error).unwrap_or(0);
            self.pending.remove(victim);
        }
    }

    pub fn active(&self) -> Option<&Toast> {
        self.active.as_ref()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.active.is_none() && self.pending.is_empty()
    }

    /// Only the active toast consumes screen time. Queued toasts start on promotion.
    pub fn tick(&mut self, now: Instant) {
        if self
            .active
            .as_ref()
            .is_some_and(|toast| toast.remaining(now).is_zero())
        {
            self.dismiss(now);
        }
    }

    pub fn dismiss(&mut self, now: Instant) {
        // Errors waiting in line must not be hidden behind a burst of successes.
        let next = self.pending.iter().position(|t| t.error).unwrap_or(0);
        self.active = self.pending.remove(next).map(|mut toast| {
            toast.started = now;
            toast
        });
    }

    /// Cancel a presentation-only progress message without touching other notices.
    pub fn remove_message(&mut self, message: &str, now: Instant) {
        self.pending.retain(|t| t.message != message);
        if self.active.as_ref().is_some_and(|t| t.message == message) {
            self.dismiss(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy)]
    enum Step {
        Notify(&'static str, bool, u64),
        Tick(u64),
        Dismiss(u64),
        Remove(&'static str, u64),
    }

    fn fixture(steps: &[Step], expected: &[(&str, bool)]) {
        let origin = Instant::now();
        let mut queue = ToastQueue::default();
        for step in steps {
            match *step {
                Step::Notify(text, error, t) => {
                    queue.notify(text, error, origin + Duration::from_secs(t));
                }
                Step::Tick(t) => queue.tick(origin + Duration::from_secs(t)),
                Step::Dismiss(t) => queue.dismiss(origin + Duration::from_secs(t)),
                Step::Remove(text, t) => {
                    queue.remove_message(text, origin + Duration::from_secs(t));
                }
            }
        }
        let actual = queue
            .active()
            .into_iter()
            .chain(queue.pending.iter())
            .map(|t| (t.message.as_str(), t.error))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
    }

    #[test]
    fn deduplication_preserves_original_timeout() {
        fixture(
            &[
                Step::Notify("同じ通知", false, 0),
                Step::Notify("同じ通知", false, 3),
                Step::Tick(4),
            ],
            &[],
        );
        fixture(
            &[
                Step::Notify("a", false, 0),
                Step::Notify("b", false, 1),
                Step::Notify("b", false, 2),
            ],
            &[("a", false), ("b", false)],
        );
    }

    #[test]
    fn severity_preempts_success_without_dropping_it() {
        fixture(
            &[
                Step::Notify("saved", false, 0),
                Step::Notify("failed", true, 1),
                Step::Notify("other", false, 2),
            ],
            &[("failed", true), ("saved", false), ("other", false)],
        );
        fixture(
            &[
                Step::Notify("same", false, 0),
                Step::Notify("same", true, 1),
            ],
            &[("same", true), ("same", false)],
        );
    }

    #[test]
    fn latest_success_replaces_active_success_and_keeps_error_priority() {
        let origin = Instant::now();
        let mut queue = ToastQueue::default();
        queue.notify("copy", false, origin);
        queue.notify_latest_success("paste", origin + Duration::from_millis(1));
        let active = queue.active().unwrap();
        assert_eq!(active.message, "paste");
        assert!(!active.error);
        let started = active.started;
        queue.notify_latest_success("paste", origin + Duration::from_millis(2));
        assert_eq!(queue.active().unwrap().started, started);
        queue.notify("failed", true, origin + Duration::from_millis(3));
        queue.notify_latest_success("done", origin + Duration::from_millis(4));
        assert_eq!(queue.active().unwrap().message, "failed");
        assert!(queue.active().unwrap().error);
        assert_eq!(
            queue
                .pending
                .iter()
                .map(|t| (t.message.as_str(), t.error))
                .collect::<Vec<_>>(),
            vec![("paste", false), ("done", false)]
        );
    }

    #[test]
    fn duration_and_manual_dismissal_and_queued_expiry() {
        fixture(
            &[
                Step::Notify("error", true, 0),
                Step::Tick(8),
                Step::Notify("next", false, 8),
                Step::Tick(9),
                Step::Tick(12),
            ],
            &[("next", false)],
        );
        fixture(
            &[
                Step::Notify("one", false, 0),
                Step::Notify("two", false, 1),
                Step::Dismiss(2),
                Step::Tick(5),
            ],
            &[("two", false)],
        );
    }

    #[test]
    fn continuous_burst_and_progress_removal() {
        fixture(
            &[
                Step::Notify("exporting", false, 0),
                Step::Notify("warning", true, 1),
                Step::Notify("done", false, 2),
                Step::Remove("exporting", 3),
                Step::Dismiss(4),
            ],
            &[("done", false)],
        );
        let mut queue = ToastQueue::default();
        let now = Instant::now();
        for n in 0..100 {
            queue.notify(format!("message-{n}"), false, now);
        }
        assert_eq!(queue.pending.len(), MAX_PENDING);
        assert_eq!(queue.active().unwrap().message, "message-0");
        assert!(!queue.is_empty());
    }

    #[test]
    fn error_burst_remains_bounded() {
        let mut queue = ToastQueue::default();
        let now = Instant::now();
        for n in 0..100 {
            queue.notify(format!("success-{n}"), false, now);
            queue.notify(format!("error-{n}"), true, now);
        }
        assert!(queue.pending.len() <= MAX_PENDING);
        assert!(queue.active().unwrap().error);
    }
}
