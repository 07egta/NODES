# Cluster canvas navigation (#635)

Base: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`. This independent increment addresses the missing breadcrumb/navigation/editing slice; it does not replace the evaluator or add another Cluster/function/loop implementation.

## Scope and coordination

- #1114: explicit multi-output boundary (library API; queued Check at audit).
- #1121: versioned typed function graphs (Check failed; overlaps #1114 in cluster.rs).
- #942: reuse and revision snapshots (Check failed).
- #667: bounded ClusterLoop (Check failed; app.rs/cluster.rs overlap requires rebase).
- #859: lazy scalar conditions and iteration (Check failed; graph-level lazy branch remains open).
- #1093: evolution solver graph adapter (Check failed; solver belongs to the other task).
- #1117: native PortRef graph; the real multi-output canvas and codec integrations remain dependent on #1042/#1043/#1045.

All six named functional PRs were open at audit. This PR does not change cluster.rs, NodeKind, model, codec, evaluator, evolution solver or the shared canvas implementation.

## Usage

Select a Cluster in the ordinary canvas, click 「部品の中へ」. Select another Cluster to descend. Click any parent breadcrumb, or use unmodified Esc when not typing, composing, using a popup, dragging or wiring. Home returns to the original canvas; root pan, zoom and selection are not swapped into an inner graph. Long names are shortened at character boundaries and shown in full on hover.

The definition is shared by all its instances: accepted numeric, position, wire and annotation edits update the owning definition in the root project, not a transient duplicate. Port boundary deletion or wiring that invalidates a published input is rejected atomically. A separate canvas session prevents root and local NodeId collisions from acting on the wrong graph. Root-only shortcuts are gated; Ctrl+S and Undo/Redo are routed to the existing whole-project functions. The editor resets transient gestures on navigation and undo/redo; stale paths return home. No new saved fields.

The nested editor supports node selection, layout, wires, basic number controls, node addition, deletion, duplication, off state, groups and notes. It does not supply an inner evaluation preview, bake/unbake, script editing, new Cluster grouping/instantiation, dynamic output sockets or changes to the published-port contract; root-only operations remain available at Home.

## Verification

Unit regressions in the editor module cover two levels with colliding local IDs, jumping to parents, independent scalar expectation for shared-instance edits after ordinary .morph round-trip, invalid boundary rollback, stale path and UTF-8 labels. Native GUI/keyboard and focus behavior still need interactive smoke testing (two nested levels, Esc in numeric/note input, an open menu, wire in progress, Undo/Redo, Save As and reopen). No local rustc/cargo/rustfmt or GitHub clone DNS is available. No test pass or GUI verification claimed.

Run `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings` and `cargo test --all-targets --locked` on the exact PR head. Keep all issues open until the applicable acceptance conditions are verified.

Follow-up: keep IME preedit state across frames; Escape cannot ascend during composition even on a frame with no IME event. Modal-blocked editing also ignores Escape. Added headless event-sequence regression; physical Windows IME/pointer verification still required. No shared canvas, evaluator or format changes.
