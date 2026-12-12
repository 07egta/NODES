# External AI: scoped file operations (Issue #1035)

This is an independent, single-file CLI complement to Draft PR #1126's multi-candidate workflow. It does not change the workflow, native file codecs, Graph API authority, transport, GUI save, or the legacy commands. The host may expose only the `files` commands to a restricted AI client. Do not expose unrestricted shell or legacy CLI operations as the security boundary.

## Trusted launcher contract

The **user/host**, not the model, selects an existing absolute local workspace and sets `NODES_AI_WORKSPACE`. The host must remove inherited `NODES_AI_OVERWRITE` on every invocation, supplying it only after the user approves the exact existing destination filename for this invocation. Do not let the model choose environment variables, the executable or command prefix. The workspace must be dedicated, trusted, and exclusively managed by the host; serialize file operations and do not allow arbitrary concurrent OS writers. A hostile local process can race pathname checks or introduce hard links; this is not an OS sandbox or a cross-process compare-and-swap. Unix hard links and Windows reparse points are rejected; Windows hard-link detection is not implemented. Existing source directory ancestors are trusted by the host. Hard-link-capable local filesystem required for new publication. There is no non-atomic fallback.

PowerShell example (trusted operator, in an already-existing dedicated workspace):

```powershell
$env:NODES_AI_WORKSPACE = 'C:\NODES-workspace'
Remove-Item Env:NODES_AI_OVERWRITE -ErrorAction SilentlyContinue
nodes-cli files load '作品.morph'
nodes-cli files save '作品.morph' 'copy.morph'
nodes-cli files import 'part.step' 'imported.morph'
nodes-cli files export 'imported.morph' 'roundtrip.step'
# After the human explicitly approves replacement of copy.morph:
$env:NODES_AI_OVERWRITE = 'copy.morph'
try { nodes-cli files save '作品.morph' 'copy.morph' }
finally { Remove-Item Env:NODES_AI_OVERWRITE -ErrorAction SilentlyContinue }
```

| Command after `nodes-cli files` | Behavior |
|---|---|
| `load SOURCE.morph` | Bounded native decode and restricted graph validation; summary only, no evaluation |
| `create EDITS.json DEST.morph` | Existing Graph API v1 build and checked evaluation, then native save |
| `save SOURCE.morph DEST.morph` | Validated native copy, including metadata supported by existing codec |
| `apply SOURCE.morph EDITS.json DEST.morph` | Existing transactional edits and checked evaluation, then save |
| `import SOURCE DEST.morph` | STL/OBJ/3MF mesh; STEP/STP/IGES/IGS native bodies. Fixed Output nodes, no file-backed or executable nodes |
| `export SOURCE.morph DEST` | Explicit Mesh Outputs to STL/OBJ/3MF; native B-rep Outputs to STEP/STP/IGES/IGS; rejects mixed/incompatible output |

All operands are flat portable names. Absolute paths, traversal, UNC, ADS, reserved device aliases, trailing dot/space, links and special files are rejected. Japanese names work subject to the 200 UTF-8-byte cap. No implicit format conversion, no automatic export repair and no manufacturing certification. Import is geometry-only: source entity identity, assembly structure, material, colour and arbitrary attributes are **not** preserved. STL and OBJ are unitless and interpreted as mm; 3MF and exact exchange use existing codec unit conversion. Existing mesh codecs can weld or drop degenerate triangles; a successful geometry import is not a lossless import. STEP/IGES partial-body failures are rejected by the existing kernel bridge. 3DM, DXF, SVG, PLY, glTF and arbitrary external-path nodes are not exposed here. Fixed-value limits (1 MiB each, 4 MiB aggregate) still apply. No codec compatibility claim beyond what CI tests.

Each command returns the existing one-JSON CLI envelope (exit 0 success, exit 1 operational error, exit 2 usage error). Successful writes report relative filename, format, byte count, replacement status and project reload or geometry information. No absolute output path is returned. Errors include a structured code; in particular `overwrite_required`, `invalid_path`, `file_too_large`, `destination_changed`, `codec_failed`, `unsupported_geometry` and `output_size`. A failed request never intentionally deletes the prior destination. Snapshot an approved existing destination before expensive work; stage output in a private sibling directory; native save reloads and verifies project equality and parameter bits. New output is published by no-clobber hard link. Confirmed replacement checks the previous bytes and metadata again, then renames without removing the destination first. Existing files are not modified in place. Cleanup is best effort (a crash can leave a hidden staging directory). Parent directory flush is best effort on Unix; not a power-loss durability guarantee on all filesystems.

Limits: 1 MiB edit JSON, 8 MiB project, 64 MiB import/encoded output, 200,000 vertices and triangles per mesh export combined. Existing kernel bounds remain. Non-STL output size is checked after the existing codec produces its buffer/file; not a hard process-memory/disk quota. Graph evaluation has a cooperative 60 s limit; import and filesystem operations are not a hard time limit. The trusted launcher should supervise process lifetime independently.

## Verification

Run `cargo test --locked --test ai_files_cli` on Linux and Windows and the existing Check workflow (fmt/check/strict Clippy/all targets). The subprocess tests use actual isolated workspaces, Japanese filenames, native project create/load/copy, host-confirmation denial and acceptance, independent binary STL coordinate/record checks, closed tetrahedron 3MF decoding and rejection of open geometry, native STEP box volume/faces, format mismatch, corrupt input, oversized input, special paths, Unix links and read-only files. Unit fixtures additionally force a destination to appear or change after preflight and remove the staged file immediately before replacement. Actual Windows junction/locked-file behavior, concurrent hostile path replacement, external CAD interoperability and exact IGES geometry require separate verification. Do not consider this issue closed until exact-SHA CI and external host integration are verified.
