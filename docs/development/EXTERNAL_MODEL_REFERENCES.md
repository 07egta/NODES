# External model references (Refs #1056)

This runtime API owns read-only external geometry snapshots independently from
the local graph and editable CAD objects. No changes to block definitions,
layer management, parsers, cloud sync, project schema or graph evaluation.

## Usage

```rust
use nodes::external_references::{ReferenceMode, ReferenceState, ReferenceStore};
use std::path::PathBuf;

let host = std::path::absolute("project/main.morph")?;
let mut refs = ReferenceStore::new(host)?;
let id = refs.attach(None, PathBuf::from("parts/frame.step"), ReferenceMode::ExactBrep)?;
if refs.poll(id)? != ReferenceState::Current {
    refs.reload(id, &|| false)?;
}
let linked = refs.get(id).and_then(|link| link.current());
// linked is a borrowed immutable Arc snapshot. A local edit must be an
// independent copy, not a mutable reference to a linked object.
# Ok::<(), Box<dyn std::error::Error>>(())
```

The caller supplies an absolute host document path. Relative links are resolved
against that document's canonical parent, not the process working directory.
Nested links use their containing source's canonical parent. A child can be
attached with `Some(parent_id)`; these are explicit runtime declarations, not
dependencies extracted from the foreign format. The original path text and
reference ID are preserved on relink. `rebase_host` changes the host location
after Save As or directory moves and polls existing links.

- `Mesh`: existing bounded STL/OBJ/3MF/3DM mesh import.
- `ExactBrep`: existing STEP/STP, IGES/IGS B-rep import and the existing
  planar 3DM B-rep scene parser. Reject reported partial imports; never fall
  back to a mesh. Existing format limitations still apply (e.g. 3DM curved
  bodies, placement and mixed object support).
- `current` returns a snapshot only if the last poll or reload reported
  current. `last_good` is a retained preview that may be stale; the caller
  must label it accordingly. Reload always reads the file, even if metadata
  has not changed. Failures, cancellation and source changes during import
  never replace the last good snapshot or mutate local editable objects.
- `poll_all` resolves metadata only; it does not parse. Polling compares
  canonical path, byte count and modification time. Same-size writes
  preserving timestamps and changes between observations are not guaranteed
  to be detected; explicitly reload when necessary. No OS watcher is installed.
- `last_reload_error` retains the most recent failed attempt until successful
  reload or relink. The current source state and the last failure are separate.
- Canonical ancestor paths detect direct and nested cycles, including symlink
  aliases and a not-yet-saved host when its parent is resolvable. Missing
  ancestors prevent deeper resolution until restored. Hard-link identity
  and dependencies not supplied by the caller are not inferred.
- Limits: 512 registered links, 32 reference levels, existing per-file byte
  and parser limits, and the existing aggregate geometry weight limit applied
  to retained preview vertices and triangles. This is not a bound on native
  kernel memory, temporary parse allocation or snapshots retained by callers.
  Separate links are not automatically deduplicated; Arc allows sharing the
  same successful snapshot with multiple readers.

## Scope and follow-up

No automatic opening/evaluation of foreign native graphs. No external reference
path is exposed to Graph API execution. The API is session-level; a native
document can integrate it in the future without interpreting unrelated
format extensions. UI/viewport placement and provenance display, project
serialization of links, automatic nested link discovery, OS watchers and
native project graph references are not implemented by this PR. Do not claim
complete Rhino Worksession equivalence or close #1056 on this change alone.

## Verification

Regression cases in `tests/import_tests.rs` exercise real OBJ edits, relative
paths, missing/invalid file recovery, cancellation, concurrent changes,
independent local copies, nested/canonical cycles, relocation, depth limit,
explicit exact mode and an existing STEP fixture. The Unix-only symlink test
does not require administrator privileges on Windows. No local Rust toolchain
is available in this session. Run committed-source fmt/check/strict Clippy/test
on Linux and Windows before integration.

## Atomic topology edits
Parent relink and host rebase now reject any currently resolvable cycle before publishing the changed path or refreshing link states. Two regression tests preserve the old path resolution, status and Arc snapshot on rejected edits. Missing paths remain diagnostic entries; a later poll/reload must detect cycles introduced by external filesystem changes. Tests are authored, not locally executed. No automatic geometry reload or writes.

## Portable declaration manifest (separate from native .morph)
`manifest_json` and `from_manifest` preserve versioned link IDs, parent IDs, link paths, mode and the next-ID counter without serializing geometry, snapshots, transient errors or the host path. Restore validates declared parent existence, cycles, duplicate IDs, depth and limits, then leaves all links Unloaded; no referenced file is probed or imported until an explicit call. The caller supplies the new absolute host path and separately chooses a manifest destination. Relative links survive directory moves on the same platform; no cross-platform path separator conversion or hard-link identity guarantee. Absolute links remain absolute. Limits: 4 MiB manifest, 4096 bytes per path. Missing sources are permitted; canonical file-alias cycles are diagnosed only during explicit resolution. Two added tests cover manifest round-trip/relocation/missing/reload/ID non-reuse and malformed parent graphs. The native project codec is unchanged. No automatic geometry writes or network fetches.
