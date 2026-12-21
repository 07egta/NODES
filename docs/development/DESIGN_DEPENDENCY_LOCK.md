# 設計グラフ依存ロック v1 (#1354 / #1056)

## Scope
Existing #1077 (external reference reload/manifest), #1092 (block instances),
#1145 (part catalog and document workspace), and #1143 (offline package
marketplace) own their runtime stores. This module does not duplicate them.
It adds a standalone explicit preflight on main, with no dependency on any
unmerged branch. Consumers must supply stable IDs, paths and dependency edges
from their stores; automatic discovery, GUI integration, and applying settings
to the evaluator are not implemented.

- `DependencyLock::capture(project, context, specs)`: validate the declared DAG,
  read the actual project and dependencies, verify package metadata using the
  existing data-only package codec and record SHA-256 of exact file bytes.
- `save_for_project` uses the existing atomic auxiliary-file writer for
  `作品.morph.nodeslock`. The v1 .morph codec and project bytes are not changed.
- `load_optional`: missing lock is None (unlocked legacy project, not verified).
  Corrupt/unknown lock schemas are errors, not a silent fallback; explicit
  publishing also refuses to overwrite an unrecognized existing sidecar.
- `verify(project, actual_context)`: inspect every declared dependency, reporting
  changed bytes, missing files, path escape, alias, size limit, invalid package,
  exact package version mismatch, project or execution-context mismatch.
  No import, evaluation, network, package selection or implicit writes.
- `relink`: explicitly supply an ID-to-new-relative-path map; full preflight must
  succeed before replacing the in-memory lock. Digest pins remain unchanged.
  Moving a whole folder needs no relink. Shared instances refer to a single ID;
  a diamond is legal, cycles, duplicate edges and missing IDs are not.
- To migrate to new data/versions, explicitly capture a new lock and publish it
  after review. Never replace an existing lock during verification. Preserve the
  original project, lock and exact dependency files separately for archival use.

## Contract and limitations
Paths are relative to the containing project directory using forward slashes;
absolute paths, parent traversal, device paths, case-insensitive duplicate
spellings and canonical paths outside the root are rejected. Diagnostics do
not include absolute paths or file contents. IDs and node-version labels are
caller-supplied metadata; do not put secrets in them. Same canonical file under
multiple IDs is refused; project symlinks are refused; hard-link aliases and OS-specific Unicode identity
are not comprehensively detected. This is not an adversarial filesystem sandbox:
concurrent rename/symlink races and same-size in-place edits during a read may
evade metadata checks. Verification is a snapshot, not a reservation; consumers
must use verified bytes or recheck before use. There is no automatic search for
a missing file or adoption of changed bytes.

The entire .morph file is pinned byte-for-byte, including graph parameters and
node seeds as serialized. Even a view-only save may invalidate the lock. Unit,
global seed, compute mode, worker count, build revision and node versions are
explicit caller declarations, not automatically extracted or applied. Unknown
units/compute can be marked unspecified; None means no global seed or worker
count recorded. A clean preflight cannot prove semantic completeness of the
declarations or cross-platform floating-point reproducibility. Package files
are decoded without evaluation; Part/ExternalData are opaque byte pins, not
geometry validation. Nested manifests are not recursively discovered. No
bundled copies are created, and two-file atomicity is not claimed.

Bounds: 4 MiB lock, 1024 entries, 8192 edges, 64 MiB external file, 256 MiB total
bytes per operation; existing tighter bounds apply to native projects/packages.
Uses the same already-locked sha2 dependency/version and exact root declaration
as #1143; coordinate identical Cargo changes when integrating, no new lock
package. No signature or publisher authenticity claim.

## Verification
`cargo test --locked --test dependency_lock_tests` and
`cargo test --locked --lib dependency_lock::tests` cover relocation with Japanese
paths, missing and same-size changed data, atomic relink refusal, legacy load,
exact SHA-256 oracle, cycle/diamond/self-reference, package version changes,
context and project changes, unsupported lock format, oversized inputs,
invalid-sidecar preservation, conflicting package bytes and Unix symlink aliases.
The normal Check workflow runs formatting, locked check, strict Clippy and all
targets on Linux and then tests/build on Windows. This environment lacks local
Rust tools and direct Git DNS, so tests are authored but not locally executed.
No GUI, Windows real-machine, automatic dependency enumeration, archive or
cross-platform determinism claim. Do not close either issue solely for this PR.
