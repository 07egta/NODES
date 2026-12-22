# Issue #1055 — recovery durability and non-overwriting restore

## Audit and coordination

Base main: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` (2026-12-07 22:42 JST). This change owns the recovery publication/selection boundary only. Relevant work:

- #246: validated manual backups, separate recovery slots, fallback and crash injection.
- #467: stage before rotating the backup; preserve both existing files when staging fails.
- #927 (open draft): pending-action retry after a failed manual save; app.rs overlaps, but this change does not edit that state machine.
- #266: persistent branching history; out of scope.
- #1062/#403: separate CAD object document model/codec. Current Project has schema/name/graph/pan/zoom/controls, no independent CAD scene field. This PR does not invent one.
- #1045: normal file format and multi-output round trip; out of scope.

## Contract

Existing dirty-document autosave runs at 20-second intervals, and creates distinct session directories. Recovery now retains a damaged latest file and its previous checkpoint and switches to a new slot only after a successful checkpoint. Ordinary storage errors leave the current slot in place. Incomplete staging files are not candidates.

The startup dialog displays UTC modification times, indicates snapshots at least seven days old, and distinguishes previous checkpoints. No age-based deletion. A corrupt candidate is refused before replacing the active document. Successful recovery opens a dirty independent document with no original path, resets its preview cache and proposes a name ending in -復元. Until the first successful save, the destination must not exist. Ordinary .morph v1 bytes are produced by the existing encoder and written to an exclusive staging file next to the target, flushed and synced. Publication never replaces a destination that appeared during staging or a competing process's winner and never copies into the final path: it prefers an atomic hard link, then an atomic no-replace rename where available (Windows MoveFileExW without replace, Linux renameat2(RENAME_NOREPLACE), macOS renamex_np(RENAME_EXCL)), and otherwise fails closed without exposing a partial destination. Existing original/snapshot files remain unchanged. After the first successful Save As, ordinary save semantics resume.

The same full Project is used for manual and recovery serialization, including graph-embedded Bake values. Once #1062's independent scene is added to Project and its existing codec, the integration must verify recovery of the complete scene, not a separate undocumented sidecar.

## Verification

Added tests in persistence.rs, app.rs and tests/recovery_safety.rs:

- Inject StorageFull after partial staging write; verify original and snapshot bytes and no partial destination.
- Process exit after staging sync but before publication.
- Destination created after staging; two independent subprocesses competing for one path.
- Corrupt latest/fallback retention, failed replacement, valid replacement and subsequent unchanged save; ordinary storage failure does not rotate.
- A baked point survives recovery and normal copy; fixed leap-day timestamp and stale-marker fixture.
- Unix symlink destination/candidate rejection.
- Editor recovery rejects corrupt source without mutation, opens valid source as a separate dirty document, rejects existing target and source, then saves a new copy.

Existing tests from #246/#467 cover manual and autosave previous-generation retention, staging failure, symlink and read-only destinations, and legacy slots.

Run from the exact PR head or merge-candidate SHA:

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --locked --test recovery_safety
```

Local toolchain absent and git network unavailable; none of the Rust commands or real hardware tests were executed here. Draft PR until Check Linux/Windows is green. Existing ordinary save paths are not a cross-process compare-and-swap; concurrent ordinary manual updates to the same project remain a separate unresolved condition. Directory fsync is best effort on Unix and is not implemented for Windows; physical power-loss and filesystem durability are not proven by process-exit injection. The symlink check is not a security boundary against hostile concurrent filesystem substitution. Repeated recovery/old abandoned staging files remain on disk intentionally; no destructive cleanup policy. The original recovery candidate stays available after saving a recovered copy. The current startup policy for an explicit project argument is unchanged.

#1055 remains open until independent CAD integration and the remaining acceptance tests are verified.

## Follow-up: checksummed recovery and inspection

The previous head `513fd1092e0f40dc644c600def0d2c67ef3dea04` failed Linux rustfmt (Check run 47836794291); the remaining stages and Windows job were skipped. Corrected the reported formatting differences and extended the same draft.

New session directories use the `recovery-checksum-v1-` prefix and require a bounded FNV-1a 64-bit sidecar for each published generation. Ordinary .morph bytes and legacy slots remain readable. Before payload publication, the atomically replaced sidecar records the current and pending digest; a process interruption between metadata and payload publication can still validate the old payload. Sidecars are removed only with their session's successful manual-save cleanup. A syntactically valid but altered checkpoint, missing checksum in a new slot, or invalid checksum record cannot be opened through recovery. Damaged generations are retained, and a successful replacement slot is adopted only after publication. FNV-1a is an accidental-corruption checksum, not authentication; the transitional record accepts two digests and does not detect rollback to the exact previously accepted bytes. The two generation renames are still not one filesystem transaction, and power-loss durability on Windows is unverified.

An explicit inspection button verifies and compares a candidate with its same-session other generation (top-level node additions/removals/changes and whole-project comparison); it does not guess the original project path. Legacy snapshots without a same-session sibling have no diff. No per-frame decoding. Added 128 successive checkpoint/unchanged-save iterations, valid-JSON corruption, missing metadata and interrupted checksum-publication regressions. This is a bounded repeated-save test, not a measured multi-hour GUI soak. Actual Windows tests, real disk exhaustion, hard power loss, independent CAD scene recovery, and comparison with the original source document remain acceptance blockers. No claim of green CI until the exact new SHA has completed.

### Fault-boundary follow-up

The same autosave implementation now exposes private write/publication callbacks used by tests. A partial write returns injected StorageFull and asserts the exact four existing files (both payloads and both checksums) remain unchanged, then retries successfully. A subprocess exits with code 73 after checksum/fallback publication but before latest-payload rename; the old latest remains readable, the original manual file is unchanged, and an abandoned temporary file is excluded from recovery discovery. As before, an interrupted backup rotation can leave both published generations equal to the last good autosave; retention of the oldest distinct generation at this boundary is not guaranteed. These are process-level injections, not physical disk-full/power-loss evidence. Added an independent FNV-1a reference vector and damaged-fallback preservation regression. The whole-file difference label now compares exact verified bytes, including differences not represented by top-level node counts.

### 2026-12-08 follow-up audit

- Integrated main `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5` into the existing draft (no duplicate PR), preserving #1011's close of an unaccepted 3DM export picker during recovery.
- Exact previous PR head `2b60274d41c91e090dc50f05fca27f91a2b7712e`: Check run 47843865118 failed at Linux rustfmt; check, strict Clippy, tests and Windows were skipped. Corrected all five reported formatting hunks. The new head still needs a fresh CI run.
- Fixed the unchanged-autosave fast path: a damaged previous generation can no longer remain hidden just because the current project has no new edits. Rotate only after the new snapshot is published; preserve both old payloads and their checksum evidence. This adds a fallback integrity read on unchanged snapshots when the fallback exists.
- Added independent regression tests for a corrupt fallback with no intervening edit and two interleaved document sessions (save, rotate, clear) with byte-exact preservation of the other session and original file. The latter is deterministic interleaving, not a real concurrent GUI test.
- Ordinary codec, history and manual-save contracts remain unchanged. Actual disk exhaustion, power loss, Windows GUI, retention of the oldest distinct generation across a mid-publication crash, and independent CAD scene integration remain unverified or unresolved. Local Rust toolchain and direct git network are unavailable.
