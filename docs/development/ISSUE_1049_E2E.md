# #1049 / #202 integration acceptance evidence

Baseline: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` (main fetched 2026-12-07). Test-only changes; no runtime or shared CI modifications. References: #1042–#1048, #1033, #1036, #1041; #312 and #867 merged (tagged adapter), #855/#873/#876 merged (named Dispatch and inspector regressions); #746 open (experimental editor, not normal canvas). Existing tests: `dispatch_named_ports`, `multi_output_evaluation_regressions`, `vector_xyz_sparse_ports`, `cluster_fanout`, `cli_workflows`, `large_graph_tests`. The new tests compose boundaries rather than replacing them.

## Automated checks (authored, not executed in this environment)

| Test | Current boundary / independent oracle | Remaining |
|---|---|---|
| xyz_to_dispatch_error_repair_and_snapshot_replay | XYZ → Dispatch → distinct consumers; B consumer divide-by-zero, A/Y/Z unaffected; repair, rejected edits, tagged snapshots, cancellation | Actual native Undo/Redo; producer output-level error injection |
| ghx_to_xyz_to_ordinary_cli_edit_and_legacy_cluster | Existing scalar GHX (7,2,3) → tagged XYZ → explicit ordinary copy → real CLI edit x=9 → ordinary one-output Cluster save/reload | Native named endpoints in ordinary file and cluster; real GUI/CLI/MCP session |
| ghx_inspection_preserves_multiple_output_identity_and_order_without_execution | Synthetic unknown GHX objects, source indices 2/0/1 and separate Y; CLI inspection, refused conversion and byte-preserved destination | Real GH/GHX exporter fixtures and supported multi-output conversion |
| hundred_node_named_fanout / large_named_fanout | Tagged adapter; exact per-sink values, codec bytes/time, cold/warm evaluation and cache counts at 100/1000/10000 authored nodes | Native graph runs, peak working set, Windows hardware |

The JSON fixture is a hand-authored oracle, not a product save format; `expected.ordered_ab/reordered_ba` and `native_acceptance` are reserved for the native integration adapter. The GHX fixture uses synthetic GUIDs deliberately, not vendor GUID claims. Legacy refusal assertions should be replaced by positive native tests when the corresponding format/API changes; never skip a failure solely to make the migration green.

## Required commands (exact tested SHA and logs)

From an isolated checkout, record `git rev-parse HEAD`, `rustc -Vv`, `cargo -V`, OS, CPU/RAM, and build profile. Existing Check workflow already runs all ordinary integration tests on Linux and Windows.

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --locked --test issue_1049_multi_port_e2e -- --nocapture --test-threads=1
cargo test --locked --test issue_1049_multi_port_e2e large_named_fanout -- --ignored --nocapture --test-threads=1
```

For peak process memory, build the test executable using `cargo test --locked --test issue_1049_multi_port_e2e --no-run`; run that exact executable with `large_named_fanout --ignored --nocapture --test-threads=1` under Linux `/usr/bin/time -v` (maximum RSS in KiB). On physical Windows use PowerShell `Start-Process -PassThru` with the executable and those arguments, redirect stdout/stderr, wait for exit, record PeakWorkingSet64 in bytes; note sampling/tool limitations. Record cold and warm timings separately, ideally five repeats in the same profile. No universal timing threshold is asserted. Report failures and actual counts, not just successful cases.

## Native integration gates (not satisfied by these tests)

Use `tests/fixtures/multi-port-e2e/oracle.json` on the integrated target, plus existing `tests/fixtures/ghx/ordered.ghx` and `reversed.ghx` (expected Addition outputs [12,15] and [15,12] respectively, subject to confirming native matching policy). For actual GUI, use ordinary canvas, not --edit-ports or --inspect-ports.

1. Build four points and alternating mask as in oracle; wire XYZ and A/B separately. Confirm exact values and branch paths, port identities and visible independent wires. Repeat with sparse branches and a true empty branch; distinguish empty, absent and error.
2. Connect A then B to one list input. Verify [2,6,4,8]; reorder B then A, expect [4,8,2,6]. Disconnect/reconnect, reject invalid ports/cycles; inspect source order, not just aggregate.
3. Inject B-side downstream failure and a producer-side error where the native API supports it. Repair; test cancellation before and during work; no stale mixed revision.
4. Invoke actual GUI Undo/Redo after wire reorder and deletion, and after parameter edit; compare endpoints, order, values, dirty state and selection. Duplicate, nest in two reusable Cluster instances with different inputs, then undo/redo and save/reopen.
5. Save standard .morph, close app, reopen and compare node IDs, endpoint IDs, ordered wires, paths, types and values. Reopen representative v1 fixtures, save and re-evaluate without changing meaning. Verify unknown/invalid ports are diagnosed without silently using primary.
6. Import real Grasshopper GHX with distinct XYZ outputs and ordered sources; retain source GUID/order, compare expected values, save/reopen. Keep original untouched. Record GH1/GH2 version and exported fixture provenance separately from synthetic data.
7. Use actual CLI and MCP client to read/modify the same GUI graph/revision: reorder fan-in, change pattern, read both outputs, attempt invalid or stale edit and verify no mutation; save/reopen; test disconnect/cancel. Record actual client/version/transcript, no mock counted as pass.
8. Run cold/warm/edited/reopened 100/1000/10000 authored node load, record elapsed time, peak memory, cache counts, failures and UI interaction latency. Run on physical Windows with DPI/input/GPU recorded and on Linux CI; virtual Windows runner is not physical hardware.

## Evidence ledger (initial)

| Gate | Status |
|---|---|
| Main and cited PR source inspection | inspected at baseline |
| Rust fmt/check/strict Clippy/test | NOT RUN: no Rust toolchain in authoring container; direct GitHub clone DNS failed |
| Linux CI / hosted Windows CI | NOT VERIFIED |
| Windows physical hardware GUI | NOT RUN |
| Native port model/evaluation/canvas/save/Cluster/GHX/CLI/MCP | NOT VERIFIED end to end; pending integration |
| Numeric oracle, performance and memory measurements | tests authored, no observed measurements |
| GH1/GH2 numerical oracle | NOT RUN |

Record per gate: target SHA, platform, command or reproducible steps, expected, observed, result, elapsed time, peak memory, log/artifact URL. Mark failures explicitly. #1049 and parent #202 stay open until all required gates and child issues are satisfied. Do not add automatic closing keywords.
