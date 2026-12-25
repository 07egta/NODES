# Windows runtime: standard-user acceptance

Scope: runtime write locations and failure handling, not installation, upgrade,
uninstall, GPU backend, file codec, recovery implementation or ACL management.
Base inspected: b6e148016e1a7a6c5827b76f21647addb8bc2685.
Existing PRs #1446 (artifact lifecycle), #1588 (offline smoke), #870
(startup diagnostics), #1202 (settings read warnings) and #1116
(distribution) retain those responsibilities. This is independent of their
unmerged changes; only the profile path resolution and dedicated test change.

## Source audit

| Operation | Existing runtime location / behavior |
| --- | --- |
| Settings and favorites | LOCALAPPDATA/NODES/settings.txt and favorites.json, not the app folder |
| Recovery | Same profile; unique session directory and atomic writes |
| Startup error log | Sibling of settings; best effort |
| Normal user save | Explicit project path; temporary sibling and .nodes-backups directory; existing file preserved on failure |
| Preview/evaluator cache | In memory (app preview_cache, engine BTreeMap, wgpu pipeline cache None); driver/OS caches are outside this source audit |
| Temporary file | Atomic save stages beside destination; OS temp may be used by tests or explicit output; no new system-wide cache |
| Startup-check / CLI output | Explicit output destinations; startup check canonicalizes its new report directory before setting child profile |

The previous Windows lookup accepted an empty or relative LOCALAPPDATA,
causing implicit settings/recovery writes to depend on the current directory.
Fail closed instead of falling back to the installation, current working
directory or another user's profile. An absolute but unwritable path must
still return the existing error. No elevation or ACL changes are requested.
This is not a sandbox: an explicitly supplied absolute path remains subject
to the OS's own ACLs.

## Automatic Windows fixture

From the exact checkout, run in PowerShell:

```powershell
git rev-parse HEAD
cargo test --locked --bin NODES3D app::windows_standard_user_runtime::windows_runtime_paths_and_io -- --exact --nocapture
```

The Windows-only test runs seven isolated child processes with fresh working
directories and private TEMP/TMP. Every child must exit successfully and
emit its case-specific receipt. Checks cover valid absolute, missing,
empty, relative, drive-relative, root-relative and blocked LOCALAPPDATA.
Settings and favorites, recovery, normal save/overwrite/readback, exact
backup bytes, read-only file rejection and temporary-file cleanup exercise
the existing production APIs. The working directories must remain empty.
The blocked profile is a regular file, not a real NTFS ACL denial.

Existing Check CI runs cargo test --all-targets --locked. Its hosted
Windows runner alone is not proof of a genuine standard-user token, a
fresh Windows 11 installation, or successful GUI operations. Do not label
the helper child (which is a no-op when run alone) as a test of permissions.
The parent is the test gate.

## Actual Windows 11 standard-user VM (manual, not CI)

Use a disposable VM with a new **local standard account**, not a filtered
administrator, and a candidate build from the exact tested SHA. Have the VM
administrator place the app and the GUI test executable in a read/execute-only
fixture directory (for example a dedicated folder under Program Files),
then log off. No admin password, elevation, ACL changes, or installation
operations are part of the following test. Do not run this on a real
profile containing user work.

1. Log into the standard account. Run the following in a normal PowerShell;
   record the output (redact user names when sharing).

```powershell
$groups = whoami /groups /fo csv /nh | Out-String
if ($LASTEXITCODE -ne 0 -or $groups -match 'S-1-5-32-544' -or
    $groups -notmatch 'S-1-16-8192') {
    throw 'Require an actual standard account with medium integrity'
}
whoami /user
$env:LOCALAPPDATA
$env:TEMP
```

2. Record the exact build/commit SHA and SHA-256 of NODES3D.exe and
   nodes-cli.exe. Confirm the controlled fixture directory cannot be
   written by this user (use a uniquely named disposable sentinel with
   CreateNew, never overwrite existing files; if creation succeeds, remove
   only that sentinel and mark the setup invalid). Record the app directory
   file list and hashes before and after the following operations.
3. Optionally build the GUI test binary on the development machine via
   cargo test --locked --bin NODES3D --no-run, copy the reported executable
   and needed runtime DLLs to the VM fixture directory, and run that
   executable with
   --exact app::windows_standard_user_runtime::windows_runtime_paths_and_io --nocapture
   from the read/execute-only directory. Confirm exit code 0.
4. Launch NODES3D.exe normally from that directory with the ordinary
   LOCALAPPDATA and TEMP of the fresh user. No UAC prompt or Run as
   administrator. Change theme, UI scale and a favorite; exit and
   restart. Verify persisted settings in LOCALAPPDATA/NODES and GUI
   readback. Record the preview during repeated edits (no new persistent
   NODES cache is claimed; observe driver caches separately).
5. Make an unsaved edit and wait at least 25 seconds; verify a recovery
   snapshot below LOCALAPPDATA/NODES. Save a new Japanese-named project
   in the user's writable Documents folder, edit and save again, verify
   the previous backup and reload the new project. Verify no staging
   .tmp files remain after successful save. The recovery slot may
   legitimately be cleared after successful manual save.
6. Try Save As to the controlled read/execute-only fixture directory,
   using a unique new filename. Expected: clear error, editable document
   retained, no elevation prompt, no file created; Save As to Documents
   must still work. Do not use existing real files as negative targets.
7. Close the app. Compare protected fixture inventory/hashes and check
   settings, recovery and explicit project output paths. Optionally use
   Process Monitor (observer configured separately by VM administrator)
   to record actual writes and denied paths, including driver caches.
   A GUI startup-check alone is not equivalent to this interaction test.

Record each row as PASS / FAIL / NOT RUN, token evidence, exact SHA,
Windows build, output paths, and any error or UAC prompt. Never interpret
CI cancellation, skipped steps or a filtered admin token as a pass.
