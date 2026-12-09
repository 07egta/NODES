# OSS Ω04 — Curvo / advanced computational geometry

## Scope and current increment

NODES keeps the existing mathematical curve/surface types, SolidCraft B-rep bridge and vendored Truck crates. This increment implements `Surface::closest_point` for the existing SurfaceClosestPoint node, with unchanged node ID, input/output types and port keys. The old plane-only API remains available.

- Plane: existing constrained parallelogram solver.
- Sphere, frustum (including cylinder) and torus: analytic meridian projection, including axis and non-unique-center cases. These are bounded support surfaces, not solids.
- NURBS: evaluate the 3×3 grid of every nonempty native knot cell, retain three seeds per cell and optimize at most 32 promising seeds, each at most 64 iterations. Use a normalized two-column Gauss–Newton step with backtracking, then a constrained pattern search if it stalls. Retain the best sampled point. No mesh conversion; native knot coordinates avoid erasing short spans during normalization. Cancellation is checked between cells and iterations.
- All geometry arithmetic is f64. No new dependency or copied upstream code.
- The NURBS answer is a numerical candidate: narrow basins, multiple minima, poor conditioning or exhausted budget can prevent reaching the true global minimum. No trim-domain, UV/distance output, interval certificate or convergence claim.

## Source comparison (source/API inspection, not benchmarks)

- [Curvo manifest](https://github.com/mattatz/curvo/blob/main/Cargo.toml): inspected version 0.3.3, package license MIT; README badge is not sufficient license evidence. Depends on nalgebra 0.35, robust, geo, argmin, spade and gauss-quad. Check full dependency MSRV/license against NODES Rust 1.88 and locked build before adopting. Do not copy source without attribution and license retention.
- [Curvo surface implementation](https://github.com/mattatz/curvo/blob/main/src/surface/nurbs_surface.rs): find_closest_parameter chooses an adaptive tessellation sample (or caller hint), then Newton with up to 100 iterations; loft unifies curve knots and interpolates homogeneous control columns. NODES adopts the *approach* of continuous parameter-space refinement, not the upstream implementation. Native per-cell sampling, multiple starts, constrained fallback and cancellation are local design choices.
- [Curvo curve implementation](https://github.com/mattatz/curvo/blob/main/src/curve/nurbs_curve.rs): closest parameter seeds from sampled segments and refines with Newton; arc length decomposes into Bezier segments and uses Gauss-Legendre; also exposes knot insertion/removal and degree elevation. Existing NODES already has de Boor, rational derivatives, adaptive Gauss integration, exact degree-one length and knot insertion. Preserve these until differential tests justify changes.
- [SolidCraft geometry](../../crates/sc-geom/src/lib.rs) includes spline spaces, blends, filling, networks, T-splines and tessellation. [NODES B-rep bridge](../../src/kernel_bridge.rs) provides loft/sweep/revolve and solid operations through SolidCraft/Truck, but several intersection paths approximate curves/triangles. Avoid mistaking such results for exact B-rep intersections.
- [Monstertruck](https://github.com/virtualritz/monstertruck): Apache-2.0 Truck fork with modernized geometry/topology/solid APIs; compare port-by-port and benchmark against the vendored patched Truck stack before replacing it.
- [solidcore](https://github.com/tangency-labs/solidcore): Rust B-rep kernel based on SMLib, with experimental APIs and ongoing integration. Candidate for exact topology/SSI and healing, not an unconditional replacement.
- [robust](https://github.com/georust/robust) (MIT OR Apache-2.0) provides adaptive precision geometric predicates. NODES already implements interval-filtered exact binary64 orient2d/incircle2d in src/robust_geometry.rs. Compare represented-input signs on extreme exponents, collinearity and cocircularity before selecting a backend; planar predicate signs do not certify NURBS proximity.
- [geo](https://github.com/georust/geo) (MIT OR Apache-2.0) fits planar region/topological operations; not an exact 3D NURBS evaluator.
- [nalgebra](https://github.com/dimforge/nalgebra) (Apache-2.0) is a candidate for QR/SVD fitting and rank-sensitive solves. Do not add a duplicate math dependency without measuring impact.

## Regression and adoption gates

Six Rust tests cover analytic primitives and nonunique cases, legacy plane results, bilinear interior/edge projections, curved panel on-surface round trip, short native knot spans, invalid inputs and cancellation. They are authored, not locally executed. The runtime lacks cargo/rustc/rustfmt and direct GitHub DNS resolution.

Run:

    cargo fmt --all -- --check
    cargo test --locked --lib surface_kernel::projection
    cargo test --locked --workspace
    cargo clippy --locked --workspace --all-targets -- -D warnings

Before merging: inspect CI, fix formatting/compilation/tests, review local-minimum cases and measure execution time at maximum controls. Add a pinned external oracle fixture for Curvo f64 (record version, parameters, residual, runtime and repeat count), including translated, trimmed, repeated-knot, rational/extreme-weight, tangent and singular cases. Comparison is not yet measured; no numerical or performance superiority claim.

## Remaining work

1. Curve/surface fitting (QR/SVD; residual and rank checks), tensor-product interpolation with compatible shared parameters.
2. Knot removal/degree elevation/reduction with explicit geometric error and rational locus preservation.
3. G1/G2/G3 continuity and blend diagnostics; coordinate with #139 and #217.
4. Curve-curve/curve-surface/surface-surface intersection with conservative candidate isolation, tangency and singularity detection; coordinate with #153 and existing intersection work.
5. Adaptive tessellation/trimmed faces and seam synchronization; coordinate with #220.
6. Compare robust/geo predicates against existing implementation; add only measured improvements.
7. Grasshopper node parity: this increment expands existing Surface Closest Point; add UV and distance outputs using stable port/schema strategy, GH oracle and UI tests. Coordinate with #216. No new registry variants in this change.

Do not merge this draft until the actual head has passed relevant CI and has been reviewed.
