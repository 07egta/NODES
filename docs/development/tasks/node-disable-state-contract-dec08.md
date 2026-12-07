# Component disable / re-enable state contract

Audit snapshot: main 1daf5712ac431d53aad5bdc8fa8db1e64cde10f5 (2026-12-08 JST).
Scope: independent public API regressions and manual UI/GH1 parity fixtures.
No changes to engine, demand evaluator, cache, scheduling, native ports, graph
model, persistence, canvas, inspector, or GHX.

## External evidence

- [McNeel GH1 SDK: GH_ActiveObject.Locked](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.gh-activeobject/):
  disabled objects are excluded from solution computation.
- [McNeel GH_Component properties](https://mcneel.github.io/grasshopper-api-docs/api/grasshopper/html/Properties_T_Grasshopper_Kernel_GH_Component.htm):
  component lock state also applies to its input and output parameters.
- [Grasshopper Primer: object types](https://grasshopperprimer.com/en/1-foundations/1-2/1_grasshopper-object-types.html):
  disabled components use a distinct grey appearance and cease providing data;
  hiding preview is a separate operation, and warnings differ from errors.
- [McNeel forum discussion: Data Dam vs Disable](https://discourse.mcneel.com/t/datadam-vs-disable-vs-disable-solver-functionality-clarification/116785/4):
  downstream expiration may still occur although a disabled component does not
  supply data. This is community explanation, not a formal timing guarantee.

No Rhino/Grasshopper executable was available for this audit. These references
establish broad semantics, not exact GH tree paths, message wording, runtime
message level for every consumer, undo timing, or renderer latency.

## NODES source observations and contracts

| State | Current implementation | Compatibility assessment |
| --- | --- | --- |
| Disabled | engine.rs:255–263 removes cached entry, publishes empty tree, marks revision 0 and skips computation; model.rs:2681–2683 persists off separately | Broadly matches data suppression; empty Tree is NODES representation, not a verified GH volatile-tree shape |
| Downstream | engine.rs:505–526 consumes connected empty data instead of using an unconnected default; ordinary arithmetic may produce a successful empty branch; Reroute forwards the empty tree | No old values or implicit bypass. Exact warning and empty-branch parity unresolved |
| Re-enabled | ordinary evaluation path resumes; existing wires and preview flag remain | Regression fixtures require current input values, not pre-disable output |
| Diagnostics | diagnostics.rs:358–375 classifies disabled separately and skips old errors for it | Disabled is not a computation failure; downstream empty success is not evidence of GH warning parity |
| Canvas | canvas.rs:1459–1463 suppresses stale/disabled errors; 1640–1688 grey card; 2220–2234 shows update/disabled/error/count status | Stable disabled display present; pending state precedence may obscure disabled status |
| Inspector | app.rs:2904–2939 displays disabled notice in error color and reads the preceding evaluation error without a disabled/stale guard | Possible misleading old error during disable transition; static finding, not a confirmed GUI reproduction |
| Preview | app.rs:700–764 uses last adopted evaluation and preview selection; engine publishes empty Tree for disabled nodes | Latest settled output has no geometry; immediate disappearance and old-preview labeling need UI observation |
| Import | ghx.rs:785–787 rejects Locked=true with explicit migration error | Separate GHX owner; do not silently import as enabled or change importer in this PR |

The term disabled is not a bypass, Data Dam, frozen value, preview-off, or
globally paused solver. Do not retain previous output as a live value. A stale
snapshot may be displayed intentionally only if its status is clearly conveyed.
Do not assert that every downstream node is skipped: consumers may have
independent inputs or handle missing data. Distinguish a genuine empty output
from a disabled producer when presenting status/diagnostics.

## Automated regression fixtures

Run from the repository root:

```sh
cargo test --locked --test node_disable_state_contract
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

Tests use public Graph/Evaluator/diagnose APIs, compare warm and new evaluator
outputs at every phase, and use independently calculated scalar expected values.
They deliberately do not constrain cache implementation, timing, thread order,
revision IDs, or exact downstream empty branch topology. The existing
tests/ux_tests.rs already covers basic off/on and persisted flags;
tests/diagnostics_tests.rs covers disabled nodes breaking error chains;
tests/core_integration.rs covers disabled nodes in nested clusters. New fixtures
cover fan-out, edits during disable, previously failed nodes, and orthogonal
preview flags. These are not GUI tests.

## Manual UI / GH1 reproduction matrix (not executed)

Perform on Windows NODES and a named installed GH1 build separately. Record
version, commit, screenshot, actual output paths/items, exact warning severity
and text, and whether a solution finished before the observation. Capture
before toggle, pending evaluation (when observable), and after completion.

1. Number 3 -> Add with B=4 -> two consumers (relay/panel and Multiply B=2).
   Also connect Number directly to an independent Add B=100. Confirm 7, 14,
   103. Disable middle Add through its context menu: grey/disabled indication,
   old 7/14 unavailable from live outputs, independent 103 remains. Capture
   consumer warning or empty state rather than assuming identical severity.
2. While Add is disabled, edit Number to 11 and B to 6. Independent value
   becomes 111, disabled branch still supplies no data. Re-enable Add: 17 and
   34 without reconnecting; verify previous values do not reappear.
3. Divide 12 by 0 -> Add B=5. Observe failure and downstream warning/error.
   Disable Divide and inspect selected card, inspector and problem list while
   updating and after settling. The disabled node must not look like a current
   computation failure; record any previous error still displayed. Re-enable
   without repair (error returns), then set divisor to 4 (3 and 8).
4. Connect a valid Box to a geometry Output. Observe a successful 3D preview.
   Hide preview only (data still available). Restore preview, disable Box, and
   inspect output/probe/viewport while pending and after settling. Any retained
   preview must be identified as stale, not a current valid shape. Re-enable
   with changed dimensions, confirm current geometry. Repeat on a previously
   failing geometry node and with a second independent visible Box.
5. Compare toggle from Ctrl+E, context menu and inspector checkbox, then undo,
   redo, and save/reopen. Verify stable wire identities, flags, and correct
   recomputation; do not equate disabled node with a permanently hidden one.
6. Optional GH1 SDK probe: capture Locked, each output parameter's volatile
   data count and paths, runtime messages by severity, and consumers' outputs
   after each completed solution. Record actual build and results rather than
   manufacturing a reference fixture.

## Coordination / unresolved issues

Actual changed filenames checked for #1115 (canvas/app status), #858 (problem
list), #934 (engine/remote dependencies), #937 (cache), #1130 (native port
evaluation), #838 (demand evaluation), #908 (app), #1184 (cache regression)
and #1181 (evaluation measurement). None owns the two newly introduced paths
at the time checked. This is a targeted search, not an exhaustive proof over
every concurrently changing PR. Do not modify those owners' files or claim
full GH1 equivalence. Hand off the inspector stale-error/disabled styling and
warning-provenance findings to UI/diagnostics owners; GHX Locked import belongs
to its importer owner. Confirm exact-head Check before accepting; CI pending
or absent is not success. No merge.
