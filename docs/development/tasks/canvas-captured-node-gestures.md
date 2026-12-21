# Captured canvas node gestures

Base: `f19b5ba7308be052fc06a8657c065667c6e0b027`. Independent increment; no dependency on other PRs.
Scope: `src/canvas.rs` (node gesture handling, marquee and camera guards, context duplicate, native event regressions) and this record. Existing history, wire rendering, alignment/snap implementation, search, groups, GPU and persistence stay unchanged.

Reviewed AGENTS.md, CONTRIBUTING.md, architecture, coordination, main source, #33, #237, #498, #551, #751, #420, #742 and open canvas PRs #891, #803, #884, #703. Their actual canvas patches concern layout/snap, wire culling, port/diagnostic work and hover labels. Do not modify those implementations.

Candidate fixes: track captured node drag from press origin through real release, preserve selected IDs for duplicate, avoid camera interference during selection, cover real egui pointer events and thousands-node timing. Keep existing Undo/Redo path. No performance claim without measurements. Local direct clone fails DNS; cargo/rustc not on PATH. CI and actual Windows GUI remain necessary.
