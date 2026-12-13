# 手動バックアップ (2026-12-08)

Base: b6e148016e1a7a6c5827b76f21647addb8bc2685. File > バックアップを作成.
Native v1 only. Use existing bounded normal-copy encoder and typed-editor
no-replace publisher. Neither codec nor the staging algorithm changes.
No dependencies or autosave/recovery storage changes.

- Default filename: backup-<Unix milliseconds>-<bounded project name>.morph.
  Existing picker permits another folder and filename. Existing names
  never offer overwrite; choose a new name. Final hard-link publication
  independently rejects races and occupied paths.
- Success leaves active path, dirty flag, history and recovery state intact.
  A valid focused G-code text draft is committed using the existing edit
  helper at acceptance, not on cancellation; these edits are included.
  Backup is not Save or Save As.
- Missing parent, invalid project, destination collision and ordinary
  source path aliases fail without replacing an existing document.
  Managed rotation directories (.nodes-backups), the legacy recovery
  filename and known recovery slot destinations are refused even if
  the selected destination does not exist.
  Temporary directory cleanup uses the existing publisher. Unsupported
  hard links (including some removable/network file systems) fail safely
  without a direct-write fallback. A process crash may leave an unpublished
  stage; no crash-recovery subsystem is changed.
- This is a project snapshot, not packaging of external references.
  Existing serialized relative references are unchanged; a different
  destination folder can require resolving relative assets again.

## Tests

Run: cargo test --locked --bin NODES manual_backup -- --nocapture

Eight dedicated fixtures exercise app state, picker acceptance, collision and cancellation,
source/recovery bytes, untitled/invalid projects, missing source alias,
document replacement, and deterministic competing-file publication.
Standard Check runs fmt, check, Clippy and all targets on Linux/Windows.
Manual Windows check: edit a file, select File > Backup, change folder,
create, reopen copy separately; repeat with the same filename and cancel;
verify Save still refers to the original. Check NTFS and an unsupported
destination. Native GUI and actual disk-full failure are not verified.

Overlap: #1590 savepoint/dirty, #1693/#1698/#1703 normal Save failures,
#1146/#1475 recovery, #1118/#1526 codec and streaming. Concurrent #1832
Save Project Copy allows an explicitly confirmed replacement and rotates
the destination's previous revision. Manual Backup instead refuses any
replacement; integrate the two menu/dispatcher/picker changes and reuse
the source-path guard when compatible. #1830 owns competing departure
modal semantics, #1833 owns read-only Save routing; preserve them.
This branch does not implement Save Copy or replace those PRs.
Local Cargo/rustfmt absent; direct
git DNS unavailable. CI must establish the exact head; draft only.
