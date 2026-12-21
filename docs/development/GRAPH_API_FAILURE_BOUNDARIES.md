# Graph API v1: failure-boundary audit (2026-12-08)

Audited main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. The existing
public API is `src/graph_api.rs`; `src/main.rs --build-graph` delegates to
`build_file`. The architecture document specifies transactional graph edits.
This is a client-contract test, not an implementation of a future live AI host.

## Existing behavior inferred from source; fixtures verify it

| Boundary | On error | Reproduction |
| --- | --- | --- |
| One `apply` request | Candidate is discarded; the entire original graph (including next ID, wires, groups, notes, parameters and position) survives. | `every_successful_prefix_is_rolled_back_when_the_same_request_fails_late` |
| Two separate `apply` requests | The first successful request stays committed; only the failing request is rejected. Aliases are local to a request; subsequent requests use native decimal IDs. | `earlier_successful_request_survives_later_failure_and_aliases_are_request_local` |
| `apply` then separate `evaluate` | Structural edit success is not evaluation success. A zero divisor is accepted as a numeric parameter, then the evaluator reports node errors. Independent output still succeeds. Evaluation does not mutate or roll back the graph. | `evaluation_failure_does_not_undo_a_successful_edit_or_mutate_the_graph` |
| `build_file` | The file is not published if parsing/building/evaluation fails before save; a previous valid destination is preserved byte-for-byte. | `build_file_keeps_existing_bytes_and_does_not_publish_new_file_on_failure` (late edit and evaluation failure; existing/absent destinations; successful retry) |

All graph snapshots compare both typed state and serialized bytes (including
signed zero). Prefix success is checked separately so a rejected early edit
cannot masquerade as rollback of a late failure. A successful retry checks
that no ID allocation leaked from the discarded candidate. The file test uses
a fresh, uniquely created temporary directory, not a user's actual project.

## Requirements not provided by this API (not implemented here)

- A caller wanting all-or-nothing *edit plus evaluation* across two calls must
  not assume that `evaluate` will undo a committed edit. The zero-divisor test
  is a reproducible witness. The trusted host must stage the candidate and
  decide on adoption based on the evaluation, or explicitly report the
  already committed edit and evaluation error separately.
- Cross-request/session rollback, revision-bound compare-and-commit, structured
  per-operation receipts, and integration with the live GUI selection, CAD
  objects and Undo/Redo are not guarantees of Graph API v1. The two-request
  fixture reproduces the current lack of a larger transaction. There is no
  published live MCP/session entry point on the pinned main to exercise here.
  These are requirements for the existing host/authority integration owners;
  this PR does not create a competing authority, transport or history engine.
- Save failures *during* publication (permissions, locks, replacement races),
  panic/process death, cancellation timing, and typed multi-output CAD sessions
  require their own contracts. This fixture covers the pre-save boundary only;
  it does not certify those other behaviors. No error is injected into a real
  project or the persistence implementation.

## Coordination

Reviewed main's inline Graph API tests (single-request failure and destructive
edit rollback), #943 and #1162 (agent protocol), #1110 and #1129 (guarded host
and native Undo), #1126 and #1476 (workflow/file publication), #1461 (typed
wire batches), #1565 (mock NL/PortId corpus), #1574 (diagnostic evidence),
#1113 (AI E2E benchmark), and #1213 (external input/persistence). The distinctive
coverage here is a nonempty annotated graph with positive prefix/retry
controls, cross-call retention, edit-versus-evaluation publication boundary,
and existing/absent destination checks through the already shipped API.
No production files, evaluator, Undo, MCP, persistence codec, or Cargo manifest
are changed. No dependency on an unmerged candidate.

## Verification

```sh
cargo test --locked --test graph_api_failure_boundaries -- --nocapture
```

The dedicated path-scoped workflow checks out the exact PR head and records its
SHA before executing the four integration tests on Windows and Linux.
The normal Check workflow remains unchanged. Local environment has no Rust
toolchain and direct GitHub clone is unavailable; source inspection is not a
successful test result. Record exact-head CI status and links in the Draft PR;
keep it Draft and do not merge without successful checks.
