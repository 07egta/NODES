# External input panic audit (2026-12-08 JST)

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5` (main, verified twice). Partial static audit, not a whole-repository proof.

## Findings and scope

| Priority | Location | Evidence and decision |
|---|---|---|
| P2 public API | [persistence.rs:79-89](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/persistence.rs#L79-L89) | `Project::move_control` adds an arbitrary signed offset to a nonnegative index before clamping. For three controls and index 1, `isize::MAX` overflows in debug and wraps to the wrong direction when checks are disabled. Source-derived reproducer only: no Rust execution yet. GUI caller supplies only +/-1, so normal GUI/file reachability is NOT established. Persistence PRs #939 and #1118 both edit the same product file; their inspected patches do not edit this function. Add a regression in the existing persistence test suite, defer product fix to that owner. Proposed arithmetic: `index.saturating_add_signed(offset).min(self.controls.len() - 1)` after successful index lookup. |
| Not demonstrated | [viewport.rs:150-177](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/viewport.rs#L150-L177) | The inspected unwrap follows a branch that installs Some whenever the state is absent. Do not mechanically replace. |
| Not demonstrated | [curve_geometry.rs:441-450](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/curve_geometry.rs#L441-L450) | Pivot max is over j..n inside 0..n, hence nonempty. Curve work has dedicated owners; do not change. |
| Not demonstrated | [nodes-cli.rs:510-548](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/bin/nodes-cli.rs#L510-L548) | Unknown command and incorrect argument count return errors before indexed dispatch. No reason to remove unreachable mechanically. |
| Not demonstrated | [ghx.rs:239-250](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/ghx.rs#L239-L250) | Input indices are checked for duplicates and continuity; inspect enumerates validated entries before indexing the parents vector. #857/#1123 edit GHX; #1100 adds migration; #1201 measures loading. Test only. |
| Not demonstrated | [import.rs:377-412](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/import.rs#L377-L412) | OBJ references parse as i64; zero rejected, negative indices resolved relative to a bounded vertex count, lookup via get. Triangulator indices remain a separate invariant to check. |
| Not demonstrated | [expr.rs:203-420](https://github.com/07egta/NODES/blob/1daf5712ac431d53aad5bdc8fa8db1e64cde10f5/src/expr.rs#L203-L420) | Parser has length, node-count and nesting bounds; expressions reject nonfinite operands. #859 covers conditional expressions; #1102 covers scripting. |
| Deferred | #870/#1202 startup, #810/#1141 geometry, #842/#866 raster | Existing owners; do not duplicate their product changes. Raster dimensions should be traced to bounded callers before declaring external reachability. |

Candidate scanning covered selected application, I/O, evaluator, expression, mesh, and geometry/sketch sources. Explicit panic/unwrap/expect, dynamic clamp bounds, slices, dispatch and arithmetic were sampled. Files after early cfg(test) blocks, all vendor code, transitive native calls, and complete indexing/dataflow analysis were NOT exhaustively reviewed.

Existing tests: `tests/robustness_tests.rs` has hostile numbers/text and seeded byte mutation checks; `tests/persistence_tests.rs` already tests ordinary control movement. No test suppression or panic-catching workaround is proposed.

## Validation

Local Cargo/rustc and direct git network are unavailable. Use existing Check workflow on this draft, and distinguish exact PR head from merge-ref SHA. An intentionally failing regression must not be merged until the responsible product fix passes. No changes to main, production code, dependencies, or CI configuration.

Reproduce (after regression is added):
```sh
cargo test --locked --test persistence_tests control_move_extreme_offsets_clamp_without_overflow -- --exact
cargo test --locked --test persistence_tests ghx_extreme_indices_fail_without_panicking -- --exact
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```
