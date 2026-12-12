# CAD display workflow — #1067 / #679 / #680

## Scope and coordination

This increment continues draft PR #1170 instead of introducing another competing
viewport implementation. Base inspected: main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`.
The section remains session-only, a visual clipping operation on preview primitives;
calculation, dimensions, native geometry and export codecs are unchanged.

| Area | Status / boundary |
| --- | --- |
| #1016 | Session layer tree, inherited visibility/lock, node assignment, color swatches; not merged at audit. Preserve its preview filter and selection guard when integrating. |
| #1090 / #1135 | Overlapping viewport style and section implementations. Reconcile hunks with #1170; do not blindly merge duplicates. |
| #1021 / #1017 | Inspector and camera changes: preserve during integration. |
| #1086 | Material definitions, not actual viewport material rendering. No second PBR implementation. |
| #1076 / #1074 / #1080 / #1109 | Paper-space layout, annotations, line styles, DXF work. Main has drawing/paper data APIs but no confirmed end-to-end 2D file writer GUI. Do not implement a parallel codec. |
| #1062 | Independent exact CAD object model is an external dependency. Current selection/export is node-level, not independent CAD object selection. |

The explicit selected-node export menu reuses the existing STL/OBJ/PLY/3MF
dialog and its selection/revision check. It clears the remembered overwrite
destination when opened explicitly; no automatic reuse of a previous finished
model file. This operation exports original evaluation trees, not clipped
preview triangles. The STEP and 3DM paths retain their existing contracts.
Visibility/lock/color inheritance for mixed independent CAD objects, material
rendering, persistent named views/layers, exact 2D drawings and direct CAD
selection export are not claimed complete. Hidden-line display is a mesh-edge
overlay, not hidden-line classification. No section caps are generated.

## Windows manual verification record (unexecuted template)

Use the same checked-out SHA for every observation; record Windows version,
GPU/driver, monitor resolution and scaling, debug/release, and theme.
Do not mark an item passed from a source inspection or Linux CI alone.

| ID | Operation | Expected observation | Result |
| --- | --- | --- | --- |
| W01 | Open a model with at least two distinct outputs; switch shaded/wireframe/translucent/hidden-line. Toggle grid/depth separately and use the legacy wire toggle. | Header displays current style in the menu; original wire and shaded paths retained; transparency and edge-overlay limitations explicit. | NOT RUN |
| W02 | Enable section, select each X/Y/Z axis, set numeric position, move slider and invert retained side. Collapse view settings. | Status remains visible in viewport; clipped edge follows the chosen plane; no removed-side shadow. | NOT RUN |
| W03 | Try a very small coordinate and large finite coordinate, clear section. | Finite results; invalid values do not replace last valid state; full preview restored. | NOT RUN |
| W04 | While editing a cage, try switching section during drag, then after release; click/Alt-drag on visible clipped geometry. | Section switch cannot interrupt active cage drag; section suspends cage editing without disabling ordinary picks. | NOT RUN |
| W05 | Export the original model before/after a section with identical options; compare file SHA-256 and original dimensions/volume. | Identical original output and report; no clipping in export. | NOT RUN |
| W06 | Select one of two differently sized meshes; open File > selected-node shape export. Change selection while picker is open. | Selected mode and new destination; changed selection rejected; previous file unchanged; confirmed fresh export contains selected mesh only. | NOT RUN |
| W07 | Use build-plate top view, check fit and switch back. | Orthographic top view; no print/export settings mutated. | NOT RUN |
| W08 | After #1016 and #1062 integration: parent hide/lock, child override, color, node and independent-object selections; undo/reopen. | Correct inherited state, explicit selections, no upstream graph edits; saved properties retained where supported. | BLOCKED |
| W09 | After #1076 and applicable writer integration: fixed-scale sheet view, annotations and 2D export, reopen result and check scale. | Supported format/units and line styles preserved; unsupported formats explicitly rejected. | BLOCKED |

Attach screenshots for W01–W04 and W07; preserve model, before/after output
checksums and selection-export logs for W05–W06. Record SHA and artifact URLs
in the PR. No Windows physical-machine run or screenshot was performed here.

## Automated gates

Run the repository's actual Check workflow for the exact head SHA, including
format, check, strict Clippy and tests. Inspect each step rather than treating
a queued/skipped run or a successful unrelated SHA as a pass. Current increment
adds regression tests for invalid section coordinates, safe cage transition,
section shadow suppression, explicit/cancelled selection, destination isolation
and selection change while the picker is open. Existing tests cover style
output, clipping and original STL/report invariance. The source-only environment
has no usable Rust toolchain and direct GitHub DNS resolution failed; no local
Rust or GUI result is claimed. Keep the draft and all three issues open until
actual acceptance evidence is available.
