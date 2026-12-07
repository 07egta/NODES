# Cluster boundary increment (#1047)

Base: b6adb9e7688104acc1971ac87c617ca8b9fc0699.

## Audit
- Main: v1 ClusterDef has 8 input slots, one output, depth 4, and a 4096 inner-node budget. The current multi_port beta exposes static NodeKind ports; it cannot persist or wire dynamic Cluster ports.
- #667: pending ClusterLoop changes in cluster.rs and model/app/UI; integrate its loop executor rather than add another one.
- #859: pending lazy scalar conditionals; arbitrary wired subgraph branching is not covered.
- #942: pending reusable definition snapshots and named inputs; one output only.
- #1042/#1043/#1045: graph/evaluation/codec contracts must own actual dynamic wiring, evaluation and persistence.
- #635: existing inspector lists only inputs, not a nested editable canvas. Requires actual canvas navigation, edit transaction, focus and Undo/Redo integration; not provided here.

## Contract
ClusterBoundary is an explicit, separately serializable descriptor bound to one v1 definition. Output ID 0 must still identify ClusterDef.output. Additional stable IDs identify distinct primary inner endpoints; list order is display order and not identity. Secondary inner endpoints are rejected, not silently projected. Types are checked against node specs and extracted values. Existing in0..in7 mapping, defaults, fan-out, and nested primary calls use the same v1 runner. A call executes the inner graph once, extracts the outputs by ID, and retains no state. The ordinary v1 evaluator uses the same runner and remains fail-fast. Boundary calls retain per-node errors, propagate them only to dependent nodes, and continue independent outputs, including nested primary calls. Shared node-budget/retained-intermediate-weight failures are fatal across nesting, and a sticky cooperative cancellation discards all outputs. Input resolution remains call-wide. No new graph evaluator or solver was added. The solver may call this contract with supplied upstream trees and select a declared numeric output, but no evolutionary optimization is included.

The descriptor is NOT automatically stored in a .morph file or a .morphpart; no change to the current file format. The separately serialized descriptor can round-trip with unchanged legacy graph data. Dynamic output sockets, graph-wide lazy branching, loop integration, secondary inner ports, and breadcrumb UI remain open. Internal-error isolation is covered only by the explicit call API, not native graph wiring. Shared source changes in cluster.rs will need coordination with #667. This is a partial draft increment, not a resolution of any parent issue.

## Verification
Run on exact PR head:
- cargo fmt --all -- --check
- cargo check --all-targets --locked
- cargo clippy --all-targets --locked -- -D warnings
- cargo test --test cluster_boundary --locked
- cargo test --test cluster_fanout --locked
- cargo test --all-targets --locked

Rust toolchain and direct git network are unavailable in the chat container; tests have not run locally.

## Follow-up regressions
- Independent arithmetic outputs survive an unrelated divide-by-zero and its dependent consumer; legacy evaluation still fails fast and a subsequent repaired invocation is fresh.
- Every observed cancellation checkpoint in a successful small call is exercised with a one-shot signal; no partial result may escape.
- Corrected the exact formatting differences from [Check run 47823586353](https://github.com/07egta/NODES/actions/runs/47823586353); the revised head still requires CI.

Integration: main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` was checked against the original base. Its cluster.rs blob is identical to the original base, and the three new paths do not exist on main. This merge incorporates main without replacing unrelated files. The exact new head requires fresh CI.
