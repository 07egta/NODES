# Desktop project save filesystem acceptance

Base inspected: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

This test-only change exercises the current `NodesApp::save(false)` and
`NodesApp::save_to` entry points against actual temporary filesystem objects.
It does not implement a new dirty/savepoint model, toast presentation, codec,
recovery algorithm, or generic failure-injection framework.

| Case | Actual fault | Required result |
| --- | --- | --- |
| Missing old save directory | Move the opened project's directory away | Save fails; moved original unchanged; no directory recreated |
| Unwritable Save As folder | Unix 0555 / Windows deny FILE_ADD_FILE | OS creation probe denied; no new file; original unchanged |
| Access denied for previous contents | Unix 0200 / Windows deny FILE_READ_DATA | OS read probe denied; original not replaced; staging cleaned |
| Windows sharing violation | Open destination with FILE_SHARE_READ only | Backup read allowed; replacement fails; original intact |

Every case checks the actual application return value and error notification,
unchanged project (including edited graph), active path, dirty state, undo
availability, autosave time, recovery bytes, and a successful retry after
lifting the fault. The retry must persist the edited document and clear its
own recovery slot. Existing-path retry also verifies the previous-byte backup.

Run:

```sh
cargo fmt --all -- --check
cargo test --locked --bin NODES project_save_fs_tests -- --nocapture
cargo test --locked --test persistence_tests
```

Run Unix permission tests as a non-privileged account. They deliberately
fail rather than report success if the OS probe does not demonstrate denial.
Windows ACL tests require an ACL-capable filesystem (NTFS) and working
`whoami.exe` / `icacls.exe`. ACL changes are restricted to newly created
scratch objects and the explicit deny is removed before checking/retrying.
On Windows a directory's READONLY attribute is not a write-access restriction;
the fixture uses a real deny ACL instead. POSIX advisory locks do not imply
Windows sharing semantics, so that case is Windows-only.

The existing implementation rotates the previous-byte backup before the
final replacement rename. A sharing violation can therefore leave a rotated
backup even though the main document is unchanged; the test does not claim a
two-file transaction. The existing success notification is inspected at its
application-state boundary, not through a physical Windows GUI screenshot.
No profile settings, actual user projects or external folders are modified;
the app constructor may read ordinary settings, and no update frame is run.

Related work: #467 (merged staging/backup safety), #1561 (fault injection
including read-only *file*), #1590 (savepoint/dirty and missing Save As
destination), #1666 (unsaved presentation). The new cases cover different
filesystem faults on the live desktop save path; no dependency on any draft.

CI: the existing Check workflow runs all targets on Linux and Windows,
with Windows depending on Linux. PR checks can run on a synthetic merge SHA;
compare its tree to the actual candidate before treating the result as
exact-head evidence. Local compilation and physical Windows testing are not
claimed.
