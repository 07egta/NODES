# CAD command cancellation — headless modal regression

**Stacked Draft only; do not merge.** This is a UI-layer complement to the earlier cancellation runner and native acceptance Draft #1996, not a competing runner implementation.

## Coordination

- Starting main: `ce63f51c848f4d91eea199396165a292f2e11f2d`. The tree/command palette has no direct CAD command runner or integrated native creation UI at that SHA.
- Pinned prerequisite #1882: `502acd19f7e131b6e2d944c8969ac8ed2d0b1853` (numeric input panel), based on #1463/#1169/#1124/#1106; 22 ahead and 229 behind starting main at inspection.
- #1996 appeared during work. Its public runner tests and C01–C13 native Windows acceptance matrix take precedence; reuse that matrix instead of duplicating it here. This increment exercises actual egui modal input, worker polling, presentation cache and pointer/keyboard cancellation.
- #1881 owns outcome history; reconcile its UI hunks with #1882 during integration. #1128/#1133/#1134/#1485 own the native workspace, creation, scene and work-plane integration. No edits to these PRs or their branches.
- Parent Check [48063004003](https://github.com/07egta/NODES/actions/runs/48063004003) failed formatting; check, Clippy, tests and Windows skipped. Applied the five exact reported UI hunks on this branch only before adding fixtures.

## Executable headless fixture

```sh
cargo test --locked --bin NODES cancel_fixture_
cargo fmt --all -- --check
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

Five test functions in `src/app/cad_command_ui.rs`:

| Case | Distinct UI-layer witness |
| --- | --- |
| Line/Box input boundaries | Real egui Escape frames at all 8 boundaries; draft text, nondefault unit, focus/IME/message, pending/preview reset; existing Project and serialized bytes unchanged; confirmed history and fresh repeat retained |
| Pending worker | Deterministic queued success and error, delivered via actual poll after cancellation and start of a new command; cooperative flag, job slot drain, no old message/preview or input contamination |
| Presented preview | Real Box preparation via poll and egui viewport path; UI/runner tree agreement, Escape clears both and drops cached preview item ownership (weak reference); fresh Line confirms with independent endpoints (-12,7,3) and (-6,7,3) |
| Source argument | Two eligible ExactBox IDs, actual egui Enter selection and Escape; next selection requires explicit resubmission and cancellation returns no committed ID |
| Visible Cancel button | Locate the actual painted cancel label, inject pointer move/press/release; accepted argument and typed draft cleared, graph and confirmed history unchanged |

The controlled worker reply channel avoids sleeps and does not change the production worker. The single-worker slot intentionally remains occupied until the cooperative old job drains. The presented-preview test exercises widget and cache ownership, not physical GPU pixels.

The source argument case is a modal boundary test, not a full application selection test. The inspected app only calls `canvas.select_only(id)` on `Some(Ok(id))`. Real native selection, independent objects, dirty/save state, Undo/Redo, pointer picks and actual Windows rendering remain unverified; follow #1996's C01–C13 matrix after the real native host is integrated. No claim that graph-backed staged Line/Box/MoveBrep is the independent CAD scene.

No production behavior, individual geometry, command search, registry, persistence, evaluator or scene changes. Local Rust compiler/formatter and GitHub git clone were unavailable. Exact candidate SHA/CI observations belong in the PR conversation; do not claim a pass for a prerequisite or different SHA.
