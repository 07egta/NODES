# Windows project preservation — independent regression

Pinned main: `81d759c0149ca1969e0fa13d98c2c6f274322ab2`. P0 data preservation; Draft only. Reviewed #1446 (artifact lifecycle), #1688 (settings/shortcut upgrade), #1116 (channel/agent packaging), #1900 (portable profile). Existing tests do not cover an edited, manifest-owned example or the legacy same-location reinstall. No new installer, product storage, GUI, persistence schema or runtime dependencies.

| Area | Legacy | Candidate |
| --- | --- | --- |
| App files | Replace on reinstall; remove on uninstall | Isolated build ID; remove exact owned files |
| Settings/recovery | %LOCALAPPDATA%\\NODES untouched | Same |
| User project outside app / non-payload project inside install | Preserve | Preserve |
| Already present bundled example | Never overwrite on reinstall; retain distribution directory on uninstall | Remove only if byte-identical to embedded original; retain changed or unreadable files |
| Reinstall after uninstall | Existing samples retained; new samples added | Clean slot reinstalls; occupied slot refuses (move retained works to a project folder before retry) |

The candidate comparator does not use timestamps; it compares sizes and bytes, including NUL, and requires EOF. It avoids replacing or deleting changed examples. Original sample bytes are embedded in the existing uninstaller; no third-party hashing command/runtime. Only the `examples/*.morph` owned payload path (including nested files) gets this policy. An unchanged sample is not a user edit. Distribution assets outside that policy remain owned; ZIP extraction has no uninstall process, and manual removal/overwrite of a portable directory cannot be protected. Save independent copies outside the installation directory.

## Dedicated CI

The new workflow checks out the exact PR head, runs generator self-tests on Linux, and separately compiles each existing installer on a disposable Windows hosted runner with small synthetic files and the preinstalled NSIS. It refuses preexisting data/registrations and uses no NODES executable (the payload is deliberately non-executable). Do not invoke on a regular PC. SHA-256 snapshots are checked after each install/reinstall/uninstall. Test cases: same-length changed bytes, length change, empty-to-nonempty, missing/unchanged sample, Japanese/space names, nested unowned .morphpart, external .morph/.morphpart, settings/recovery, other build and clean slot. Legacy version markers test replacement of app bytes; candidate uses two IDs from the same source, not distinct app versions. Uninstaller is copied to scratch and launched with _?= so actual exit code can be checked.

Not verified by this fixture: GUI save/reopen, real executable build, actual Windows 11 standard-user machine, locked/reparse-point files, concurrent writes (close NODES), interrupted install, existing old uninstaller binaries, and true differing product versions. No proof for arbitrary files manually renamed to exact binary/owned non-project paths. No automatic cleanup of retained projects. When #1116 is integrated, reconcile the shared packaging helper's prepare signature and same-file disjoint legacy edit; no dependency on that unmerged PR.
