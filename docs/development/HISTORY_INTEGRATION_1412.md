# History integration candidate — #1412 / #1381 / #632 / #677 / #266

Base main: 29305e2b9b9015ac1143966cab004438eed03623.

Reuses #951 through #1149, plus #1211, #1216 and #1219. The integration commits
retain their heads as parents, and the reported upstream rustfmt differences
are applied to the integration copy. The #919 same-frame baseline design is
selectively reused in app.rs; its unrelated kernel/codec changes are excluded.

The experimental tagged PortSession now routes selection deletion, duplicate,
and clipboard paste through the existing candidate validation and single
snapshot publication boundary. Leases are checked before editing; exact
no-ops and failures do not discard redo. Its original eight-snapshot,
16 MiB-per-stack limit remains unchanged; it is not the normal GUI's compact
delta history and does not support ordered native fan-in. The native graph
handoff (#1117/#1130), save/GUI integration, selection restoration,
persistent design branches, Windows native GUI and GH1/GH2 parity remain open.

## Test gates

- cargo test --test integrated_port_history --locked
- cargo test --test history_navigation_regressions --locked
- cargo test --test document_clipboard --locked
- cargo test --all-targets --locked
- cargo fmt --all -- --check
- cargo check --all-targets --locked
- cargo clippy --all-targets --locked -- -D warnings

The tagged integration fixture executes 100 complete edit/undo/redo cycles,
checks exact bytes and decoded states, independently verifies port IDs, wire
order, groups and numeric values, and exercises stale/failed/no-op edits,
new history branches and destination ID exhaustion. The headless app test
covers the same-frame duplicate after restore. Neither test has been run
locally: no cargo/rustfmt and DNS clone unavailable. CI on the exact PR head
is required.

## Performance evidence

#951's earlier Check was green on Linux and Windows at
b4d0d150506f1bfff4fa2d779c0fc2c184ee34d2; that result is not this candidate's
CI. Its retained node count reduction is structural, not measured peak RAM.
Use the upstream ignored benchmark for release comparisons of identical
100/1000+ edit streams, measuring latency (p50/p95), peak RSS and restoration
equivalence on the same OS/build profile. No measured gain claimed here.
