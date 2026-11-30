# Ω05 — NURBS precision and refinement

Base: NODES main b7cce51949ef229eb655bd004d87ee9880d739ac.
The app already vendors SolidCraft geometry/kernel/sketch and patched truck.
Do not add three independent runtime kernels or duplicate the B-rep model.

## Source inspection

- [Monstertruck continuity](https://github.com/virtualritz/monstertruck/blob/master/monstertruck-geometry/src/nurbs/continuity/mod.rs):
  distinguishes representational derivative capability from actual continuity;
  compatibility, degree, weight and control net checks matter.
- [NVIDIA SMLib surface interface](https://github.com/NVIDIA-Omniverse/usd-brep/blob/main/source/SMLib/inc/SmNurbsSrf.h):
  includes control-net extrema, patch bounds and surface constants. C++ code is
  not introduced as a runtime dependency.
- [Solidcore B-spline API](https://github.com/tangency-labs/solidcore/blob/main/crates/solidcore-ops/src/bspline.rs):
  central evaluation, span and basis derivatives, homogeneous coordinates,
  higher-order partials. Prefer existing shared algorithms when possible.
- Existing NODES `crates/sc-geom/src/bspline.rs` and `spline_space.rs`
  already provide Boehm insertion and exact embedding into compatible spaces.
  Ω05 reuses the existing span finder and evaluates the rational affine
  blending without constructing large absolute homogeneous coordinates.

No external source is copied in this change. No additional dependency or
license change. All numerical work is f64.

## Scope

- NURBS surface knot insertion in either direction, existing control/degree
  limits, positive weights, native domains, cancellation and closed seam.
  Mathematical geometry is unchanged, subject to floating-point roundoff.
- New SurfaceInsertKnot node, including exact conversion of a plane.
- Existing closest-point node: analytic sphere, torus, finite cylinder/frustum
  and plane. General NURBS is explicitly unsupported; no mesh fallback.
- Stable principal curvatures for disparate eigenvalues and near rank-one
  shape operators, with a compensated determinant.
- Tests for rational shape preservation, non-unit knots, multiplicity,
  degree eight, cancellation, analytic projections and small eigenvalues.
- Benchmark example reports real elapsed time and measured sampled deviation.

## Remaining work

General NURBS global nearest-point and geodesic solvers require bounded
subdivision and error reporting. Knot removal and degree reduction require
explicit tolerance controls and validation. Degree elevation, interpolation,
rebuild and fitting should reuse compatible spline spaces rather than
sampling existing geometry into polylines. Surface generation and G0–G3
matching need independent verification across both app and B-rep geometry
representations. Current app constructor caps degree at 8 and control count
at 32 per axis; this is not arbitrary-degree support. Curvature evaluation at
an inserted low-continuity knot remains conservative because the existing
guard checks representation, not actual equality of one-sided derivatives.
Trimmed-surface operations are not expanded by this PR.

## Verification commands

```sh
cargo fmt --all -- --check
cargo test --test surface_precision_omega05
cargo test --test surface_kernel_tests
cargo test --test surface_curvature_tests
cargo run --release --example nurbs_precision_omega05
```

The local authoring environment has no Rust compiler or direct GitHub
network access. The changes were authored through the repository connector.
No test pass or benchmark speed result is claimed until executed in CI or
a Rust-enabled environment.
