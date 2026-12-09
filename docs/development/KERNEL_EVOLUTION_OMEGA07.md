# KERNEL EVOLUTION Ω07 — advanced solid edit nodes

Base: 220d0c30b52ae1900881662f07766599eca42dcd. This increment exposes the existing vendored Rust SolidCraft kernel through NODES. It does not copy external code or introduce a second kernel.

## Scope

- G2 fillet and chord-width fillet; one or all edges.
- Per-edge radii: exactly one B-rep per branch, paired index/radius lists, no duplicate indices.
- Distance-angle and two-distance chamfer; explicit reference-face flip.
- Solid and selected-face normal offsets, using exact face indices (no centroid-based selection).
- Delete face and heal through planar neighbours.
- Surface extension (natural, G1, G2), two-sheet stitch, selected-face offset with tolerance.

The existing rolling-ball fillet, variable end-radius fillet, shell, thicken and draft nodes are retained. Every added node uses existing error propagation; invalid indices, non-finite settings, unsupported geometry and cancellation are errors rather than silent approximate substitutes. Solid edits check crossed individual face loops and a closed display mesh; this is **not** a global self-intersection proof. Index selection belongs to the current topology and is not a persistent face ID.

## Upstream reference inventory

- NVIDIA USD BRep / SMLib: https://github.com/NVIDIA-Omniverse/usd-brep (Apache-2.0 repository; fillet/offset operations and regression fixtures).
- solidcore: https://github.com/tangency-labs/solidcore (Apache-2.0 repository; blend solver/executive/corner and offset golden cases).
- monstertruck: https://github.com/virtualritz/monstertruck (Apache-2.0 repository; rolling-ball contact circle, fillet geometry/topology, NURBS offset).

No upstream source was imported in this increment. Before porting, pin revisions and audit per-file license and NOTICE obligations.

## Remaining

General curved-edge variable radius, arbitrary freeform solid offset, face rotation/replacement, arbitrary draft direction, global self-intersection detection, interacting fillet corner solving and persistent topology references are not certified. A boundary extension is not an arbitrary closed-solid face extension. Stitch can produce an open sheet. Existing kernel support is geometry-dependent. Add analytic and upstream golden regression fixtures before expanding claims.

## Verification

`cargo test --test omega_kernel07_solid_edit` — added tests for analytic box expansion/contraction, index and size failures, cancellation, registration and list cardinality. Run full workspace CI before merge; no local Rust compiler is available in this session.
