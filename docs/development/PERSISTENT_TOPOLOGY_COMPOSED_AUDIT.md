# #1052 永続参照・複合系譜の追加監査

## 基準と責務

- 2026-12-08 JST: main `29305e2b9b9015ac1143966cab004438eed03623` を確認。
- #1155 head `5f6d20fe49d42e25f9634c5a974f1b0aada6fae2`: production topology API, native payload, 8 root + 4 kernel tests.
- #1320 head `e17d47d9295b450961975e028ad2ea19846a22e1`: 5 independent analytical fixtures; this test-only branch is stacked on that exact parent. Main is 49 commits ahead of the common ancestor; the 9 changed paths on main do not overlap the topology fixtures. Do not merge this stack independently of its parents.
- #1134 head `99aa98472eab0354d94b3a14da100149f8d5b67a`, #1137 head `0caa7d1e3c7871b680a73eaaf6f4053b95d1d710`: scene/direct edit responsibilities. Native persistent reference payload is not wired into normal .morph.
- Reviewed actual patches in #1155 and #1320, public topology implementation and tests. Existing branches and all production code untouched. This branch also applies the eight exact-context rustfmt hunks from #1320 Linux job 147070584678 to its own copy of the two test files only.

## Independent expected values

| Fixture | Acceptance |
|---|---|
| Union adjacent 10 mm boxes, reload, split top at x=5, reload, unchanged evaluation | Top face merged at (10,5,10); then exactly two candidates at (2.5,5,10) and (12.5,5,10). Both former picks must reject edits, shared internal face stays Deleted, left end at (0,5,5) remains resolved. Explicit re-pick creates a new reference without reviving old names. |
| Stale revision and injected failed edit, then legacy migration after reload | Stale callback never runs; original snapshot/name/serialized bytes unchanged; old native allocation fails migration even with equal coordinates; actual restored allocation succeeds; foreign object rejected. |
| Malformed persisted reference records | Wrong kind, out-of-range target, duplicate/unsorted/empty ambiguous candidates and duplicate records rejected; original untouched payload still resolves. |

The centroid oracle is independent of FaceSource, History, stored reference indices and nearest-geometry matching. A kernel failure, codec refusal, wrong candidate or unexpected status is a test failure, not a skip. These tests do not claim arbitrary malicious same-kind in-range tampering is detectable; the payload is not authenticated.

## Reproduction (from the Draft head)

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test persistent_topology_composed_lineage
cargo test --locked --test persistent_topology_reload_oracle
cargo test --locked --test persistent_topology_contract
cargo test --locked -p solidcraft-kernel persistent_topology::tests
cargo test --all-targets --locked
```

Use the same repository Rust toolchain as Check. On Windows repeat the tests and normal application scenario below. Record exact checkout SHA, command, exit code and failed assertion. Check runs on pull_request; it checks the checkout against GITHUB_SHA (PR merge commit), so also record the PR head and tested merge SHA, and rerun after either parent changes.

Historical exact-head CI: #1155 Check [47843339709](https://github.com/07egta/NODES/actions/runs/47843339709) and #1320 Check [47945728587](https://github.com/07egta/NODES/actions/runs/47945728587) both failed at Linux fmt; check, Clippy, tests and Windows skipped. Local environment has no cargo/rustfmt and direct GitHub clone fails DNS; no Rust execution claim. The eight observed fmt hunks were matched uniquely against the pinned parent files; this is not a fresh fmt pass.

## Normal application integration gate — BLOCKED, not passed

1. Create graph box with asymmetric dimensions, evaluate, Bake to independent object. Record document/object ID, revision, and geometrically identified face/edge/vertex; persist tracked payload and allocator/tombstones alongside the scene.
2. Save normal .morph, close, reopen in a fresh Project. Verify exact geometry and old reference names. Change graph dimensions, reevaluate, explicitly refresh the baked source, reject stale displayed revision, then verify all geometric roles on refreshed shape.
3. Perform Boolean, face split and fillet using the revision-scoped resolver; ambiguous/merged/deleted/unverified references must not reach editing, constraint or AI APIs. Explicit re-pick must not resurrect old names.
4. Repeat save/reopen, Undo/Redo branch, delete and recreate object, and reopen a second document with matching local indices. Check allocator never reuses IDs/revisions and cross-document reference routing fails closed.
5. Run on Windows GUI and record independently measured results. Do not close #1052 until these gates and general vertex/multi-result lineage, legacy project migration and scene ownership are verified.

No production integration, GUI, .morph codec, generic vertex history or cross-object transfer implementation is added by this test-only change.
