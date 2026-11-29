# Ω037 — direct face editing

2026-11-29 JST. Owner: Ω037 (ChatGPT). Base: `e0ba6a0db6947954963824bd88fcb2312ec690fe`.

## Scope
Reuse SolidCraft `offset_faces` through a bounded NODES bridge; begin with single planar face normal displacement, immutable input and closed-body checks. Selection uses a face index on the current body only, not a persistent topology ID. Do not modify shared topology, Boolean, shell or persistence contracts without coordination. Searches for PushPull/MoveFace/direct edit/offset_faces found no dedicated open PR; #48 SolidCraft integration and #152 checked Boolean are related. Other Ω tasks may overlap later; inspect before merging.

## References and decisions
- Rhino 8 [PushPull](https://docs.mcneel.com/rhino/8/help/en-us/commands/pushpull.htm) distinguishes additive extrusion from extending adjacent surfaces; choose the latter first, not a mesh extrusion.
- Rhino 8 [MoveFace](https://docs.mcneel.com/rhino/8/help/en-us/commands/moveface.htm) adjusts adjacent surfaces; arbitrary vector and boundary modes are not implied by normal offset.
- [Rhino 9](https://www.rhino3d.com/9/new/) adds multiple/curved face operations and rotate-extend; these are separate later capabilities, not claimed here.
- `crates/sc-kernel/src/polyhedron.rs` has `offset_faces`, which heals and offsets planar faces, with seam retry; `delete_face.rs` already offers face removal. Use the existing MIT OR Apache-2.0 SolidCraft import (see `docs/SOLIDCRAFT_CHANGES.md`) without copying commercial implementation or adding dependencies.

## Gates and risks
Local git clone failed DNS; Rust/Cargo are absent. All compile, fmt, Clippy, test, build, GUI and timing checks are unverified until actual CI or a checkout can run. Never merge unverified. Add analytical box expansion/shrinkage, invalid face, invalid distance, collapse, and original-volume regression cases; later address perforated solids, slopes, persistent selection, rotations, hole edit, Boolean and Undo/Redo.
