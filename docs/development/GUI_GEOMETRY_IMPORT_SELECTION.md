# GUI geometry import file selection (Draft, 2026-12-09)

## Scope

Pinned base: `b6e148016e1a7a6c5827b76f21647addb8bc2685`. The File menu now has three explicit paths to the existing importer nodes. It does not add a codec, modify import error details, or modify the export format chooser.

| Menu entry | Existing FileTask | NodeKind | File filter |
| --- | --- | --- | --- |
| Mesh (STL/OBJ/3MF/3DM) | ImportMesh | ImportMesh | from `nodes::import::format_of` |
| STEP / IGES | ImportStep | ExactStepImport | STEP, STP, IGES, IGS |
| Planar 3DM B-rep | Import3dmBrep | Exact3dmImport | 3DM |

The shared `FilePicker` now rejects extensionless import/open choices rather than silently renaming them. Save/export still complete missing extensions. A selected import file must be an existing regular file; invalid extensions are rejected without opening or rewriting anything. Cancelling the picker does not dispatch a new import node.

## Test fixtures

`cargo test --locked --bin NODES geometry_import_`

1. Existing real files with Japanese and space-bearing names, mixed-case extensions; listing filter and selection events for all three import tasks.
2. Wrong/compound extensions and extensionless or missing files must not produce a `Chosen` event. The selected source bytes remain unchanged.
3. Egui Escape simulation returns `Cancelled` and does not modify the source.

The tests verify *file-selection routing*, not successful parsing of the fixture bytes. The existing importer remains responsible for parsing and reporting errors.

## Coordination and review

- #1640 owns import-node path display and reopening behavior; #1838 owns document replacement/relink guards.
- #1323 owns generic picker focus; #1166 and #952 are separate format additions, not assumed merged.
- #1896/#1888/#1892 own the export chooser. No export chooser or codec modifications here.
- This branch modifies only `src/app.rs`, `src/file_picker.rs`, and this document.
- Physical Windows GUI and local Rust compilation require separate verification. Keep the PR as Draft; **do not merge**.

## Windows smoke checks

From File > Geometry import, select each group and confirm unsupported file names are hidden. Choose actual STL, OBJ, 3MF, STEP, IGES and 3DM samples with uppercase extensions and Japanese+space directory names. Confirm the appropriate existing import node is created, while parser errors are displayed by the existing mechanisms. Press Escape and the Cancel button; verify no new node or project edits. Type `shape` without an extension and `shape.step.bak`, and confirm rejection. Repeat selection from existing import-node inspector and check the path is assigned to the selected node.
