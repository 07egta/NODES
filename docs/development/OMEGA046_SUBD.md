# Ω046 — SubD crease safety and bounded refinement

2026-11-29 JST. Base: e0ba6a0db6947954963824bd88fcb2312ec690fe. Scope: src/subd.rs and existing SubD regression tests. No shared schema, registry, dependencies, or SolidCraft vendor changes. Related integrated PR: #48 (existing Cage, EditOp, T-spline bridge); open mesh PRs #99, #196, #215 are outside this scope. Main Check run 46223150981 was in progress at inspection.

## Existing implementation / gap

Cage stores control vertices, polygon faces, binary hard creases and a derived preview; EditOp JSON replays edits. General cage preview is finite Catmull-Clark refinement, not a limit-surface evaluator. Grid and T-spline paths use different exact spline representations. ACC B-rep conversion currently ignores hard crease tags; single-sharp-edge endpoints are pinned rather than using the smooth subdivision mask. Face growth is estimated as four per face even for non-quads; explicit subdivision allocates before enforcing the cage limit. Focus first on these bounded, independent correctness gaps; soft weights and persistent semantic topology IDs remain future work. No claim of Rhino equivalence.

## References (public mathematical descriptions, not implementation code)

- https://docs.mcneel.com/rhino/8/help/en-us/seealso/sak_subd.htm — Rhino 8 distinguishes smooth/crease/corner/dart vertices and boundary creases.
- https://docs.mcneel.com/rhino/8/help/en-us/commands/crease.htm — Rhino 8 soft-crease weights are not hard creases even at 100%; a future independent semi-sharp scheme must not be labeled equivalent without an oracle.
- https://www.microsoft.com/en-us/research/publication/approximating-catmull-clark-subdivision-surfaces-with-bicubic-patches/ — Loop/Schaefer ACC approximates extraordinary regions; no guarantee for crease conversion from the existing smooth-only patch construction.

## Verification

Local environment lacks cargo/rustc and direct GitHub network resolution. GitHub connector is available. All Rust checks, Windows/Linux GUI, performance, and external Rhino comparison remain pending; no merges. Follow CONTRIBUTING.md and run the existing Check workflow on the actual source SHA.
