# Project save: real filesystem boundary fixtures

Pinned base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. Tests use the existing `NodesApp::save(false)` and `save_to` methods with real persistence, not a fake result or codec change. They exercise the save command boundary directly, not native picker interaction or same-frame edit tracking.

| Case | Mechanism | Expected |
| --- | --- | --- |
| Missing parent (both OSes) | Absent directory | Error notification; no implicit mkdir; unchanged edited project and original bytes; retry after mkdir |
| Nonwritable directory (Unix) | 0555 plus denied create probe | Error; unchanged edits; retry after restoring mode |
| Inaccessible directory (Unix) | 0000 plus denied create probe | Error; unchanged edits; retry after restoring mode |
| Nonwritable directory (Windows) | Current SID DACL deny FILE_ADD_FILE, explicit create probe | Error; unchanged edits; retry after removing deny |
| Existing project access denied (Windows) | Current SID DACL deny FILE_READ_DATA, explicit read probe | Error; unchanged bytes and edits; retry after removing deny |
| Locked destination (Windows) | Open handle denies DELETE, verified ERROR_SHARING_VIOLATION | Replacement fails; original remains intact; retry after closing handle |

Every case verifies the error flag and the absence of a success toast after failure, active project equality, dirty state, path, undo availability, autosave timestamp, no close permission, original bytes, staging cleanup, and a subsequent actual successful save/reload. Backup rotation before a failed final rename is not an atomic two-file transaction and is not asserted to roll back. Unix mode tests emit an explicit SKIP reason when elevated identity bypasses the mode bits; such a run is not permission-denial evidence. Windows directory read-only attributes alone do not enforce write denial; the real DACL is tested instead. ACL changes are restricted to unique temporary files/directories created by the test, never user paths; RAII removes the explicit deny before cleanup.

## Reproduce

From a checkout of the candidate SHA, use the existing Rust toolchain:

```sh
cargo fmt --all -- --check
cargo test --locked --all-targets save_filesystem_boundary_tests -- --nocapture
```

Use a normal unprivileged user on Unix and local NTFS with `whoami` and `icacls` available on Windows. No native window, real user's documents, elevated rights, or network are needed for the fixtures. For a manual Windows GUI check, open a **copy** of a project in a test directory, edit it, block a Save As destination or keep the destination open without FILE_SHARE_DELETE, attempt save, confirm the error toast and edits remain, remove the restriction, and retry to a valid destination. This manual check is not automated by these fixtures.

## Coordination

- #1590 owns saved-state/dirty/exit transitions and a missing-parent picker fixture; the missing-parent test here adds direct error-toast, staging cleanup and successful retry assertions, without changing its production logic.
- #1666 owns the unsaved indicator; #1653 owns toast presentation/queue. The test observes the base's existing toast error flag; if #1653 is integrated, adapt only that observation to its new queue API.
- Existing `tests/persistence_tests.rs` covers read-only destination **files**, blocked backups and staged byte failures. This suite targets actual desktop behavior with directory ACL/mode and Windows sharing failures.
- No persistence, codec, unsaved UI, history, recovery, or workflow changes. The only app.rs hunk registers the test module.
