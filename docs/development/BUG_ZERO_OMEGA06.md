# BUG ZERO Ω06 — Project persistence and recovery

## Changes

- Project schema stays at v1. Enable serde_json's float_roundtrip parser to preserve finite f64 parameter bits, including signed zero.
- Manual desktop saves keep one prior validated version at `.nodes-backups/<original filename>/previous.morph`, beside the destination. Open it normally or copy it to a new path. A broken, unsupported, non-regular or read-only destination is not overwritten by the new manual-save path; choose a new filename instead. Backup failure prevents the replacement.
- Atomic writers reject read-only and non-regular targets before staging and again before rename. Existing symlink destinations are rejected rather than replaced.
- Automatic recovery snapshots are isolated per editing session/document, in unique directories beside the old `recovery.morph` location. Old recovery files remain discoverable. Startup lists complete snapshots newest first; corrupt snapshots cannot replace the currently open project.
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
