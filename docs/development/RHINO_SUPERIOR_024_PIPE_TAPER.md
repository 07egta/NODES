# Ω024 — B-rep Pipe taper and local validity

Base: e0ba6a0db6947954963824bd88fcb2312ec690fe (main at intake).
Branch: omega100/024-pipe-taper. AI: ChatGPT.
Coordinate with omega100/024-sweep-frames (mesh Pipe/Sweep orientation and seam);
this increment deliberately leaves src/nodes_shape.rs untouched.
Related #216 (other Curve/Surface nodes), #217 (analytic curves), #48 (SolidCraft bridge).
No main push or merge.

## Public references and scope

- [Rhino 8 Sweep1](https://docs.mcneel.com/rhino/8/help/en-us/commands/sweep1.htm):
  section correspondence, seam alignment, and transported or fixed-axis frames.
- [Rhino 8 Sweep2](https://docs.mcneel.com/rhino/8/help/en-us/commands/sweep2.htm):
  two edge rails and multiple sections. Existing ExactSweep2 is guide-based, not general interpolation of both edges.
- [Rhino 8 Pipe](https://docs.mcneel.com/rhino/8/help/en-us/commands/pipe.htm)
  and [Rhino 9 Pipe](https://docs.mcneel.com/rhino/9/help/en-us/commands/pipe.htm):
  selectable radii, variable-radius blending and cap modes. First increment supports
  a linear end-scale law only, not arbitrary stations or round/hollow caps.
- [Wang et al. (2008), rotation-minimizing frames](https://doi.org/10.1145/1330511.1330513):
  existing SolidCraft sweep_path.rs already uses double-reflection frame transport.
  Reuse its SweepControl.scale rather than duplicate a geometry kernel.
- SolidCraft 0.26.0, MIT OR Apache-2.0, imported via #48, see
  [reuse record](../SOLIDCRAFT_CHANGES.md). No upstream code change or new dependency.

## Implementation intent

Expose optional dimensionless end_scale (default 1) on ExactPipe without changing
the node ID, original rail/radius keys, or project schema. Build a planar circular
region directly, and reuse the kernel's sampled rail sweep and linear arc-length
scale law. Reject unequal endpoint radii on closed rails and sampled local
curvature singularities where a regular circular tube cannot be made.
The circular section is exact; general swept walls follow a sampled path.
The curvature check is a rejection heuristic, not a global injectivity proof.
Retain the two-argument Rust pipe function.

## Verification

Container has no cargo/rustc on PATH and direct Git DNS failed. Connector writes
only; Linux/Windows CI and GUI remain required. Do not merge before required
gates, review and real operation checks. Independent expectations: circular
frustum volume and end-section radii, constant-radius backward compatibility,
closed rail mismatch and radius/curvature rejection, cancellation.
