# Midpoint node insertion and endpoint operation fixtures

Base main: `29305e2b9b9015ac1143966cab004438eed03623`. Scope: ordinary canvas midpoint context menu only, plus independent tagged-port API fixtures.

## Interaction

Right-click the midpoint of an existing wire, choose 「ノードを途中に挿入」, then a node and exact input socket. The bounded menu checks both sides using the current declared input/output rules and the existing effective reroute type. It offers Add, Subtract, Multiply, Divide, Abs and CurveReverse where all other inputs have defaults. Unknown source types receive no concrete candidates. The menu is a type hint, not an evaluation guarantee. The existing click-to-add-reroute behavior, selection, keyboard wiring, palette ranking and evaluator are unchanged. The new node is placed at the midpoint; short edges may need manual positioning.

Commit rechecks the exact live source, destination and input key, then uses Graph::add and Graph::connect. The old wire is never disconnected beforehand; a failed connection removes the new node and restores the allocator. Unrelated fan-out and other destination inputs stay intact. The existing frame-level history tracker remains the owner of history. Opening or dismissing a menu is not a graph edit.

## Coordination

- #1154: existing-node drag insertion, search facets/layout; do not duplicate.
- #1157: Ctrl drag destination transfer; #1007: Shift continuation.
- #884: wire-drop palette, input choice; #1212: gesture cancellation.
- #1115/#1444: keyboard/accessibility and endpoint-specific disconnect; #1117: native graph; #1461: typed batch editing.
- This increment is an alternate, bounded midpoint context-menu action; reconcile shared canvas hunks before integration. No changes to other branches.

Ordinary Graph still stores one primary output per node and one source per input. The separate tagged fixture exercises X/Y/Z, actual replace/undo/redo, cancellation by dropping a pending gesture and stale refusal using existing PortSession. The tagged midpoint fixture is staging on a copy using existing PortProject, not a native UI operation or one-step session transaction. Ordered same-input fan-in, ordinary native multi-output and Ctrl destination move are not delivered by this change.

## Verification

Run `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --all-targets --locked`. Focused: `cargo test --locked --bin NODES midpoint_insert`, `cargo test --locked --test wire_midpoint_endpoint_operations`. Existing Check workflow covers Linux and Windows; use the final head, not historical successes. Local Rust toolchain unavailable and direct clone DNS failed; no local compilation or Rust test execution.

Manual Windows: number into B of Multiply, with another wire into A and sibling fan-out. Right-click midpoint, inspect candidate A/B, pick Add B, verify unaffected siblings and output, undo once, redo once. Reopen project. Try dismissal, hidden wire, invalid or replaced edge, dense layout, Japanese labels and different DPI. Do not count static type compatibility as successful runtime evaluation. Native GUI, undo integration and performance remain unverified.
