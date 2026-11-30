# Architecture Ω07 — zero-defect geometry audit

Baseline: `220d0c30b52ae1900881662f07766599eca42dcd`. Scope: source inspection, targeted hardening, and root integration tests. This is not a proof of zero defects.

## Changes

- Restore debug assertions for ordinary dependencies, SolidCraft geometry and sketch. Keep explicit transitional exceptions for the imported Truck stack and solidcraft-kernel. The vendor triangulation path already uses unchecked topology construction for valid closed/seam edges; other assertion sites have not been proven correct.
- Reject nonfinite homogeneous points and overflow during weighted-coordinate construction.
- Prevent spline control-point row aliasing and index arithmetic overflow; add checked access while preserving the legacy zero sentinel.
- Make span count arithmetic checked and reject empty/nonfinite domains.
- Make the Boolean fuzz oracle report measurement failures explicitly. Normalize volume residuals before comparing, avoiding infinity <= infinity.

## Verification gates

Root CI must run `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --all-targets --locked`, and release builds on Linux and Windows. Run `cargo test --locked --test omega07_geometry_safety` for the focused regression suite. No new dependencies or lockfile changes. Local Rust execution was unavailable during authoring; no test result is claimed.

## Remaining work

- Test each retained debug-assertion exception independently against STEP-imported seam faces, full-circle edges and torus/cylinder tessellation. Repair incorrect assertions at their source rather than disabling more checks.
- Restore omitted SolidCraft test fixtures and dev dependencies in an isolated change; the current kernel unit-test suite has missing upstream assets. The existing root CI does not run the entire workspace.
- Audit public local_basis derivative allocation, malformed public BezierPatch dimensions during evaluation, geometry ID lifetime, cancellation/cache consistency, corrupt imports and GPU startup.
- Add shrinkable proptest strategies and cargo-fuzz targets after dependency review; run Miri for isolated pure-Rust code and Kani for small bounded arithmetic/state models. Criterion benchmarks are performance evidence, not correctness proofs.
- NVIDIA SMLib/solidcore pending changes need separate source and license audit when integrated; no coverage of their entire codebase is claimed here.
- Require successful checks on the exact merge candidate; do not merge on a pending or absent status.
