//! Trusted-host staging for explicit, compare-and-replace wire batches.
//!
//! This module is not an authorization or transport boundary. The existing
//! host must check its grant, revision and exact destructive approval before
//! publishing a candidate, and record the result in its own audit log.
use super::{PortEditLease, PortSession, Snapshots};
use crate::model::NodeId;
use crate::multi_port::{PortEvaluator, PortProject, PortRef, Wire};
use std::collections::BTreeSet;
use std::sync::{Arc, atomic::AtomicBool};

/// Match the agent's bounded transaction size; this is not a JSON parser.
pub const MAX_WIRE_BATCH_EDITS: usize = 128;

/// Resolved endpoint identities, not socket indices or human-readable labels.
/// Both sides are explicit: None means an absent route, not the primary port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireEdit {
    pub to: NodeId,
    pub input: String,
    pub expected: Option<PortRef>,
    pub next: Option<PortRef>,
}

/// An owned, validated candidate. No live document has been modified.
/// External adapters must bind it to their own authenticated revision and
/// budget; in-process PortSession users should use PreparedWireBatch instead.
pub struct StagedWireBatch {
    document: PortProject,
    encoded: Vec<u8>,
    changes: Vec<WireEdit>,
}

impl StagedWireBatch {
    pub fn changes(&self) -> &[WireEdit] {
        &self.changes
    }

    pub fn requires_approval(&self) -> bool {
        self.changes.iter().any(|edit| edit.expected.is_some())
    }

    pub fn encoded(&self) -> &[u8] {
        &self.encoded
    }

    /// For a trusted adapter that has already checked authorization,
    /// cancellation, revision and the exact approved candidate.
    pub fn into_document(self) -> PortProject {
        self.document
    }
}

/// A session-local, single-consumption preview, invalidated by any later
/// edit, Undo, Redo or reopen. Its lease is not a permission grant.
pub struct PreparedWireBatch {
    lease: PortEditLease,
    staged: StagedWireBatch,
}

impl PreparedWireBatch {
    pub fn changes(&self) -> &[WireEdit] {
        self.staged.changes()
    }

    pub fn requires_approval(&self) -> bool {
        self.staged.requires_approval()
    }
}

/// Minimal counts suitable for the existing host audit event, without
/// document contents or paths. This is a receipt, not a persisted audit log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireBatchCommit {
    pub changed: usize,
    pub destructive: usize,
}

/// Stage the entire batch against a single pre-image, including any graph
/// evaluation failure. Distinct target sockets may be changed in one request.
/// Existing wire positions are retained; new routes append in request order.
/// Validate the final topology, not a succession of temporary cyclic graphs.
pub fn stage_wire_batch(
    project: &PortProject,
    edits: &[WireEdit],
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<StagedWireBatch, String> {
    let cancelled = AtomicBool::new(false);
    let stop = || PortEvaluator::latch_stop(&cancelled, cancel);
    if stop() {
        return Err("wire batch cancelled".into());
    }
    if edits.is_empty() || edits.len() > MAX_WIRE_BATCH_EDITS {
        return Err("invalid wire batch size".into());
    }

    // A public PortProject can be modified by its owner outside PortSession.
    // Reject an invalid pre-image, even if an edit could conceal the defect.
    let valid = project.validate_safe(&[]);
    if stop() {
        return Err("wire batch cancelled".into());
    }
    valid?;

    let mut targets = BTreeSet::new();
    let mut removed = Vec::new();
    let mut candidate = project.clone();
    let mut changes = Vec::new();
    for edit in edits {
        if stop() {
            return Err("wire batch cancelled".into());
        }
        // Every comparison is against the original snapshot. Aliases are
        // deliberately refused here: callers must resolve canonical keys.
        let (key, index) = project.input_wire_slot(edit.to, &edit.input)?;
        if key != edit.input {
            return Err("wire batch requires a canonical input key".into());
        }
        if !targets.insert((edit.to, key.clone())) {
            return Err("duplicate target input in wire batch".into());
        }
        if index.map(|i| project.wires[i].from) != edit.expected {
            return Err("input wire changed before the edit".into());
        }
        if edit.expected == edit.next {
            continue;
        }
        match (index, edit.next) {
            (Some(i), Some(from)) => candidate.wires[i].from = from,
            (Some(i), None) => removed.push(i),
            (None, Some(from)) => candidate.wires.push(Wire {
                from,
                to: edit.to,
                input: key,
            }),
            (None, None) => unreachable!("absent route is an exact no-op"),
        }
        changes.push(edit.clone());
    }
    // All recorded indices refer to the pre-image. Remove from the end to
    // avoid shifting another edit's target or disturbing surviving order.
    removed.sort_unstable();
    for index in removed.into_iter().rev() {
        candidate.wires.remove(index);
    }
    project.reject_new_node_cycle(&candidate)?;

    if stop() {
        return Err("wire batch cancelled".into());
    }
    let encoded = candidate.encode();
    if stop() {
        return Err("wire batch cancelled".into());
    }
    let encoded = encoded?;
    // Use the existing untrusted-graph policy and evaluator. No external
    // execution, policy relaxation, or second evaluation implementation.
    let evaluated = PortEvaluator::default().evaluate_safe(&candidate, &[], &stop);
    if stop() {
        return Err("wire batch cancelled".into());
    }
    let evaluated = evaluated?;
    if evaluated.cancelled {
        return Err("wire batch cancelled".into());
    }
    for (endpoint, value) in evaluated.outputs {
        if value.is_err() {
            return Err(format!(
                "candidate evaluation failed at node {} port {}",
                endpoint.node, endpoint.port
            ));
        }
    }

    Ok(StagedWireBatch {
        document: candidate,
        encoded,
        changes,
    })
}

impl PortSession {
    /// Prepare under the host's read/edit grant. An immutable preview can be
    /// reviewed without consuming history, changing revision or dirtying a file.
    pub fn prepare_wire_batch(
        &self,
        lease: &PortEditLease,
        edits: &[WireEdit],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<PreparedWireBatch, String> {
        if !self.lease_is_current(lease) {
            return Err("stale edit session".into());
        }
        let staged = stage_wire_batch(self.document(), edits, cancel)?;
        Ok(PreparedWireBatch {
            lease: lease.clone(),
            staged,
        })
    }

    /// Host-only publication. The host must recheck its grant and exact
    /// approval for this consumed preview under the same exclusive document
    /// owner, and audit both failures and successful receipts.
    ///
    /// Cancellation is cooperative: once this final check passes, publication
    /// is the linearization point. Do not report a later cancellation as rollback.
    pub fn commit_wire_batch(
        &mut self,
        prepared: PreparedWireBatch,
        cancel: &dyn Fn() -> bool,
    ) -> Result<WireBatchCommit, String> {
        if !self.lease_is_current(&prepared.lease) {
            return Err("stale edit session".into());
        }
        let StagedWireBatch {
            document,
            encoded,
            changes,
        } = prepared.staged;
        let receipt = WireBatchCommit {
            changed: changes.len(),
            destructive: changes.iter().filter(|e| e.expected.is_some()).count(),
        };
        if cancel() {
            return Err("wire batch cancelled".into());
        }
        if receipt.changed != 0 {
            // Same history/epoch contract as a successful single-wire edit.
            // Existing encode limit is below the history byte budget.
            self.undo
                .push(std::mem::replace(&mut self.encoded, encoded));
            self.redo = Snapshots::default();
            self.document = document;
            self.epoch = Arc::new(super::Epoch);
        }
        Ok(receipt)
    }
}
