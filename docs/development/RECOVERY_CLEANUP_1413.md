# Recovery cleanup guard (#1055 / #1413)

This is an incremental stacked Draft over #1146 at `6df4ecd2f3aac2b422154c57df265e4ae069af0e`.
The latest main inspected was `29305e2b9b9015ac1143966cab004438eed03623`; its three additional commits had no overlapping persistence/app/model/workflow files in the comparison. Do not merge this draft independently before reconciling #1146 with main.

## Fault found

After a successful manual save, the GUI calls `RecoverySlot::clear`. Previously it removed both payloads and both sidecars without checking whether they were still readable. A checksum-valid but newer or unknown-port checkpoint, an oversized/corrupt fallback, or incomplete publication metadata could therefore disappear before the next autosave had a chance to rotate the slot.

Preflight both generations using the existing recovery checksum and project decoder before deleting any files. If one cannot be read or decoded, retain the entire pair and report the exact candidate path and reason to the existing GUI notification. A sidecar without a payload is preserved as interruption evidence. Missing payload AND sidecar is normal. The successful manual save is not rolled back. There is no new codec or dependency. This is not a cross-process compare-and-swap cleanup; external modifications racing between preflight and deletion remain out of scope.

## Independent fixtures

- Literal v1 unknown output declaration and tagged v2 envelope with ordered wires and intentionally unknown port 99, with independently calculated checksum. Reject explicitly; keep all four files byte-identical when cleanup follows manual save.
- Incompatible latest checkpoint rotates to a fresh slot via #1146's existing logic; cleaning the fresh slot must not touch the old pair.
- Orphan metadata, oversized fallback and missing checksum. Reject cleanup before removing any sibling data.
- Literal historical v1 project without newer optional fields. Verify default view, values, connection, non-overwriting restored copy, original bytes.
- #1146 already includes partial-write StorageFull injection, child-process interruption, two generations, old timestamp, corrupt data and no-clobber tests. Reuse those tests; fix its exact-head rustfmt failure in the inherited integration test.

## Evidence and dependencies

- #1118 head 59c122ca2f9e369cba930c8f72325eecccfe0a84: Check 47934638141 success. Manual tagged v2 path only; it is not merged or wired into this recovery path.
- #1146 head 6df4ecd2f3aac2b422154c57df265e4ae069af0e: Check 47937273435 failure, Linux formatting; Windows skipped. The single logged fmt hunk is corrected here.
- #1209 head 537f90b138cac6dd7600c6b4cdc4893d763e0f64: Check 47937532761 failure; separate native read-boundary scope.
- #1225 extends the separate codec; no changes to its files.
- Native recovery remains v1. Unknown v2/future data is explicitly rejected and preserved as bytes, not editable or silently mapped to primary output. Full multi-output/fan-in round trip requires the shared codec and graph integration (#1042/#1045). No Rhino/GH compatibility is claimed.
- Runtime has no cargo/rustc/rustfmt and direct Git DNS failed. New tests are authored, not locally executed. Confirm Check on actual new head (push and PR), including Linux/Windows fmt/check/strict Clippy/test. Real disk exhaustion, power loss, physical Windows GUI, separate CAD objects and cross-process cleanup races remain unverified. Do not close either issue.

Commands: `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked --test recovery_safety`, `cargo test --all-targets --locked`.
