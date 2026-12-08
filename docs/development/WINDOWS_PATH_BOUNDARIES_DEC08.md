# Windows path boundary audit (2026-12-08)

Base: `29305e2b9b9015ac1143966cab004438eed03623`. Independent draft; no merge.
Scope: ordinary project open/save, asset selection/read and output destination
paths; not codecs, failure injection, IME, file associations, or distribution.

## Initial source inspection

- `src/file_picker.rs`: preserves a selected PathBuf, unwraps quoted absolute
  Explorer paths on Windows, checks task extension and existing files. At the
  inspected base it does not explicitly reject reserved device components
  before filesystem metadata queries.
- `src/persistence.rs`: uses Path and short sibling staging names; manual
  save checks regular-file/read-only destination metadata and writes backups.
- `src/import.rs`: accepts Unicode text from the asset node, checks a regular
  file and size, then reads using Path; no codec edits in this audit.
- `src/stl_export.rs`: Path-based output and sibling staging; split names
  are derived from the basename. Only existing APIs are exercised here.
- `src/bin/nodes-cli.rs`: OS-string command arguments and Path boundaries.

Coordination: #1323 changes picker focus, #1166/#952 add format selection;
their actual picker hunks were inspected and do not modify choose/location
validation. #1118/#1448/#1526 own persistence implementation; #949 owns
G-code validation, #1260 owns existing STL test isolation, #1440/#1446 own
external CLI/distribution tests, #1476 owns AI file operations. None are
dependencies. Reconcile the shared picker file during eventual integration.
Searches were targeted, not an exhaustive review of all open PRs.

## Verification plan

Use exclusively owned temporary directories and real application boundaries.
Japanese, emoji, internal spaces, long nested paths, reserved-name lexical
rejection, real Windows ACL write denial, and read-only attribute distinctions.
Run existing Check workflow; report exact head SHA and actual status, not
historical CI. No Windows physical device is available. Local environment
cannot resolve GitHub for cloning and has no Rust toolchain on PATH; no local
full build or Windows test has been executed.
