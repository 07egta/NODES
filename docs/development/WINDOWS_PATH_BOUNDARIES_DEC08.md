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

## Implemented fixtures

- `src/file_picker.rs`: Windows-only lexical refusal before metadata probes for DOS reserved names (including extension, case variants and superscript COM/LPT digits), trailing space/dot aliases and device namespaces. Valid ordinary, drive/UNC and verbatim disk/UNC paths remain unchanged. Generic verbatim device/volume namespaces are intentionally outside the picker contract. No IME or focus logic modified. Lexical device strings are never opened or written.
- Picker tests exercise real choose/navigation and a nested path above 260 UTF-16 units, selecting project, material and output paths with Japanese, emoji and internal spaces.
- `tests/cli_workflows.rs`: project save/load and manual-save backup byte equality, real CLI validate/export, native material import and geometry counts at short and long paths; Windows ACL deny on a newly owned child with nonrecursive restoration and direct PermissionDenied witness, read access, refused project/output writes, unchanged originals, no extra files.
- The fixture denies only create-file/create-directory rights on the child itself; the Windows directory read-only attribute alone does not enforce write denial. No registry changes, global ACL edits, or real DOS-device I/O.

Reproduce (repository toolchain, Windows PowerShell):

```powershell
cargo test --locked --bin NODES windows_picker -- --nocapture
cargo test --locked --bin NODES windows_reserved_path_components -- --nocapture
cargo test --locked --test cli_workflows unicode_space_and_long_paths -- --nocapture
cargo test --locked --test cli_workflows windows_acl_denied_directory -- --nocapture
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

The standard Check workflow covers all targets; PR checkout may be the GitHub merge commit rather than the head, so record both separately. Not yet compiled or run locally. Real Windows desktop interactions, installed application, Explorer/IME, redirected/cloud/network directories, long-path policy variations, non-UTF-16-scalar names, direct CLI/API reserved-name refusal, and differing enterprise ACLs remain unverified. No claim of complete Windows compatibility. Main advanced to `39a49a01740f62022fed8f6f38c7adec25cd4f83` during opening; the observed delta changed only math node sources/tests, not this scope.

## 2026-12-09 follow-up

Reuse #1580 instead of creating a competing draft. Starting main `81d759c0149ca1969e0fa13d98c2c6f274322ab2`; the original main/base blobs of both edited Rust files were byte-identical, and this audit document was absent on both. The existing branch is advanced non-forcefully using a two-parent commit based on the inspected main tree; no changes to main. Prior exact-head push [Check 48038103303](https://github.com/07egta/NODES/actions/runs/48038103303) and PR [Check 48038035404](https://github.com/07egta/NODES/actions/runs/48038035404) both failed at rustfmt in the added Windows reserved-name condition; Windows and all tests were skipped. The logged formatting correction is applied. The original positive picker/project/CLI test names now also contain full-width punctuation and space.

The new independent `tests/windows_path_format_matrix.rs` uses ordinary and nested >260 UTF-16-unit Unicode paths (on Windows), actual public mesh export/import (ASCII STL, OBJ, 3MF, 3DM), export-only PLY, STEP/STP/IGES/IGS graph export and import, planar 3DM B-rep, GHX inspection/conversion and G-code output. It compares geometry/counts, literal distinct filenames, sizes, original source bytes and generated output. PLY and G-code are tested only in their supported direction. Native .morph persistence, binary STL and real CLI validate/export remain in the original tests. Not a claim of unsupported binary GH, all CAD features, network/UNC real file operations, policy-specific long path behavior or physical printer/GUI verification. No new codec, IME, dependency, workflow or production geometry edits.

Additional command: `cargo test --locked --test windows_path_format_matrix -- --nocapture`. This container lacks Rust; local compile/fmt/runtime verification remains unavailable. See the PR for current SHA-specific CI results.
