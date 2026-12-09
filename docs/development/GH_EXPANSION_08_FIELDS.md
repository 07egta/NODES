# Grasshopper expansion Ω08 — sampled fields

2026-11-29 JST. Independent Rust implementation, no dependencies or schema changes.

## Implemented on this branch (CI pending)

- Point charge: softened inverse-square radial vector sample.
- Line charge: closest-point-on-segment radial approximation (not the exact field of a line integral).
- Spin: axis and radial damping, rejects a zero axis.
- Noise gradient and 2D/3D curl: seeded central differences in dimensionless noise coordinates; 2D is evaluated on XY at Z=0.
- Curl streamline: fixed-step RK4, signed time step, 1–1024 steps, stationary points return empty if no movement.
- Direction display: point plus scaled vector as a sampled line, empty if zero.
- Curl deformation: sampled point/curve/mesh only, not an exact NURBS or B-rep operation.
- L-system plant: fixed F → F[+F]F[-F]F grammar, editable depth, length and angle; 0–5 iterations, at most 3125 segments.

Vectors are represented by the existing Point value. This does **not** implement a native Field type or claim GH numerical parity. The field nodes sample immediately, so ordinary vector addition can combine aligned samples; arbitrary field objects, field merging, arbitrary field integration, distance/normal/drag fields, general isosurfaces and GPU execution remain separate work. The current package uses eframe/glow and has no direct wgpu dependency in Cargo.toml. CPU-first keeps the dependency and serialization surface stable. A GPU version should batch samples, use a CPU reference and explicitly define tolerance/reproducibility before claiming equivalence.

## Reuse from main

Existing `generative.rs`, `bio_patterns.rs`, `biomorph.rs`, `gh_nodes.rs`: rectangular/triangular/hex/radial grids, 2D Voronoi/Delaunay, Populate, closest point, seeded Perlin noise and Life, phyllotaxis, Fibonacci sphere, reaction diffusion, fractals, space colonization and Lloyd relaxation. Existing PR #232 fixes planar Voronoi/power-diagram corner precision and is not superseded or merged here.

## Example and checks

Open `examples/omega08_curl_field.morph`: six-by-six grid, 2D sampled direction lines and separate 3D RK4 trajectories. A saved graph is tested by `tests/omega08_field.rs`; kernel tests cover analytic charge, segment endpoints, spin, deterministic seed, discrete divergence, RK4 constant velocity, cancellation and generation bounds.

No Rust compiler or local Git network access was available for this contribution. Tests were authored but not executed; fmt, clippy, compile, graph evaluation, CI and GUI are unverified. Do not merge until the required checks are green. Existing PRs should remain independent until their checks and merge compatibility are verified.
