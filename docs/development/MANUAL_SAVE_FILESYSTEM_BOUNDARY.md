# Manual project save: filesystem boundary audit

Base: b6e148016e1a7a6c5827b76f21647addb8bc2685 (main at start).

## Scope

Existing desktop manual Save/Save As calls NodesApp::save_to, which calls
persistence::save_with_backup. Only the test module registration and a new
test module are added. No product, dirty presentation, savepoint logic,
codec, recovery implementation, evaluator, dependencies or workflow changes.

Related PRs: #1590 owns dirty/savepoint/departure behavior (including a
missing-parent Save As case); #927 owns pending-action retry after failure;
#1666 owns unsaved indicator presentation; #1118/#1448 own tagged multi-port
persistence; #1146/#1475 own recovery safety; #1468 owns IPC/stale-save
coordination. This fixture uses the ordinary v1 desktop save boundary on
pinned main, without any of these candidates. The missing-parent test adds
explicit no-directory-creation, error-toast and recovery-slot assertions,
not a competing Save As/exit state machine. Existing persistence tests
already cover invalid content, read-only target files, and backup collisions.

## Real filesystem matrix

| Case | Effective precondition | Expected boundary |
| --- | --- | --- |
| Missing parent | Parent absent | Refuse without creating parent |
| Read-only directory | Unix 0555 or Windows current-SID deny WD/AD on scratch directory; probe verifies PermissionDenied | Staging creation fails |
| Access denied | Unix 0200 or Windows current-SID deny RD on scratch source file; probe verifies PermissionDenied | Backup read fails |
| Exclusive Windows lock | Share mode 0; second read returns sharing violation 32 | Existing file read fails |
| Windows no-delete-share lock | Share mode FILE_SHARE_READ only; second read succeeds | Final replacement fails |

All five scenarios use the actual private desktop save boundary with a
nonempty edited graph, control registration, history and a real isolated
recovery checkpoint. Check error notification rather than success, false
return, current path and dirty state, full edited Project, last autosave
clock, recoverable bytes, original bytes and absence of staging remnants.
After removing only the fixture's restriction, retry and decode the saved
document; check success notification and recovery cleanup. Only scratch
paths are modified. Permission probes deliberately fail the fixture if the
runner is elevated or otherwise bypasses the restriction. Windows directory
read-only attributes alone are not an access-control guarantee.

Known existing limitation: the backup may be rotated before a final rename
failure (e.g. the no-delete-share case), because the two publications are
not a single filesystem transaction. This test requires the current on-disk
document and editing session to survive, not an unchanged previous backup
generation. No behavior is changed. Concurrent unrelated writers, remote
filesystems, full disks, power loss and physical Windows GUI interactions
are out of scope.

## Reproduce

Run from a checkout of the actual candidate SHA, as a normal user:

    cargo test --locked --bin NODES manual_save_fs_boundary_tests -- --nocapture
    cargo fmt --all -- --check
    cargo check --all-targets --locked
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --all-targets --locked

Windows CI must execute both lock cases; Unix executes the three other
cases. Do not interpret the Unix pass as a Windows lock/ACL pass.
The existing Check workflow runs these tests with the full target suite.
A pull_request run may check a synthetic merge SHA rather than the exact
candidate SHA: record push run separately and compare checkout trees if
necessary. CI results are recorded in the draft PR, not assumed here.

Manual Windows 11 follow-up, on disposable test files only: create/save
a project and edit it; try Save As to a missing or ACL-protected scratch
directory; deny read to a scratch copy or hold it open without delete
sharing; confirm error toast, original bytes and editable graph; remove
the restriction and retry. Do not change permissions on user projects,
profile folders, system folders or arbitrary existing paths.
