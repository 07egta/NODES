# BUG ZERO Ω06 — Project persistence and recovery

## Changes

- Project schema stays at v1. Enable serde_json's float_roundtrip parser to preserve finite f64 parameter bits, including signed zero.
- Manual desktop saves keep one prior validated version at `.nodes-backups/<original filename>/previous.morph`, beside the destination. Open it normally or copy it to a new path. A broken, unsupported, non-regular or read-only destination is not overwritten by the new manual-save path; choose a new filename instead. Backup failure prevents the replacement.
- Atomic writers reject read-only and non-regular targets before staging and again before rename. Existing symlink destinations are rejected rather than replaced.
- Automatic recovery snapshots are isolated per editing session/document, in unique directories beside the old `recovery.morph` location. Old recovery files remain discoverable. Startup lists complete snapshots newest first; corrupt snapshots cannot replace the currently open project.
- Recovery discovery is bounded (at most 64 newest candidates and 4096 examined directory entries). Startup uses non-strict discovery and keeps the newest candidates with a partial-scan flag when a limit is reached; strict listing returns an error instead of a truncated list.
- A successful manual save clears only its own recovery slot. Switching documents or dismissing recovery keeps other snapshots. Old or foreign slots are deliberately not removed automatically (another instance may still own one); they can be inspected and manually removed when no longer needed.
- Loading a saved project or recovering a snapshot no longer automatically resets its saved canvas pan/zoom. New templates and screenshot mode retain fit behavior.

## Verification

Add regression tests for exact parameter roundtrip, Japanese filenames, saved wires and view, backup failure, corrupt destinations, read-only files, symlinks (Unix), isolated recovery slots, legacy recovery, and corrupt recovery isolation.

Run `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --all-targets --locked` on Linux and Windows. The existing Check workflow runs these checks (formatting and Clippy on Linux).

## Limitations / follow-up

- This is not a cross-process file lock or transactional filesystem. Concurrent manual writers can still race; the last successful rename wins. Separate recovery slots prevent autosave collisions, not concurrent manual editing of the same destination.
- Crash/power-loss testing on actual Windows filesystems, physical disk-full injection, GUI restart automation and third-party mesh format roundtrips have not been executed here.
- Recovery snapshots intentionally accumulate when left unsaved or restored from a previous session. No foreign snapshot is deleted automatically. A recovery-management UI, storage quota and explicit archival controls remain future work.
- The existing size limit and v1 legacy input normalization are unchanged. No unsupported new schema is introduced.

## OPEN SOURCE EVOLUTION Ω18 — continuation

Preserve the existing v1 JSON format and 8 MiB serialized size limit. The graph limit
is 16,384 nodes. This increment introduces no new dependencies or schema migration.

- Each recovery slot keeps its last validated prior checkpoint in `previous.morph`.
  Startup discovers both published snapshots, never staging files. Identical projects
  skip the rewrite and preserve the fallback. If the current checkpoint is corrupt,
  preserve its bytes and the fallback; report failure rather than silently discarding data.
- Recovery cleanup removes only the two named checkpoints in the current slot.
  Unpublished temporary files and other sessions' directories are not recursively removed.
- Test injected storage failure after a partial staging write, and abrupt process exit
  after staging sync but before rename. These are distinct from a physical power cut.
- Add a 10,000-node synthetic graph roundtrip and informational timing baseline.
  Run `cargo test --locked --test persistence_tests project_10000_nodes_persistence_baseline -- --nocapture`
  to report serialized bytes, save and load milliseconds. For production comparisons
  repeat with `--release` before `--test`, include manual-backup and wired graphs,
  and record the OS, filesystem, storage hardware, warm/cold cache and percentiles.
  No measured results are claimed until the actual test executes.

### Dependency evaluation

| Candidate | Appropriate role | Decision |
| --- | --- | --- |
| [Serde](https://github.com/serde-rs/serde) / serde_json | Portable public project encoding | Retain v1 and float roundtrip |
| [redb](https://github.com/cberner/redb) | ACID copy-on-write transactional sidecar history | Evaluate as optional future journal, not a public file replacement |
| [BLAKE3](https://github.com/BLAKE3-team/BLAKE3) | Content-addressed immutable blobs and accidental corruption checks | Adopt only when blob store is introduced; verify both hash and size on load |
| [rkyv](https://github.com/rkyv/rkyv) | Fast validated access to local binary cache | Defer until profiling; version and validate cache, rebuild when invalid |
| [zstd-rs](https://github.com/gyscos/zstd-rs) | Streaming compression | Defer; cap decompressed bytes and expansion, verify Rust-only/MSRV and platform requirements before selection |

### Next storage architecture (not implemented)

Keep manual export as portable v1 JSON. A separate optional transactional store can
contain a versioned manifest mapping document IDs and revision IDs to immutable
content-addressed chunks. Insert and verify all chunks before committing a revision
and its head pointer in one transaction. Use explicit branch parent IDs, retain
bounded checkpoints, and garbage collect only unreferenced chunks after committed
roots have been checked. Prefer stable IDs and canonical encoding including numeric
bits; never trust hash equality as proof of user identity or authenticity. Bind cache
keys to project schema and application/kernel versions; caches are disposable.
Keep external references relative to the original project root where possible,
validate paths, and request missing sources rather than overwriting the project.
Thumbnails and derived geometry belong in optional caches. Introduce partial
loading only with an indexed format and bounded validation; v1 remains fully readable.

Still outstanding: cross-process write arbitration, real disk-full and power-loss
testing, persisted/branching undo, transactional delta history, deduplication,
compression, partial loading, external-reference handling, thumbnails, repair UX,
and representative wired/geometry-heavy benchmark results. No claim of full
transactional durability or industrial recovery is made.
