# OPEN SOURCE EVOLUTION Ω07 — implicit geometry

Base: 220d0c30b52ae1900881662f07766599eca42dcd.

## Scope

The original implementation extends the existing indexed marching-tetrahedra
path without changing the saved Gyroid node or adding dependencies. New
scalar fields use negative-inside semantics; the clipped cube is centered at
the origin. Only sphere and box evaluations are true signed distances.
TPMS band parameters are dimensionless, not a wall thickness in millimeters.

The CPU mesher uses two sample planes (at most 2 × 66² f64 entries at
resolution 64), a rolling edge-to-vertex cache, fixed consistent tetrahedral
decomposition, cooperative cancellation, finite-value checks and mesh/weight
limits. This is uniform sampling with user-selectable resolution, NOT
adaptive octree, marching cubes, dual contouring or a guaranteed topology
reconstruction. Features below the sampling spacing can disappear. Exact
zero samples have a small positive bias; clipped surfaces and arbitrary
non-distance formulas are approximate. STL/3MF use the existing Mesh output
and export path; real export/printability is not verified here.

Twelve node kinds: formula mesh, Schwarz P and D, three smooth sphere
Booleans, strut lattice, two metaballs, seeded 3D gradient fBm, seeded
cellular nearest-distance pattern, sphere and box signed distance evaluation.
The Boolean nodes operate on two parameterized spheres, not arbitrary input
field objects. Formula uses the existing bounded parser (x,y,z,w), and its
text participates in the cache key; the untrusted JSON Graph API deliberately
excludes formula. No shell, network or filesystem capability is added.

## License provenance

- Fidget https://github.com/mkeeter/fidget — MPL-2.0. Architecture reference
  only; no source copied, no dependency.
- libfive https://github.com/libfive/libfive — core MPL-2.0; Studio and Guile
  GPL-2.0-or-later. No source copied, no dependency.
- noise-rs https://github.com/Razaekel/noise-rs — MIT OR Apache-2.0. Candidate
  for later dependency review; independent gradient/cellular implementation here.
- OpenVDB https://github.com/AcademySoftwareFoundation/openvdb — current
  Apache-2.0 (historical MPL-2.0). Sparse volume design reference only.
  No C++ or bindings added.

No external project code was imported. These are repository-level license
observations, not a complete audit of every upstream revision/dependency.

## Evidence and follow-up

Eleven editable .morph examples in examples/implicit. Unit tests cover
primitive distances, smooth operators, shared-edge closedness, clipped
constant field, invalid input/cancellation, noise determinism and formula
cache invalidation. The authoring environment lacked cargo/rustc and direct
Git network access: tests, rustfmt, GUI, export and performance have not
been executed. Treat this branch as a candidate until CI passes.

Next: first-class composable field data type with serialization/cache
contracts; Lipschitz/interval bounds and sparse bricks; adaptive crack-free
dual contouring with QEF; marching cubes ambiguity handling; additional
Simplex/curl noise, reaction-diffusion and fractal fields; WGSL evaluation
with CPU fallback and measured crossover; export round-trip/mesh topology
tests and resolution/error benchmarks.
