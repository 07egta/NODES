# Ω024 — Sweep1 / Sweep2 / Pipe / multi-rail

Base: e0ba6a0db6947954963824bd88fcb2312ec690fe. Branch: `omega100/024-sweep-frames`. Owner: ChatGPT (Ω024).
Main Actions run 46223150981 was in progress at intake. No main push or merge.
Related PR #216 adds other curve/surface nodes; its changed-file list excludes
`src/nodes_shape.rs` and `tests/shape_tests.rs`. #217 owns analytic curves.
Use the already-integrated SolidCraft bridge (see #48 and
[reuse record](../SOLIDCRAFT_CHANGES.md)); do not duplicate its B-rep sweep.
Keep existing node IDs, ports, serialization and dependency versions.

## Scope and references

- [Rhino 8 Sweep1](https://docs.mcneel.com/rhino/8/help/en-us/commands/sweep1.htm):
  multiple sections, seam/direction matching, freeform/fixed-axis frames and
  closure. [Rhino 9 Sweep1](https://docs.mcneel.com/rhino/9/help/en-us/commands/sweep1.htm)
  also documents CPlane Z. Not an independent GH numeric oracle.
- [Rhino 8 Sweep2](https://docs.mcneel.com/rhino/8/help/en-us/commands/sweep2.htm):
  two edge rails and cross-sections. Existing NODES exact sweep2 is a single
  profile on a center path with a guide rail, not general two-edge interpolation.
- [Rhino 8 Pipe](https://docs.mcneel.com/rhino/8/help/en-us/commands/pipe.htm):
  varying radius, optional inner wall and flat/round caps.
- Wang et al., 2008, [rotation-minimizing frames](https://doi.org/10.1145/1330511.1330513):
  motivates transport without arbitrary axial rotation; existing SolidCraft
  uses double reflection. For the legacy sampled mesh path use the independent
  shortest tangent-to-tangent rotation and distribute closure holonomy by
  chord length (not a claim of fourth-order continuous RMF accuracy).

## First increment

Mesh Pipe/Sweep currently projects the old normal onto the next tangent plane.
This is not minimum rotation, and its fallback may abruptly reset orientation.
Closed paths have no seam correction; a closed two-point path silently becomes
open. Implement deterministic discrete transport, distributed seam correction,
explicit cusp rejection, and section/seam regression fixtures. Maintain the
legacy XY profile convention and mesh output. The B-rep path remains separate.
Further work: robust local curvature and global self-intersection diagnostics,
variable radius/sections, hole caps, true two-edge correspondence and multi-rail
controls. Do not claim exact geometry or GH parity from these mesh checks.

## Verification and handoff

Container direct Git DNS failed; no `cargo` or `rustc` on PATH. Use GitHub
connector for focused commits and draft PR CI; local Rust/GUI tests are not run.
Before merge, run the current CONTRIBUTING.md gates on Linux and Windows.
