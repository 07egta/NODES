//! Presentation-only interaction quality. No geometry, selection or save state.
use std::time::Duration;

const TARGET: Duration = Duration::from_micros(16_667);
const RECOVERY_SECONDS: f64 = 0.15;

#[derive(Default)]
pub(super) struct FrameBudget {
    over_budget: bool,
    reduced: bool,
    last_active: Option<f64>,
}

impl FrameBudget {
    pub(super) fn reduced(&self) -> bool {
        self.reduced
    }

    /// Track only fresh full-quality projection/upload work, never cache hits or
    /// cheap-mode samples. A cheap sample must not cause oscillation mid-drag.
    /// Returns true only when a full sample newly crosses the target.
    pub(super) fn observe_full(&mut self, cost: Duration) -> bool {
        if self.reduced {
            return false;
        }
        let previous = self.over_budget;
        self.over_budget = cost > TARGET;
        self.over_budget && !previous
    }

    /// Returns whether the presentation cache needs rebuilding. egui time is
    /// supplied by the caller so debounce boundaries can be tested exactly.
    pub(super) fn update(&mut self, now: f64, active: bool) -> bool {
        let previous = self.reduced;
        if !now.is_finite() || self.last_active.is_some_and(|last| now < last) {
            self.last_active = None;
            self.reduced = false;
        } else if active {
            self.last_active = Some(now);
            self.reduced |= self.over_budget;
        } else if self
            .last_active
            .is_none_or(|last| now - last >= RECOVERY_SECONDS)
        {
            self.reduced = false;
            self.last_active = None;
        }
        previous != self.reduced
    }

    /// Schedule exactly the pending idle recovery; active gestures and pending
    /// evaluations already have their own repaint producers.
    pub(super) fn recovery_delay(&self, now: f64, active: bool) -> Option<Duration> {
        if !self.reduced || active || !now.is_finite() {
            return None;
        }
        let remaining = RECOVERY_SECONDS - (now - self.last_active?);
        if remaining > 0.0 && remaining <= RECOVERY_SECONDS {
            Some(Duration::from_secs_f64(remaining.max(0.001)))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_reduces_only_during_activity_and_recovers_after_idle() {
        let mut budget = FrameBudget::default();
        assert!(!budget.update(0.0, true));
        assert!(budget.observe_full(Duration::from_millis(30)));
        assert!(budget.update(0.01, true));
        assert!(budget.reduced());
        assert!(!budget.observe_full(Duration::from_millis(1)));
        assert!(!budget.update(0.1, true));
        assert!(budget.recovery_delay(0.1, true).is_none());
        assert!(!budget.update(0.2, false));
        assert!(budget.recovery_delay(0.2, false).is_some());
        assert!(budget.update(0.26, false));
        assert!(!budget.reduced());
        assert!(!budget.observe_full(Duration::from_millis(1)));
        assert!(!budget.update(0.27, true));
    }

    #[test]
    fn bad_or_reversed_clock_restores_full_quality() {
        let mut budget = FrameBudget::default();
        budget.observe_full(Duration::from_millis(30));
        assert!(budget.update(5.0, true));
        assert!(budget.update(4.0, false));
        assert!(budget.update(6.0, true));
        assert!(budget.update(f64::NAN, true));
        assert!(!budget.reduced());
        assert!(budget.recovery_delay(f64::NAN, false).is_none());
    }
}
