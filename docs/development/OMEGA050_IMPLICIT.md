# Ω050 — Implicit geometry

2026-11-29 JST / ChatGPT. Base main e0ba6a0db6947954963824bd88fcb2312ec690fe. Owner: Ω050. No shared registry or saved schema changes in the initial kernel increment.

- Existing Gyroid in src/nodes_shape.rs has a dense lattice, six consistent tetrahedra per cube, and shared edge indices. Reuse that implementation; preserve its existing node ID, parameters, and sampled field (dimensionless TPMS, not a metric SDF).
- PR #94 closed without runtime code; #48 already integrates the exact SolidCraft kernel. No new third-party code, dependencies or B-rep changes. Keep mesh approximations distinct from exact geometry.
- Initial scope: bounded reusable negative-inside field extraction; finite-value/boundary/budget/cancellation checks; analytic sphere/box distances and gradients; smooth minimum. Regression tests in existing shape tests. Sparse tiles, warps, persistent field graph and GPU are later increments.
- Houdini 22.0 VDB From Polygons: https://www.sidefx.com/docs/houdini/nodes/sop/vdbfrompolygons.html (negative-inside convention, voxel-size limitation, narrow band); VDB Combine: https://www.sidefx.com/docs/houdini/nodes/sop/vdbcombine.html (field combination). Behavior reference only, no code copied.
- Nielson & Hamann (1991), https://escholarship.org/uc/item/17p025zk (ambiguity in cube contours); consistent tetrahedral subdivision avoids conflicting face diagonals for its piecewise-linear interpolant, not a proof of topology of the original field.
- GH2 official index: https://www.rhino3d.com/docs/grasshopper2/specs/ (1419 components at inspection; no GH1/GH2 equivalence asserted).
- Validation: local Rust/Cargo unavailable, direct clone DNS unavailable. GitHub CI required, no merge before gates pass. Main Check was in progress at inspection. No measured GPU or GUI results.
