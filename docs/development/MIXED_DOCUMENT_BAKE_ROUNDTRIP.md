# Mixed graph / baked geometry save-and-reopen contract (2026-12-09)

Pinned main: `81d759c0149ca1969e0fa13d98c2c6f274322ab2`. This fixture only adds an integration test and this report. It does **not** implement normal CAD object storage.

## What is actually supported on pinned main

- `persistence::Project` schema v1 persists `Graph`, its node IDs and `inputs`, node names, graph presentation settings and each node's optional `Baked`.
- `Graph::bake_node` ("値として固定") stores a node output tree, detaches incoming node wires and remembers them as `Baked::inputs`; `Graph::unbake_node` restores surviving valid wires.
- In this fixture one live arithmetic branch coexists with a frozen arithmetic branch, its live downstream consumer, and an independent frozen mesh-bearing node. Two disk write/reopen cycles verify graph reference relationships, snapshots, names and evaluation results. A separate reopen/unbake/resave verifies exact links restored and the other frozen shape unaffected.
- A proposed `cad_scene` top-level field is rejected by `serde(deny_unknown_fields)`, and the rejected bytes are not rewritten by `load`. This is a **negative capability boundary**, not a compatibility fixture for a future CAD-scene schema.

## Explicitly not supported / not asserted

- Native independent CAD objects coexisting with graph nodes in one ordinary v1 project: **UNSUPPORTED** on this main. No CAD object ID, per-object layer/attribute, normal CAD scene, object-reference-to-node resolution, or CAD-object Bake provenance roundtrip is claimed. Work exists in separate unmerged drafts, notably #1134, #1222, #1464.
- PortRef-based multi-output identity and tagged native v2 persistence are not the ordinary desktop v1 document contract; see separate #1045/#1117/#1448 and tests #1598/#1675.
- This test's frozen mesh is a **baked node value**, not an independent CAD object. It does not measure graphical GUI Save As, Windows Explorer behavior, physical Windows viewport, or STEP/3DM interchange.
- Future integration MUST add a separate native-CAD fixture against the integrated schema rather than change the meaning of this v1 negative test without review. The intentional rejection must remain visible until that work exists.

## Reproduce

```sh
cargo test --locked --test mixed_document_bake_roundtrip -- --nocapture
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
```

Scope is limited to `tests/mixed_document_bake_roundtrip.rs` and this document. No shared codec, CAD object foundation, persistent ID, reference settings UI or Bake logic is changed. CI is recorded for the proposed head SHA separately; pending/skipped checks must never be presented as passes.
