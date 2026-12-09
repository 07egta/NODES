# NVIDIA KERNEL EVOLUTION Ω05 — B-rep snapshot architecture

Status: work in progress, no benchmark or CI result yet.

Scope: immutable typed snapshot IDs and adjacency index for portable B-rep v3; shell-level sharing and transactional replacement; expose a read-only kernel snapshot without changing native serialization or existing node IDs. Coordinate with #295 (topology editing), #299 (NGK) and #286 (solid acceptance). Keep existing Body/Value Arc sharing and avoid edits to their shared files. No new dependency or C++ runtime.

Reference revisions: NVIDIA usd-brep `9701dd0cf4b8f4fe379290b3032e9407deb220df`; solidcore `70832f00054e0e17f490cace7a5cb454e4a40015`. Both root licenses are Apache-2.0. Design reference only; no upstream code copied in this phase.

## Implementation boundary

- Existing `Value::Brep(Arc<BrepValue>)` and `Body::solid: Arc<Solid>` already share geometry. Do not replace those or change logical Data Tree weights without resource-budget evidence.
- Solidcore `crates/solidcore/src/topology.rs` uses typed arenas and explicit face/loop/edge/vertex uses; its `solidcore-record/src/brep/topology.rs` checks references and loop relationships. SMLib's `SmBrep` / `SmFace` use pointer-based topology. Adapt the architectural pattern independently to the existing portable v3 records, not the upstream implementation or API.
- `solidcraft_geom::brep::snapshot`: immutable typed shell/face/edge/vertex/loop IDs, deterministic compressed adjacency, oriented use records (seam occurrences preserved), lazy OnceLock index, cheap Arc clones, transactional replacement of one shell, shared geometry/indices for unchanged shells. Full existing structural budget validation is retained for replacements.
- `Body::topology_snapshot()` reuses the native adapter without changing SCBREP04 bytes. It is a read-only snapshot conversion, not an authoritative kernel editor. Snapshot serde uses the existing portable v3 schema and does not serialize indices. Native body metadata is not part of this geometry view.
- IDs are scoped to a snapshot/shell; never persist them as stable feature IDs across reordering, replacement, or independent models. Keep the old snapshot for Undo. Existing project-level Undo and .morph persistence remain unchanged. Full generational arena deletion, feature identity, direct pcurves/region semantics, sub-shell editing, live-node integration, and lazy conversion cache are future work.
- No new runtime or dependency; no direct upstream code copied.

## Checks

Added unit cases for v3 serialization, immutable shell replacement, invalid references, seam uses, thread-safe sharing across 16,384 references, and native box topology. Manual ignored release benchmark compares deep portable clone with snapshot clone. Local execution unavailable (no Rust toolchain, GitHub DNS inaccessible in container); CI and measurements not yet run. Suggested commands:

```sh
cargo test -p solidcraft-geom brep::snapshot --locked
cargo test -p solidcraft-kernel topology_snapshot_box_preserves_native_payload --locked
cargo test -p solidcraft-geom --release benchmark_clone_sharing --locked -- --ignored --nocapture
```

Existing related PRs #286, #295, #299 had failed Linux checks and skipped Windows when inspected; do not merge without green required gates.

A root integration regression in `tests/nurbs_kernel.rs` checks actual `Value::Brep` Data Tree Arc sharing (4,096 items), box incidence (8 vertices, 12 edges, 6 faces), snapshot clone identity, portable JSON round trip and unchanged native bytes. The existing root CI targets can run this regression even when the workspace crate unit tests are not selected. Test and benchmark results remain unverified.
