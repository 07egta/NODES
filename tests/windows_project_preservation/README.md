# Windows project preservation — independent regression

Pinned main: `81d759c0149ca1969e0fa13d98c2c6f274322ab2`. P0 data preservation; Draft only. Reviewed #1446 (artifact lifecycle), #1688 (settings/shortcut upgrade), #1116 (channel/agent packaging), #1900 (portable profile). Existing tests do not cover an edited, manifest-owned example or the legacy same-location reinstall. Limit changes to these two paths and dedicated fixtures; no new installer or product storage changes.

- Legacy: preserve already-present files under distribution/examples during reinstall; app files remain replaceable.
- Candidate: distinguish original packaged .morph bytes from user-edited examples; retain changed or unreadable samples. Existing unknown-file and side-by-side policy remains.
- Disposable Windows hosted runner only, with synthetic payloads; do not run on normal PCs. No GUI or actual NODES executable validation.
- Portable ZIP: ordinary extraction has no uninstall process; deleting the entire extraction directory or overwriting files manually is not protected. Use a separate project directory.

Verification pending; do not merge.
