# Desktop evaluation cancellation / recovery audit

Baseline: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Test-only change; no scheduler, evaluator, cache, mailbox, rendering, persistence or dependency redesign. No merge or issue closure.

## Existing contract (source inspection)

- `src/app.rs`: Worker uses the atomic latest revision during evaluation and diagnosis, drops cancelled/obsolete results, and requests repaint after publication. Worker drop also invalidates its active work.
- `perform` (New/Open/Template) and successful recovery reset document evaluation and in-flight state before publishing a replacement revision.
- Ordinary edits intentionally coalesce instead of cancelling running work. A monotonically newer same-document intermediate snapshot may be rendered, but it must remain stale for picking/export/other result-dependent actions.
- Worker failure is not cancellation; it has a restart-required path. A canceled worker result is not normally delivered to the app.
- The ordinary desktop status bar, command registry and revision mutation paths inspected on this baseline expose no explicit user command to cancel evaluation while keeping the same document. This is distinct from file/gesture cancel and CLI/MCP budgets.

## Executable fixtures (existing behavior)

`cargo test --locked --bin NODES evaluation_cancel_recovery_tests -- --nocapture`

1. Drive real `NodesApp::perform`, `queue_compute`, `compute_tick`, `execute_command` and result-dependent freshness gate. Inject deterministic actual evaluated results through the production latest mailbox (no synthetic result values). Reuse node IDs across documents, deliver an obsolete completion before/after a replacement intermediate result, coalesce a graph edit, submit the next request, and compare adopted numeric results with a fresh evaluator. Check diagnostics, serial, pending/in-flight, worker failure and old results after latest adoption. Inspector toggle is a command-level operability check, not a physical GUI interaction.
2. Use the real app worker and an obsolete Number/Vase request, then replace it with a scalar document. Poll until the current result is adopted or a generous test timeout fails. It proves worker reuse and document recovery, not that the obsolete worker was definitely inside a long kernel when invalidated, nor a latency SLA.

Existing `live_preview_tests.rs` covers pure adoption rules; `viewport_cache_tests.rs` covers rejection of an old document's first late result and viewport picking. This increment extends those to the subsequent edit, resubmission, reused IDs, diagnostics, serial and real worker recovery rather than repeating viewport rendering. #112 owns prior engine cancellation; #1530 owns engine/mailbox interleavings and rendezvous; #1645 and #1661 own status presentation; #1196 owns scene worker; #1130/#1165 native/tagged port evaluation; #976 scheduler; #937 cache. Only the test module registration touches their shared app file. No unmerged dependency.

## Unimplemented same-document manual cancellation: requirements (not a passing test)

- Provide an explicit, discoverable Cancel evaluation action only while work is active. It must not reset the graph, document, selection, file path, unsaved edits or undo history.
- Distinguish cancelled/idle from busy and worker failure. Keep editing, saving and non-result UI responsive; never promote the canceled snapshot or partial diagnostics to current. If retaining last successful preview, label it stale and prevent result-dependent actions.
- Define how an explicit subsequent evaluation or edit resumes; the next accepted result must match the intended revision and graph. A late completion from the canceled epoch must not clear a newer in-flight request or overwrite output/diagnostics.
- Record cooperative cancellation limitations separately from UI responsiveness. Set a latency target only after measuring representative workloads on Windows.

## Manual reproduction/acceptance recipe (not implemented or executed)

Create a graph with a slow existing node and a downstream scalar/geometry marker. Record a successful output A. Edit to B and initiate evaluation, cancel without switching documents, then change the marker to C and re-evaluate. Force B to finish after cancellation (test-controlled release; do not depend on sleep timing). Repeat cancellation before dispatch, during calculation, during diagnosis and immediately before result delivery. Observe status, selection/history, ability to edit/save, stale result action gates and final output C versus a fresh evaluation. Repeat cancellation and restart on the same graph, and test failure of a worker separately. At this baseline there is no same-document cancel action to exercise, so this remains an acceptance recipe rather than an ignored or artificially green test.

## Validation limits

Existing Check runs Linux fmt/check/Clippy/test and Windows test/build. Exact candidate head status must be recorded in the PR. Local Rust/Cargo unavailable; GitHub clone DNS failed. Static source review only until hosted checks run. Physical Windows GUI, active kernel interruption timing and same-document manual cancellation remain unverified.
