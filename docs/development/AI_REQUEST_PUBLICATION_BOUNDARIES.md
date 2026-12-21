# AI request publication boundaries (Graph API v1 / CLI)

Base inspected: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Refs #1036 (partial; keep open).

## Existing contract (source audit)

- `src/graph_api.rs:334–445`: one apply request clones the graph, edits the
  candidate, validates it, and replaces the caller graph only on success.
  Earlier successful requests are separate commit units. Aliases are per request.
- `src/graph_api.rs:447–450`: evaluation takes a shared graph reference and may
  return individual node errors inside a successful outer Result. It does not
  roll back a previously successful direct apply.
- `src/bin/nodes-cli.rs`: apply loads a local project, applies edits, then
  calls save_evaluated. checked_evaluate rejects node errors, cancellation and
  expired budgets before persistence::save. Each successful invocation is a
  separate publication; earlier successful invocations are not undone.
- A successful edit, a successful evaluation, and a successful file publication
  are distinct events. A node error alone is not proof that a prior edit was
  rolled back; a CLI error alone does not imply older requests were undone.

## Independent regression fixture

`cargo test --locked --test ai_request_publication_boundaries`

1. An earlier successful request changes 7 + 5 to 11 + 5. A later request
   removes a wired node, moves an existing node, allocates a new node, then
   fails on an absent alias. A positive-control prefix succeeds on a clone.
   Assert whole graph equality, allocation state, output 16, and deterministic
   retry against the positive control.
2. A structurally valid later request sets the first number to 13 and creates
   8 / 0. Direct apply commits the candidate (sum 18), then evaluation exposes
   the divide error without modifying it. The real CLI refuses publication
   to the source, another existing destination and an absent destination.
   Assert exact input/destination/request bytes and no new file; retry with
   8 / 2 and verify sum 18 and quotient 4, metadata and stable ID.

## Requirements / reproduction scenarios for future session integration

These are requirements probes, NOT passing tests of main, and are intentionally
separated from the executable v1 regression. Do not invent an API or assume
that independently submitted commands are atomic as a group.

| Probe | Reproduction | Required decision / evidence |
| --- | --- | --- |
| Multi-call atomic workflow | Submit successful request A (set 0.value=11), then B (set 0.value=13; move absent node) | v1 leaves A committed; if a higher-level session explicitly promises group atomicity, define group boundary, cancellation, and compare original snapshot/ID state after B fails. |
| GUI session revision conflict | Read revision R; externally edit; submit a mutation based on R | Explicit conflict and authoritative post-failure revision, preserve the intervening edit. Run against the real session implementation, not v1. |
| Cancellation around publication | Stage a valid edit, pause before commit, cancel; then repeat after commit | Establish whether commit happened and report distinct outcome; deterministic barrier, state/revision and history assertions. |
| Undo/Redo and audit | Execute a successful A then rejected B; undo once; redo once | For the future session's documented history contract, rejected B must not create a successful history entry; audit distinguishes A from B. |

Related PRs #943/#1120/#1162 (MCP agent), #1129 (session authority),
#1110/#1573 (review/guarded API), #1223 (GUI IPC), #1461 (wire batches),
#1131 (typed capability API), #1126 (workflow), #1565/#1566 (planning and
permissions fixtures). Their actual changed paths were inspected; this PR
does not implement or modify their contracts. Main's graph_api unit tests
already cover within-call rollback, and cli_workflows already covers individual
failed saves. This fixture adds the cross-request and cross-boundary oracle.

No production, Undo, evaluator, MCP, persistence, dependency, or workflow
change. Local Rust tooling and direct clone are unavailable in this session;
source audit is not a test result. Existing Check runs all integration tests
on Linux and Windows; exact candidate CI must be recorded separately.
