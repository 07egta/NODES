# Explicit wire-batch staging — #1415 / #1036 (partial)

This change adds a shared **trusted-host library primitive**, not a new MCP
transport, authorization owner, capability catalog, file codec or native history
engine. Main at `29305e2b9b9015ac1143966cab004438eed03623` contains the experimental tagged PortProject and
PortSession but not the unmerged external adapters or selected-document AI
authority. A staged candidate is never itself permission to edit or export.

## API and invariants

- Resolve wire identities as the existing `PortRef { node, port }` and canonical
  input key; missing connection is explicit None. The external JSON layer must
  retain decimal string NodeId (including beyond JavaScript's exact integer
  range), numeric PortId, and explicit nullable expected/next fields; reuse
  #1131/#1231's DTOs and schemas instead of introducing another format.
- `stage_wire_batch` checks 1–128 distinct target sockets against one pre-image.
  The original graph must pass the existing safe validation even if the
  requested edit could repair a defect. Duplicate targets, unknown input/output,
  mismatch, incompatible types,
  cycles, unsaveable projects and existing untrusted policy failures reject the
  whole request. Replacements retain original positions, removals retain
  relative survivor order and additions append in request order. The final
  graph is validated and safely evaluated, so any reported evaluation error
  also rejects the candidate. This intentionally rejects a graph with even an
  unrelated reported error; a future explicit repair workflow is separate.
- `PortSession::prepare_wire_batch` captures the existing opaque epoch. The
  preview exposes exact resolved changes; any changed previously connected
  input requires host destructive approval. It is not cloneable and cannot be
  edited through the review API.
- `commit_wire_batch` consumes the preview, checks the same epoch and
  cooperative cancellation, publishes one checkpoint using existing history,
  and advances the epoch. Any error or no-op leaves bytes, history, redo and
  epoch intact. Undo/Redo/reopen invalidate old previews even if bytes return
  to the original value. The receipt counts changed and destructive sockets
  without project contents. It is not a log by itself.
- This is a fixed single-wire-per-input tagged adapter. Multi-source ordered
  fan-in, dynamic output identities and ordinary desktop .morph native
  persistence must use the #1117/#1130/#1448 contracts after integration.
  No claim of native multi-output execution, GH1/GH2 conformance or ordinary
  desktop GUI interoperability.

## Existing ownership and integration gates

Audited actual changed paths/adapter patches and exact heads before authoring:

| Candidate | Head | Check | Relevant contract |
| --- | --- | --- | --- |
| #1231 | d3d8a9d196a06f144c063d3691cca5c3253886f6 | [47938787995](https://github.com/07egta/NODES/actions/runs/47938787995) failure | MCP typed endpoint and one-wire revision/budget commit |
| #1228 | 9da6bd62b12db030bb27407f1cf58e4cde9184bd | [47938655692](https://github.com/07egta/NODES/actions/runs/47938655692) failure | CLI inspect/evaluate on #1131 |
| #1131 | ca94493b9fd9f4ab367657085688ee7644249116 | [47938569666](https://github.com/07egta/NODES/actions/runs/47938569666) failure | Typed DTO/catalog/CLI; detached sequential CAS batch |
| #1129 | 6cf97776f1c6b63bd25865b5541037276d54debe | [47842402499](https://github.com/07egta/NODES/actions/runs/47842402499) failure | Host grants, preview approval, native Undo, bounded audit |
| #1223 | a00e526992ac0f4183fa03ea6153263076aca641 | not checked | GUI IPC timeout boundary |
| #1162 | c12b0870a0fc44aba4688480aaae732b97696008 | not checked | MCP transport parent |

All above were Draft, unmerged at inspection. Do not copy them or install a
second document owner. #1211's history regressions and #1444 GUI adapter were
also inspected for changed-path overlap.

The integration order is intentionally not a claim of completion:

1. #1131/#1228 CLI: map existing DTO to resolved edits, stage before save;
   enforce existing file destination and source-preservation checks. Offline
   CLI cannot claim a live GUI Undo transaction or session grant. Do not accept
   a JSON field asserting user approval.
2. #1231/#1162 MCP: retain the existing tool registry, schemas, launch
   permissions, workspace, revision and cancellation/commit budget.
   Recheck authenticated read/edit and exact workspace/revision under the
   exclusive owner immediately before publishing the staged candidate.
   Agent-only workspace revisions and native GUI sessions are not the same.
3. #1129/#1223 selected-document host: extend the one trusted authority to
   native endpoint plans. Grant/revoke, exact destructive approval and audit
   are its responsibility; use the same owner for both human and AI edits.
   Keep previews bounded and expire abandoned ones. Record rejected attempts,
   stale/cancelled requests and successful receipt counts without raw prompt,
   project data, private paths or token material. Require a distinct grant
   and approved destination for export. Never allow the caller to mint a
   grant by setting a request flag. Honor stricter host policy (including any
   baked-document restriction). The library policy alone is not authorization.
4. Cancellation is cooperative; publication linearizes after the final host
   check. A lost reply after commit is an unknown outcome: inspect current
   revision before retrying. Do not replay a destructive operation automatically.
   Do not claim cross-process locking or persistent audit.

## Acceptance evidence still required

The new tests cover actual tagged library staging, XYZ/Dispatch evaluation,
two edits/one undo, exact serialized bytes, no-op/redo, invalid second edit,
cycle reversal, logical competing previews, stale/foreign/ABA/reopen, cancellation
and evaluation errors. The Dispatch fixture uses existing baked Number trees to
exercise sparse branches; selected-document authority may forbid baked projects.
Competing previews model serialized commits; a separate two-thread sender
fixture submits against one lease to a serialized in-process owner. Neither
fixture proves actual MCP/CLI or GUI IPC transport concurrency.

Run `cargo fmt --all -- --check`, `cargo check --workspace --all-targets`,
strict Clippy and `cargo test --test wire_batch_contract` plus the existing
Windows/Linux Check workflow on the exact PR head. Actual external-client
contracts, grant revocation/approval replay, concurrent GUI and client requests,
host audit persistence and native ordered fan-in remain unverified. Do not
close #1415/#1036 or merge until integration and checks are complete.
