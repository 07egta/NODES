# AI editing authority and atomic history (#1036)

## Integration contract

This library is the host-side permission boundary, not MCP transport. The trusted
host selects one native Project and transfers its existing persistence::History
to ai_session::Session. It creates explicit in-memory grants. The default
Permissions value denies everything. A new document/window requires a new
Session, even if its content is identical. Do not reuse a Session for a different
document. Keep grants and preview/approval objects host-side; never accept them
as deserialized client input or expose host-only methods as MCP tools.

| Operation | Required grant | Additional checks |
|---|---|---|
| inspect | read | current session |
| preview / commit / discard | read + edit | exact session, grant, revision |
| destructive commit | read + edit | host approval of this exact immutable preview |
| export_snapshot | read + export | exact revision, safe project, separate host destination approval |

A trusted host can grant ordinary graph edits for the selected session without
asking for every numeric change. Removing a node, disconnecting an input, or
replacing an existing connection always requires explicit approval of the
preview; the preview includes native project_diff and conservative downstream
impact. The host must display the relevant diff and cascading effects before
calling approve. Approval is bound to the private preview identity. Request
parameters cannot elevate grants, select a filesystem destination, or approve
themselves. revoke_all invalidates every issued grant and preview. Host-only revoke
invalidates one client grant and its prepared plans without revoking other
clients. Neither can retract information already released under a valid grant.

## Atomicity

1. Inspect metadata and retain the returned revision.
2. Use graph_api JSON v1 to submit a bounded batch to preview. The library
   validates the whole candidate using the existing graph API and evaluates
   every node before it returns a private, immutable prepared candidate.
3. Show the native project_diff report, including affected downstream nodes.
   Render added_nodes() and removed_nodes() alongside the native diff: the
   native report only includes the kind for added/deleted nodes, while these
   safe summaries include numeric inputs, coordinates and wiring.
   If group_review() is present, show group membership and ordering before and
   after the operation, including groups deleted as a consequence of removal.
   The review omits private group names; the trusted UI can resolve names
   from the current document's original group indices.
   Obtain explicit host approval when required. Do not log Prepared debug data
   as an operation record; its Debug implementation intentionally omits the
   candidate, alias strings and report values.
4. Commit the exact prepared candidate. All operations on a Session require
   exclusive mutable access; all other same-document UI edits must use
   host_edit and native undo/redo must use host_undo/host_redo. Revision
   increments on every actual edit, undo or redo, even if contents return to
   an earlier snapshot. A stale plan cannot overwrite concurrent work.
5. On success, one native History checkpoint is stored. A no-op preserves
   redo. Invalid requests, graph errors, evaluation errors, cancellation and
   revision/permission/approval errors leave the original and history intact.

Cancellation is cooperative during preview; graph validation/application and
project diff do not have a hard interrupt. The final cancellation check is the
commit linearization boundary; cancellation after it does not undo the commit.
No new transaction evaluator or history stack is introduced.

The API intentionally rejects graph edits/exports on projects containing baked
nodes, unsupported/executable nodes or clusters, until their safety and hidden
restoration edges can be reviewed. The read view omits scripts, notes, names,
cluster definitions and baked data. AI editing/inspection is limited to 512
nodes; requests to 256 edits and 256 KiB. The existing native 8 MiB project
snapshot bound applies. Coordinate signed-zero-only changes are refused because
native history coalesces equal snapshots. User undo/redo continues to use native
History; arbitrary AI-driven undo of a human edit is not exposed.

No filesystem or configuration API is provided. export_snapshot is an
authorization boundary for a trusted host-selected encoder/destination, not a
file writer. The host must separately validate and approve file destinations
and perform output itself; no arbitrary path should be available as an AI tool.

Audit is an ordered, bounded in-memory ring of 1024 events with sequence,
revision, grant ID, action, operation count when known, and fixed error code.
No prompt, path, raw provider error, secret, or full project is logged. It
records attempted operations, including denial/cancel, but is not a persistent,
tamper-proof log or a record of I/O performed outside this API.

## Existing work and follow-up

- main b6adb9e7688104acc1971ac87c617ca8b9fc0699: graph_api::apply, graph_api::evaluate,
  project_diff::compare, persistence::History::{checkpoint_owned,undo,redo}.
- #809: read-only MCP adapter; #943: isolated MCP transport/transactions;
  #945: provider-neutral typed planning and preflight. All were open and not
  merged at inspection. This module intentionally does not depend on their
  unmerged sources or modify their transport. #945 can validate the original
  plan JSON before passing it to preview; this layer independently enforces
  session permission, revision, evaluation, exact approval and native History.
  Keep any additional #945 node-selection restrictions at the trusted host.
- #951: compact history implementation; this module uses only current public
  History methods. Do not reimplement history.
- #1032 owns live GUI IPC; its host needs to route every mutation through one
  document owner, preserve native UI refresh, and bind client handles to the
  correct grant. It must not hold the GUI thread while preview evaluates; use
  a worker and an exclusive serialized commit path. This PR does not wire
  the new API into the GUI or either pending MCP binary. A transport bypassing
  this layer does not inherit its guarantees.
- Pending previews are opaque host-owned objects. Session permits at most eight
  live Prepared values, including stale/revoked ones, so an abandoned preview
  cannot allow unbounded detached candidates within that Session. Consuming or
  dropping a Prepared releases its slot; rejection/cancellation before preparation
  does not reserve one. The dispatcher must still expire abandoned handles,
  bound sessions globally, and release stale handles on disconnect. No sandbox
  or hard timeout guarantee.

## Verification

Run on the exact PR head:

    cargo fmt --all -- --check
    cargo check --locked --all-targets
    cargo clippy --locked --all-targets -- -D warnings
    cargo test --locked --test ai_session_tests
    cargo test --locked

The tests exercise permissions, session/grant binding, revocation, approval,
wire replacement, cascading removal, revision conflicts including undo ABA,
invalid partial batches, evaluation failure, cancellation, native undo/redo,
no-op redo preservation, audit retention/redaction and limits.

Local Rust toolchain and direct GitHub clone were unavailable in the authoring
environment. Hosted CI and live GUI/MCP integration must be verified before
claiming #1036 complete.

## Follow-up audit

Updated against main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` after the initial draft; applied the exact formatting changes reported by Check run 47824183635, which stopped at formatting before compilation. Added individual grant revocation, detailed safe node summaries for additions/removals, redacted Prepared Debug and cancellation classification. No transport, GUI history, geometry or history-core changes. Re-run all checks at the new head; live integration and durable audit remain unverified.

## Cascade and resource follow-up

Group membership changes are now reviewable without echoing group names. Added
regression tests for group deletion, surviving membership, exact native undo/redo,
preview exhaustion, revocation, cancellation and slot recovery. This keeps the
same authority and existing history; no transport or GUI changes.
