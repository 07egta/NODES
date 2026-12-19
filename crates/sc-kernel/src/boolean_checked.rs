//! Conservative opt-in Boolean acceptance. Uses the existing native kernel; no mesh Boolean.
//! A success passed necessary topology and sampled geometry checks, not a proof of exactness.
use crate::{Body, BoolOp, BooleanDiagnostics, BooleanStrategy, KernelError, boolean, capture_boolean_diagnostics, guard};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BooleanStatus {
    Success,
    Approximate,
    InvalidInput,
    AmbiguousIntersection,
    UnresolvedTopology,
    NumericalFailure,
    Cancelled,
}

/// Only Success or Approximate carries a body; empty candidates remain explicitly ambiguous.
#[derive(Debug)]
pub struct CheckedBoolean {
    pub status: BooleanStatus,
    pub body: Option<Body>,
    pub diagnostics: BooleanDiagnostics,
    pub detail: String,
}

/// Necessary topology check, independent of tessellation. Not a geometry certificate.
/// Mesh bodies and empty bodies are not native closed B-reps. Call under `guard`.
pub fn has_closed_native_shells(body: &Body) -> bool {
    !body.is_mesh()
        && !body.solid.boundaries().is_empty()
        && body.solid.boundaries().iter().all(|shell| shell.shell_condition() == truck_modeling::ShellCondition::Closed)
}

fn result(status: BooleanStatus, body: Option<Body>, diagnostics: BooleanDiagnostics, detail: impl Into<String>) -> CheckedBoolean {
    CheckedBoolean { status, body, diagnostics, detail: detail.into() }
}

/// Cancellation is checked at stage boundaries; it does not preempt a running native Boolean.
/// No silently accepted unverified shortcut or missing candidate. The legacy Boolean API is
/// retained for existing callers, which may have their own specialized empty-result handling.
pub fn boolean_checked(a: &Body, b: &Body, op: BoolOp, stop: &dyn Fn() -> bool) -> CheckedBoolean {
    checked_impl(a, b, op, stop, false)
}

/// Refuse candidates that depend on geometric perturbation or an unverified shortcut.
/// Success means necessary native topology and sampled rejection checks passed, NOT a
/// certificate of the exact set operation. Empty candidates remain ambiguous. This
/// entry point never returns an Approximate body and never computes a mesh Boolean.
pub fn boolean_strict(a: &Body, b: &Body, op: BoolOp, stop: &dyn Fn() -> bool) -> CheckedBoolean {
    checked_impl(a, b, op, stop, true)
}

fn strict_retry_allowed(strategy: BooleanStrategy) -> bool {
    // Temporary face offsets / bore growth are not certificates that the original
    // surface intersection and topology were recovered. Do not assume they are exact.
    matches!(
        strategy,
        BooleanStrategy::RefinedTolerance
            | BooleanStrategy::ShiftedOperands
            | BooleanStrategy::PlanarFallback
            | BooleanStrategy::ToolReseam
            | BooleanStrategy::Piecewise
    )
}

/// Whether a diagnostic report is incomplete or includes a recovery that the
/// strict path cannot certify. An unmarked report is not a proof of exactness.
pub fn recovery_not_certified(diagnostics: &BooleanDiagnostics) -> bool {
    diagnostics.truncated || diagnostics.events.iter().any(|e| !strict_retry_allowed(e.strategy))
}

fn checked_impl(a: &Body, b: &Body, op: BoolOp, stop: &dyn Fn() -> bool, strict: bool) -> CheckedBoolean {
    use BooleanStatus::*;
    let empty = BooleanDiagnostics::default();
    if stop() {
        return result(Cancelled, None, empty, "cancelled before input validation");
    }
    match guard("Boolean input topology", || Ok(has_closed_native_shells(a) && has_closed_native_shells(b))) {
        Ok(true) => {}
        Ok(false) => return result(InvalidInput, None, empty, "input: expected nonempty closed native B-rep shells"),
        Err(e) => return result(NumericalFailure, None, empty, format!("input validation: {e}")),
    }
    if stop() {
        return result(Cancelled, None, empty, "cancelled before native Boolean");
    }
    let (candidate, diagnostics) = capture_boolean_diagnostics(|| guard("checked Boolean", || boolean(a, b, op)));
    if stop() {
        return result(Cancelled, None, diagnostics, "cancelled after native Boolean");
    }
    if diagnostics.truncated || diagnostics.unverified().is_some() {
        return result(AmbiguousIntersection, None, diagnostics, "classification: incomplete retry report or unverified shortcut");
    }
    if strict && recovery_not_certified(&diagnostics) {
        return result(AmbiguousIntersection, None, diagnostics, "strict Boolean: retry changed the geometry or its recovery is not certified");
    }
    let body = match candidate {
        Ok(Some(body)) => body,
        Ok(None) if op == BoolOp::Union => return result(UnresolvedTopology, None, diagnostics, "reconstruction: unexpected empty union"),
        Ok(None) => {
            return result(
                AmbiguousIntersection,
                None,
                diagnostics,
                "classification: empty candidate; absence of shared material not independently proved",
            );
        }
        Err(e) => {
            let status = if matches!(&e, KernelError::Invalid(_)) { InvalidInput } else { NumericalFailure };
            return result(status, None, diagnostics, format!("native Boolean: {e}"));
        }
    };
    match guard("Boolean result topology", || Ok(has_closed_native_shells(&body))) {
        Ok(true) => {}
        Ok(false) => return result(UnresolvedTopology, None, diagnostics, "reconstruction: not a closed native B-rep"),
        Err(e) => return result(NumericalFailure, None, diagnostics, format!("topology validation: {e}")),
    }
    if stop() {
        return result(Cancelled, None, diagnostics, "cancelled before candidate validation");
    }
    let validation = guard("Boolean candidate validation", || {
        if strict { crate::boolean_guard::check_strict(a, b, op, &body) } else { crate::boolean_guard::check_retry(a, b, op, Some(&body)) }
    });
    if stop() {
        return result(Cancelled, None, diagnostics, "cancelled after candidate validation");
    }
    if let Err(e) = validation {
        return result(NumericalFailure, None, diagnostics, format!("candidate validation: {e}"));
    }
    // The checked and strict APIs must agree on what needs an approximation warning.
    // A temporary face shift or bore modification may not have been completely undone.
    let altered = recovery_not_certified(&diagnostics);
    if altered {
        result(Approximate, Some(body), diagnostics, "validated candidate used a retry whose geometry recovery is not certified; not an exact result")
    } else {
        result(Success, Some(body), diagnostics, "native shell and sampled checks passed; not a certified Boolean")
    }
}

#[cfg(test)]
mod omega06_tests {
    use super::*;

    #[test]
    fn strict_retries_are_fail_closed() {
        use BooleanStrategy::*;
        for strategy in [ToolNudge, UnverifiedShortcut, CoplanarSeparation, CommonBore, GrownBoss] {
            assert!(!strict_retry_allowed(strategy), "{strategy:?}");
        }
        for strategy in [RefinedTolerance, ShiftedOperands, PlanarFallback, ToolReseam, Piecewise] {
            assert!(strict_retry_allowed(strategy), "{strategy:?}");
        }
    }
}
