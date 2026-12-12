//! Host-side authority for AI edits of one explicitly selected document.
//! This is not a transport or filesystem API. Only trusted host code may
//! create grants, approve destructive plans, or drive native document history.

use crate::graph_api::{self, Edit};
use crate::model::{Node, NodeId, NodeKind};
use crate::persistence::{History, MAX_PROJECT_BYTES, Project};
use crate::project_diff::{self, Report};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_AI_NODES: usize = 512;
pub const MAX_AI_EDITS: usize = 256;
pub const MAX_AI_REQUEST_BYTES: usize = 256 * 1024;
pub const MAX_AUDIT_EVENTS: usize = 1024;
/// Bound detached candidates even when a host retains stale previews.
pub const MAX_PENDING_PREVIEWS: usize = 8;

/// Granted by trusted host UI/configuration, never deserialized from a client.
/// Preview and commit require both read and edit; export requires read and export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    pub read: bool,
    pub edit: bool,
    pub export: bool,
}

/// Opaque, process-local grant. Do not expose grant creation to the AI.
pub struct Grant {
    epoch: Arc<()>,
    id: u64,
    permissions: Permissions,
    revoked: AtomicBool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    Forbidden,
    WrongSession,
    WrongGrant,
    StaleRevision,
    RevisionExhausted,
    Limit,
    InvalidProject,
    UnsafeProject,
    InvalidRequest,
    InvalidEdit,
    EvaluationFailed,
    Cancelled,
    ApprovalRequired,
    WrongApproval,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Grant,
    Revoke,
    Inspect,
    Preview,
    Approve,
    Commit,
    Discard,
    Export,
    HostEdit,
    Undo,
    Redo,
}

/// Deliberately excludes prompts, parameter values, filenames, tokens and errors
/// supplied by scripts or external providers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AuditEvent {
    pub sequence: u64,
    pub revision: u64,
    pub grant_id: Option<u64>,
    pub action: Action,
    pub operations: Option<usize>,
    pub error: Option<Error>,
}

/// Metadata only: no node scripts, notes, baked payloads or cluster definitions.
#[derive(Debug, Serialize)]
pub struct NodeSummary {
    pub id: NodeId,
    pub kind: NodeKind,
    pub position: [f32; 2],
    pub params: BTreeMap<String, f64>,
    pub inputs: BTreeMap<String, NodeId>,
    pub fixed: bool,
    pub disabled: bool,
}

impl From<&Node> for NodeSummary {
    fn from(node: &Node) -> Self {
        Self {
            id: node.id,
            kind: node.kind,
            position: node.position,
            params: node.params.clone(),
            inputs: node.inputs.clone(),
            fixed: node.baked.is_some(),
            disabled: node.off,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ReadView {
    pub revision: u64,
    pub nodes: Vec<NodeSummary>,
}

/// Group membership and ordering for reviewing cascading node removal.
#[derive(Debug, Serialize)]
pub struct GroupMembership {
    pub index: usize,
    pub members: Vec<NodeId>,
}

/// Exact before/after group membership, including groups that disappear.
/// Names are deliberately excluded; the host can resolve them by index.
#[derive(Debug, Serialize)]
pub struct GroupReview {
    pub before: Vec<GroupMembership>,
    pub after: Vec<GroupMembership>,
}

fn group_memberships(project: &Project) -> Vec<GroupMembership> {
    project
        .graph
        .groups
        .iter()
        .enumerate()
        .map(|(index, group)| GroupMembership {
            index,
            members: group.nodes.clone(),
        })
        .collect()
}

/// Immutable reviewed plan. The candidate cannot be modified or submitted by
/// the client independently of this token. Consumed by commit or discard.
pub struct Prepared {
    epoch: Arc<()>,
    token: Arc<()>,
    _slot: Arc<()>,
    grant_id: u64,
    revision: u64,
    candidate: Project,
    report: Report,
    aliases: BTreeMap<String, NodeId>,
    added_nodes: Vec<NodeSummary>,
    removed_nodes: Vec<NodeSummary>,
    group_review: Option<GroupReview>,
    destructive: bool,
    changed: bool,
    operations: usize,
}

// Keep the full candidate, request aliases and diff values out of Debug logs.
impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prepared")
            .field("revision", &self.revision)
            .field("operations", &self.operations)
            .field("destructive", &self.destructive)
            .field("changed", &self.changed)
            .finish_non_exhaustive()
    }
}

impl Prepared {
    /// The native diff records only the kind for newly added/deleted nodes.
    /// These summaries expose their exact parameters and connections for review.
    pub fn added_nodes(&self) -> &[NodeSummary] {
        &self.added_nodes
    }

    pub fn removed_nodes(&self) -> &[NodeSummary] {
        &self.removed_nodes
    }

    /// Native project_diff reports group changes without membership details.
    pub fn group_review(&self) -> Option<&GroupReview> {
        self.group_review.as_ref()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn report(&self) -> &Report {
        &self.report
    }

    pub fn aliases(&self) -> &BTreeMap<String, NodeId> {
        &self.aliases
    }

    pub fn requires_approval(&self) -> bool {
        self.destructive
    }
}

/// An approval is created only by the trusted host for one exact preview.
/// It is consumed with the preview and cannot approve any other plan.
pub struct Approval {
    token: Arc<()>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub revision: u64,
    pub changed: bool,
}

/// Owns the selected document and its existing native History. Exclusive
/// mutable access is the publication lock; the host must serialize all document
/// changes through this owner. Switching documents requires a new Session.
pub struct Session {
    project: Project,
    history: History,
    epoch: Arc<()>,
    preview_slots: Arc<()>,
    revision: u64,
    next_grant: u64,
    audit_sequence: u64,
    audit: VecDeque<AuditEvent>,
}

fn snapshot(project: &Project) -> Result<Vec<u8>, Error> {
    let bytes = serde_json::to_vec(project).map_err(|_| Error::InvalidProject)?;
    if bytes.len() > MAX_PROJECT_BYTES {
        return Err(Error::Limit);
    }
    Ok(bytes)
}

fn validate_ai_project(project: &Project) -> Result<(), Error> {
    if project.graph.nodes.len() > MAX_AI_NODES {
        return Err(Error::Limit);
    }
    // Baked inputs have hidden restoration edges not covered by the current
    // graph API diff. Fail closed rather than silently altering fixed geometry.
    if project.graph.nodes.iter().any(|node| node.baked.is_some()) {
        return Err(Error::UnsafeProject);
    }
    project.validate().map_err(|_| Error::InvalidProject)?;
    graph_api::validate_safe(&project.graph).map_err(|_| Error::UnsafeProject)
}

fn check_cancel(cancel: &dyn Fn() -> bool) -> Result<(), Error> {
    if cancel() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

impl Session {
    /// Trusted host selects the document and transfers its existing history.
    /// No ambient current document, file path or settings access is used.
    pub fn new(project: Project, history: History) -> Result<Self, Error> {
        project.validate().map_err(|_| Error::InvalidProject)?;
        snapshot(&project)?;
        Ok(Self {
            project,
            history,
            epoch: Arc::new(()),
            preview_slots: Arc::new(()),
            revision: 0,
            next_grant: 0,
            audit_sequence: 0,
            audit: VecDeque::new(),
        })
    }

    /// Host only. Explicitly scoped to this document instance.
    pub fn grant(&mut self, permissions: Permissions) -> Result<Grant, Error> {
        let result = self
            .next_grant
            .checked_add(1)
            .ok_or(Error::RevisionExhausted);
        self.record(None, Action::Grant, None, &result);
        let id = result?;
        self.next_grant = id;
        // Associate the grant-creation event with the new grant.
        if let Some(event) = self.audit.back_mut() {
            event.grant_id = Some(id);
        }
        Ok(Grant {
            epoch: Arc::clone(&self.epoch),
            id,
            permissions,
            revoked: AtomicBool::new(false),
        })
    }

    /// Host only. Revoke one client without affecting other grants.
    /// A revoked grant cannot be renewed or used to publish a prepared plan.
    pub fn revoke(&mut self, grant: &Grant) -> Result<(), Error> {
        let actor = self.actor(grant);
        let result = actor.ok_or(Error::WrongSession).map(|_| {
            grant.revoked.store(true, Ordering::Release);
        });
        self.record(actor, Action::Revoke, None, &result);
        result
    }

    /// Host only. Revokes all outstanding grants and previews, including those
    /// with the same document revision. New grants require explicit host action.
    pub fn revoke_all(&mut self) {
        self.epoch = Arc::new(());
        self.record(None, Action::Revoke, None, &Ok::<(), Error>(()));
    }

    /// Host only; transport code must use inspect instead.
    pub fn host_project(&self) -> &Project {
        &self.project
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Host only. Oldest events are dropped at the documented retention limit.
    pub fn audit(&self) -> &VecDeque<AuditEvent> {
        &self.audit
    }

    /// Host only. No history reconstruction or duplicate history stack.
    pub fn into_parts(self) -> (Project, History) {
        (self.project, self.history)
    }

    fn actor(&self, grant: &Grant) -> Option<u64> {
        Arc::ptr_eq(&self.epoch, &grant.epoch).then_some(grant.id)
    }

    fn record<T>(
        &mut self,
        grant_id: Option<u64>,
        action: Action,
        operations: Option<usize>,
        result: &Result<T, Error>,
    ) {
        self.audit_sequence = self.audit_sequence.saturating_add(1);
        if self.audit.len() == MAX_AUDIT_EVENTS {
            self.audit.pop_front();
        }
        self.audit.push_back(AuditEvent {
            sequence: self.audit_sequence,
            revision: self.revision,
            grant_id,
            action,
            operations,
            error: result.as_ref().err().copied(),
        });
    }

    fn authorize(&self, grant: &Grant, edit: bool, export: bool) -> Result<(), Error> {
        if self.actor(grant).is_none() {
            return Err(Error::WrongSession);
        }
        if grant.revoked.load(Ordering::Acquire) {
            return Err(Error::Forbidden);
        }
        let rights = grant.permissions;
        if !rights.read || (edit && !rights.edit) || (export && !rights.export) {
            return Err(Error::Forbidden);
        }
        Ok(())
    }

    fn expect_revision(&self, revision: u64) -> Result<(), Error> {
        if self.revision != revision {
            return Err(Error::StaleRevision);
        }
        Ok(())
    }

    fn next_revision(&self) -> Result<u64, Error> {
        self.revision.checked_add(1).ok_or(Error::RevisionExhausted)
    }

    pub fn inspect(&mut self, grant: &Grant) -> Result<ReadView, Error> {
        let actor = self.actor(grant);
        let result = self.authorize(grant, false, false).and_then(|()| {
            if self.project.graph.nodes.len() > MAX_AI_NODES {
                return Err(Error::Limit);
            }
            Ok(ReadView {
                revision: self.revision,
                nodes: self
                    .project
                    .graph
                    .nodes
                    .iter()
                    .map(NodeSummary::from)
                    .collect(),
            })
        });
        self.record(actor, Action::Inspect, None, &result);
        result
    }

    /// Validates and evaluates a detached candidate before showing any preview.
    /// The host can pass the original JSON already checked by the planning
    /// layer. Graph API is the authoritative operation/port/type validator.
    pub fn preview(
        &mut self,
        grant: &Grant,
        revision: u64,
        bytes: &[u8],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<Prepared, Error> {
        let actor = self.actor(grant);
        let result = self.prepare_inner(grant, revision, bytes, cancel);
        let operations = result.as_ref().ok().map(|plan| plan.operations);
        self.record(actor, Action::Preview, operations, &result);
        result
    }

    fn prepare_inner(
        &self,
        grant: &Grant,
        revision: u64,
        bytes: &[u8],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<Prepared, Error> {
        self.authorize(grant, true, false)?;
        self.expect_revision(revision)?;
        // One strong reference belongs to this Session. Every live Prepared
        // holds exactly one additional reference; consuming or dropping it
        // releases the slot, even after cancellation or revocation.
        if bytes.len() > MAX_AI_REQUEST_BYTES
            || Arc::strong_count(&self.preview_slots) > MAX_PENDING_PREVIEWS
        {
            return Err(Error::Limit);
        }

        // Latch even transient cancellation across phases and evaluator calls.
        let stopped = AtomicBool::new(false);
        let stop = || {
            if !stopped.load(Ordering::Relaxed) && cancel() {
                stopped.store(true, Ordering::Relaxed);
            }
            stopped.load(Ordering::Relaxed)
        };
        check_cancel(&stop)?;
        validate_ai_project(&self.project)?;
        let request = graph_api::parse_request(bytes).map_err(|_| Error::InvalidRequest)?;
        if request.edits.len() > MAX_AI_EDITS {
            return Err(Error::Limit);
        }
        let mut candidate = self.project.clone();
        // Bound possible intermediate allocations even if the request removes
        // nodes again later. Graph API still enforces its native bounds.
        let additions = request
            .edits
            .iter()
            .filter(|edit| matches!(edit, Edit::Add { .. }))
            .count();
        if candidate.graph.nodes.len().saturating_add(additions) > MAX_AI_NODES {
            return Err(Error::Limit);
        }
        let aliases = graph_api::apply(&mut candidate.graph, &request)
            .map_err(|_| Error::InvalidEdit)?
            .into_iter()
            .filter(|(alias, _)| !alias.bytes().all(|byte| byte.is_ascii_digit()))
            .collect();
        check_cancel(&stop)?;
        validate_ai_project(&candidate)?;
        let changed = snapshot(&self.project)? != snapshot(&candidate)?;

        // The existing native History coalesces equal snapshots. Reject
        // coordinate-only signed-zero changes, which PartialEq cannot detect,
        // rather than promising bit-exact undo for an unsupported gesture.
        for before in &self.project.graph.nodes {
            if let Some(after) = candidate.graph.node(before.id) {
                for (old, new) in before.position.iter().zip(after.position.iter()) {
                    if old == new && old.to_bits() != new.to_bits() {
                        return Err(Error::InvalidEdit);
                    }
                }
            }
        }

        let report = project_diff::compare(&self.project, &candidate, false)
            .map_err(|_| Error::InvalidProject)?;
        let destructive = request
            .edits
            .iter()
            .any(|edit| matches!(edit, Edit::Remove { .. } | Edit::Disconnect { .. }))
            || report
                .changes
                .iter()
                .any(|change| change.field.starts_with("inputs.") && change.before.is_some());
        check_cancel(&stop)?;
        let evaluation = graph_api::evaluate(&candidate.graph, &stop);
        check_cancel(&stop)?;
        let evaluation = evaluation.map_err(|_| Error::EvaluationFailed)?;
        if evaluation.cancelled || stop() {
            return Err(Error::Cancelled);
        }
        // Missing output is also a failure. No partially evaluated candidate is
        // published, even if the failing node has no downstream consumer.
        if candidate
            .graph
            .nodes
            .iter()
            .any(|node| !matches!(evaluation.outputs.get(&node.id), Some(Ok(_))))
        {
            return Err(Error::EvaluationFailed);
        }
        let added_nodes = candidate
            .graph
            .nodes
            .iter()
            .filter(|node| self.project.graph.node(node.id).is_none())
            .map(NodeSummary::from)
            .collect();
        let removed_nodes = self
            .project
            .graph
            .nodes
            .iter()
            .filter(|node| candidate.graph.node(node.id).is_none())
            .map(NodeSummary::from)
            .collect();
        let group_review =
            (self.project.graph.groups != candidate.graph.groups).then(|| GroupReview {
                before: group_memberships(&self.project),
                after: group_memberships(&candidate),
            });
        check_cancel(&stop)?;
        Ok(Prepared {
            epoch: Arc::clone(&self.epoch),
            token: Arc::new(()),
            _slot: Arc::clone(&self.preview_slots),
            grant_id: grant.id,
            revision,
            candidate,
            report,
            aliases,
            added_nodes,
            removed_nodes,
            group_review,
            destructive,
            changed,
            operations: request.edits.len(),
        })
    }

    fn check_plan(&self, grant: &Grant, plan: &Prepared) -> Result<(), Error> {
        self.authorize(grant, true, false)?;
        if !Arc::ptr_eq(&self.epoch, &plan.epoch) {
            return Err(Error::WrongSession);
        }
        if grant.id != plan.grant_id {
            return Err(Error::WrongGrant);
        }
        self.expect_revision(plan.revision)
    }

    /// Trusted host only, following actual user approval of this exact diff.
    /// Never expose this function as an AI-callable tool.
    pub fn approve(&mut self, grant: &Grant, plan: &Prepared) -> Result<Approval, Error> {
        let actor = self.actor(grant);
        let result = self.check_plan(grant, plan).map(|()| Approval {
            token: Arc::clone(&plan.token),
        });
        self.record(actor, Action::Approve, Some(plan.operations), &result);
        result
    }

    pub fn discard(&mut self, grant: &Grant, plan: Prepared) -> Result<(), Error> {
        let actor = self.actor(grant);
        let result = self.check_plan(grant, &plan);
        self.record(actor, Action::Discard, Some(plan.operations), &result);
        result
    }

    /// Publish exactly the reviewed candidate, with one existing native undo
    /// checkpoint. No live document or history changes on any returned error.
    pub fn commit(
        &mut self,
        grant: &Grant,
        plan: Prepared,
        approval: Option<Approval>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Commit, Error> {
        let actor = self.actor(grant);
        let operations = plan.operations;
        let result = self.commit_inner(grant, plan, approval, cancel);
        self.record(actor, Action::Commit, Some(operations), &result);
        result
    }

    fn commit_inner(
        &mut self,
        grant: &Grant,
        plan: Prepared,
        approval: Option<Approval>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Commit, Error> {
        self.check_plan(grant, &plan)?;
        if let Some(approval) = approval {
            if !Arc::ptr_eq(&approval.token, &plan.token) {
                return Err(Error::WrongApproval);
            }
        } else if plan.destructive {
            return Err(Error::ApprovalRequired);
        }
        if !plan.changed {
            check_cancel(cancel)?;
            return Ok(Commit {
                revision: self.revision,
                changed: false,
            });
        }
        let next = self.next_revision()?;
        // Final cancellation observation is the linearization boundary.
        // Later cancellation cannot undo an already accepted atomic commit.
        check_cancel(cancel)?;
        let before = std::mem::replace(&mut self.project, plan.candidate);
        self.history.checkpoint_owned(before);
        self.revision = next;
        Ok(Commit {
            revision: next,
            changed: true,
        })
    }

    /// Authorization for a host-selected export destination or in-memory
    /// encoder. No file path is accepted and no file is opened by this API.
    /// The host must separately approve the destination and perform the export.
    pub fn export_snapshot(&mut self, grant: &Grant, revision: u64) -> Result<&Project, Error> {
        let actor = self.actor(grant);
        let result = self
            .authorize(grant, false, true)
            .and_then(|()| self.expect_revision(revision))
            .and_then(|()| validate_ai_project(&self.project));
        self.record(actor, Action::Export, None, &result);
        result?;
        Ok(&self.project)
    }

    /// Trusted host only: apply an already validated UI edit of this same
    /// document. Every actual host edit invalidates earlier AI previews.
    pub fn host_edit(&mut self, candidate: Project) -> Result<bool, Error> {
        let result = self.host_edit_inner(candidate);
        self.record(None, Action::HostEdit, None, &result);
        result
    }

    fn host_edit_inner(&mut self, candidate: Project) -> Result<bool, Error> {
        candidate.validate().map_err(|_| Error::InvalidProject)?;
        if snapshot(&self.project)? == snapshot(&candidate)? {
            return Ok(false);
        }
        let next = self.next_revision()?;
        let before = std::mem::replace(&mut self.project, candidate);
        self.history.checkpoint_owned(before);
        self.revision = next;
        Ok(true)
    }

    /// Trusted host only. Never let an AI implicitly undo unrelated user work.
    pub fn host_undo(&mut self) -> Result<bool, Error> {
        let result = self.travel_history(false);
        self.record(None, Action::Undo, None, &result);
        result
    }

    pub fn host_redo(&mut self) -> Result<bool, Error> {
        let result = self.travel_history(true);
        self.record(None, Action::Redo, None, &result);
        result
    }

    fn travel_history(&mut self, redo: bool) -> Result<bool, Error> {
        let available = if redo {
            self.history.can_redo()
        } else {
            self.history.can_undo()
        };
        if !available {
            return Ok(false);
        }
        let next = self.next_revision()?;
        let changed = if redo {
            self.history.redo(&mut self.project)
        } else {
            self.history.undo(&mut self.project)
        };
        if changed {
            self.revision = next;
        }
        Ok(changed)
    }
}
