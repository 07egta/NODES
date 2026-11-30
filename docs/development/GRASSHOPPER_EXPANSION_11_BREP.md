# Grasshopper Expansion Ω11 — native B-rep editing
Base: `b7cce51949ef229eb655bd004d87ee9880d739ac`. Candidate; build, tests and application runtime not verified.

## Existing assets
SolidCraft 0.26.0 was already vendored from melt3D (7f18150), MIT OR Apache-2.0.
See [provenance](../SOLIDCRAFT_CHANGES.md). Reuse, no new dependency.
GH1 Deconstruct Brep has three outputs; NODES currently exposes one output per node.
Existing BrepFaces/Edges/Vertices use the restricted Solid type, not exact Brep.
The new adapters use native Brep and separate operations; edge indices are not curves.

## Status / classification
| Function | Category | Status |
|---|---|---|
| Deconstruct Brep: faces | GH1 partial | ExactBrepFaces: original trimmed faces, -1 all (max 64) |
| Deconstruct Brep: vertices | GH1 partial | ExactBrepVertices: native identities (max 20,000) |
| Face edge indices | NODES extension | ExactBrepFaceEdges; not Brep Edges curves |
| Face adjacency | NODES extension | ExactBrepFaceNeighbors |
| Topological closure | NODES extension | ExactBrepTopologyClosed; not a full geometric certificate |
| Remove face | Rhino-inspired extension | ExactRemoveFace; leave hole open |
| Delete face and heal | Rhino-inspired extension | ExactHealFace; planar neighbors only |
| Untrim | Rhino-inspired extension | ExactUntrimFace; all holes, optional outer parameter span |
| Reverse sheet | Rhino-inspired extension | ExactReverseSheet; not automatic orientation repair |
| Cap Holes | GH1 existing partial | Existing bridge uses display mesh to select candidate loops; not certified exact |
| Fillet, chamfer, variable fillet, shell, thicken | Existing | Kernel nodes; unsupported cases and fit tolerances remain |
| Edge curves, naked/interior/nonmanifold | GH1 | Remaining; no polyline substitution |
| Merge Faces, Blend Edges, replace/extend/split faces, stitch, solid lumps, short-edge repair | Rhino-inspired | Remaining graph adapters and verification |
| Complete solid validity | NODES extension | Remaining |

Indices are local to current input topology, zero-based, not persistent names.
Coincident coordinates are not welded to infer topological identity.
Output previews still tessellate; topology and face geometry do not come from previews.
Existing heal uses sampled planar recognition, so no general repair certificate is claimed.
All-face extraction is bounded to 64 faces and 1 million runtime weight units.

## PR overlap
Inspected open PR inventory and historic B-rep, shell and SolidCraft PRs.
#48 and #152 are merged; #159 closed without merge (documentation only);
#140 closed without merge overlaps bridge/operators; #156 closed without merge concerns mesh shell safety.
#216 open GH curve/surface PR does not add these native adapters.
Keep all existing NodeKind names; shared registration files may need reconciliation.
Do not merge unverified code or blindly resurrect closed PRs.

## Verification
Added tests/omega_expansion11_brep_edit.rs and examples/omega-expansion11-brep-edit.morph.
Run cargo fmt --all -- --check, cargo test --test omega_expansion11_brep_edit, full CI and headless sample evaluation.
Further tests: untrim with holes, healing fillet/chamfer, STEP roundtrip, nonmanifold/degenerate cases, GH2 parity.
No local Rust/Cargo; direct Git DNS failed. Tests and sample runtime not yet executed.

## References
- https://grasshopperdocs.com/components/grasshoppersurface/deconstructBrep.html
- https://grasshopperdocs.com/components/grasshoppersurface/brepEdges.html
- https://grasshopperdocs.com/components/grasshoppersurface/capHoles.html
- https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.brep/
- https://docs.mcneel.com/rhino/8/help/en-us/commands/extractsrf.htm

Public behavior only; no proprietary Rhino/Grasshopper source copied.
