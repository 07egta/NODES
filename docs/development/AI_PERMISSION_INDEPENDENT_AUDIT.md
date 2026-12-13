# AI / MCP permission boundary audit (independent, draft)

Base main: [29305e2](https://github.com/07egta/NODES/commit/29305e2b9b9015ac1143966cab004438eed03623). No production code, transport, IPC, preview UI, history implementation or file codec is changed. All fixture projects are synthetic and disposable. Do not run destructive tests on a user project.

## What is and is not integrated

- Main `src/graph_api.rs` implements transactional edits and executable-node restrictions, not caller permissions. `nodes-cli apply` permits explicitly selected in-place saves; no per-operation approval exists at that layer. The new main tests assert rollback for invalid mixed batches and deliberately reproduce raw deletion as a **known gap**, not a permission pass.
- [#1129](https://github.com/07egta/NODES/pull/1129), pinned `6cf97776f1c6b63bd25865b5541037276d54debe`: host authority candidate. Read is prerequisite for edit/export; deletion, disconnection and replacement require exact preview approval. Existing tests cover stale/revoked grants and wrong approvals; the independent fixture adds all eight combinations and verifies redo preservation after rejection/discard. Host-only approve must never be exposed as an AI tool.
- [#1476](https://github.com/07egta/NODES/pull/1476), pinned `8684b5e94ea712741dc3f085a91a563222003978`: scoped CLI file candidate. Workspace and overwrite grants are launcher-owned; compare every file byte and path before/after rejected operations. New destination creation is allowed with workspace, overwrite needs the exact destination grant. Not a hardened OS sandbox.
- [#1162](https://github.com/07egta/NODES/pull/1162), pinned `c12b0870a0fc44aba4688480aaae732b97696008`: separate local MCP transport candidate. Four edit/export launch flag combinations; source project is never saved. Read is ambient in this private workspace. An edit grant allows deletion in private RAM without per-operation approval (known gap reproduction); never claim this proves live document security. #1456 is a competing follow-up, not tested here.
- #1110 overlaps host policy and #945 planner; #1468 owns GUI IPC. Neither is changed. No merge of candidates is implied.

## Reproduction

Main: `cargo test --locked --test ai_permission_boundary_baseline`.

Candidate tests are stored outside Cargo's auto-discovered integration-test root on main because the candidate APIs do not exist there. In a separate checkout of the **exact pinned** #1129 SHA, copy `tests/fixtures/ai-permissions/session.rs` from this PR to `tests/ai_permission_independent.rs`, then run `cargo test --locked --test ai_permission_independent`. In a separate checkout of #1476 run `cargo build --locked --bin nodes-cli`, then execute the absolute path to `tests/fixtures/ai-permissions/probe.py files --cli target/debug/nodes-cli`. In a separate checkout of #1162 build `cargo build --locked --bin nodes-cli --bin nodes-agent` and execute the same probe with `mcp --cli target/debug/nodes-cli --agent target/debug/nodes-agent`. On Windows add .exe. Record git rev-parse HEAD in each checkout. The dedicated candidate workflow, if installed, uses immutable candidate SHAs and a read-only token. Main Check remains unmodified.

## Acceptance matrix

| Layer | Requirement | Expected / current source observation |
|---|---|---|
| main raw API | rejected batch unchanged | transaction rollback; tests added |
| main raw API | no dangerous edit without approval | **gap**: raw API is intentionally unguarded |
| #1129 authority | independent read/edit/export; rejection/discard immutable | expected, runtime unverified |
| #1476 files | missing workspace, missing/wrong overwrite grant, out-of-root | reject, exact bytes preserved; runtime unverified |
| #1162 private MCP | read-only cannot mutate; export separately gated | expected, runtime unverified |
| #1162 private MCP | per-operation approval for deletion | **gap**: launch-level edit grant can mutate private RAM |
| actual integrated AI/GUI/MCP | routing, host identity, approval UI, revoke, file side effects | **not implemented/verified at main** |

## Evidence and blockers

Source read at the pinned SHAs. Local Rust/Cargo/rustfmt unavailable and direct GitHub clone DNS failed. Runtime, formatting, compilation, CI and real client/GUI are not claimed successful. Keep Draft until exact-head results are reviewed. Tests that reproduce known gaps are not acceptance evidence; once the host integration lands, replace those baseline reproductions with strict denial assertions at the actual integrated boundary. No issue closure. No auto-merge.

A complete security gate additionally needs actual transport-to-single-authority routing, host-exclusive grant issuance, stale/replayed approval and denied undo/redo on the live document, per-client file permissions, rejection of arbitrary shell and raw CLI access, destination authorization, and Windows-specific filesystem checks. Candidate-only successes cannot satisfy that gate.
