# Session timeline and named design alternatives

Refs #266, #632, #677. Base main: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`. This is a partial implementation, not a closure of those issues.

## Boundaries
- Reuse the compact History engine from #951 and EditTracker's gesture coalescing. The insertion-result API synchronizes metadata with deduplication and eviction. No changes to file codec, autosave, recovery algorithm, AI authorization, or evaluation engine.
- Up to 64 operation entries (fixed-size metadata, no cloned graph). Undo and Redo retain their existing keyboard behavior. Timeline selection uses the same stacks and restores editor state/evaluation once per jump.
- Operation label is inferred from the committed before/after graph, not from the command invocation. Several changes produce a composite label. Timestamps are UTC; full epoch seconds and change counts appear on hover. Named forks have an explicit label.
- Named immutable alternatives are session-only: 8 entries, 8 MiB each and 16 MiB total encoded payload, rejecting overflow without deleting earlier alternatives. Encoding is private in-memory JSON; the project format and file path are unchanged. The byte limit is on retained encoded payload, not heap RSS. Save a future tip explicitly before editing the past. Forking is one undoable edit.
- Comparison reports bounded counts of added/removed/moved nodes, parameter/wire/settings changes and structure changes; no geometry evaluation. On explicit comparison, a second borrowed-node scan counts individual parameter/connection edits and added/removed nodes; only the first 32 rows are formatted (keys capped at 48 Unicode scalars, control characters replaced). The count is exact for those top-level fields; nested/other changes remain summarized. It does not yet compare geometry previews or metrics or support persistent branches. Checkpoint encode/decode is synchronous and may cause a delay on large models.
- Integration: #951 head `b4d0d150506f1bfff4fa2d779c0fc2c184ee34d2` is an actual merge parent of this branch, not a second implementation. Each undo/redo stack retains one full tip and reverse deltas. `same_history_document` now drives the editor and timeline, including bit-exact position/baked/annotation changes. The previous main snapshot path is replaced by #951's existing code. #919's same-frame edit fix remains independent. Coordinate with the integration queue: merge #951 first using a merge commit that preserves ancestry, or merge this combined candidate instead; never independently apply both implementations. No main ref was changed.
- Current Project has graph, controls and view state, not the independent CAD object store being developed in #1062 / PRs #1106, #1137. Direct CAD operations represented as graph edits are tracked; independent CAD commands require subsequent integration with the shared project model/command registry.

## Verification
New tests in src/session_history.rs: round-trip arbitrary timeline jumps, preserved named alternative and undoable fork, signed-zero, no-op and bounds, compound edit, archive rejection, 2048-node metadata summary, signed-zero and wire comparison, 128-change/32-row limit, and bit-exact position undo/redo through the compact backend. Existing gesture and undo/save tests should also run. Commands:
```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test --bin NODES session_history
```
Not run in this environment: no rustc/cargo, direct GitHub clone DNS blocked; connector writes only. No claim of measured RAM or GUI performance. Manual test: add/move/wire/modify nodes, open 編集 → 編集履歴・設計案, jump to start/end, record named alternative, edit past, fork recorded state, Undo/Redo, save/reopen and verify session reset. No issue is closed until verified and remaining requirements integrated.
