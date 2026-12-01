# NVIDIA Ω08 — extended topology and oracle checkpoint

2026-11-29. Additive continuation of the same branch and
[NVIDIA_OMEGA08_REGRESSION.md](NVIDIA_OMEGA08_REGRESSION.md).
No production changes, dependencies, binary fixtures or workflow permission
changes. Both integration targets run under the existing Linux Check
`cargo test --all-targets --locked` gate.

## Pinned origins and adaptation

- NVIDIA USD BRep at `9701dd0cf4b8f4fe379290b3032e9407deb220df`:
  [TestSmTrimmedSurfaces.cpp](https://github.com/NVIDIA-Omniverse/usd-brep/blob/9701dd0cf4b8f4fe379290b3032e9407deb220df/tests/SM_API_test/src/TestSmTrimmedSurfaces.cpp)
  (TestSmTrimSurfaceWith3dCurves) and
  [TestSmPrimitives.cpp](https://github.com/NVIDIA-Omniverse/usd-brep/blob/9701dd0cf4b8f4fe379290b3032e9407deb220df/tests/SM_API_test/src/TestSmPrimitives.cpp).
  The trimmed planar region is adapted into a NODES 4 mm extrusion, not
  claimed to be the identical C++ operation.
- solidcore at `70832f00054e0e17f490cace7a5cb454e4a40015`:
  [arc_lengths.json](https://github.com/tangency-labs/solidcore/blob/70832f00054e0e17f490cace7a5cb454e4a40015/fixtures/boolean.api_brep/arc_lengths.json)
  and [boolean.api_brep.jsonl](https://github.com/tangency-labs/solidcore/blob/70832f00054e0e17f490cace7a5cb454e4a40015/crates/goldens/expected/boolean.api_brep.jsonl)
  (three overlapping cube cases, status [0]);
  [primitive.api_primitives.jsonl](https://github.com/tangency-labs/solidcore/blob/70832f00054e0e17f490cace7a5cb454e4a40015/crates/goldens/expected/primitive.api_primitives.jsonl)
  (sphere_r0_fails=1007, cylinder_r0_fails=1007,
  cylinder_negative_radius_fails=1007, torus_minor0=1001).
  Compare acceptance/rejection, not cross-kernel integer codes or compressed
  arc-length digests. The native NODES checked Boolean must not silently
  accept an approximate result.
- Upstream license and notices: see the first checkpoint. Adapted Rust
  test has the NVIDIA copyright and Apache-2.0 SPDX header. All assertions
  and the rational patch oracle are NODES-specific; no binary fixture copied.

## New checks

| Case | Independent truth |
|---|---|
| Four primitive refusals | Nonpositive radii are invalid; pinned Rust golden failure status |
| Three-axis overlapping cubes | Union V=1875 A=1050; intersection V=125 A=150; cut V=875 A=600 (mm units) |
| L-section with two holes | Area=75-4.5-2.25*pi, perimeter=46+sqrt(18)+3*pi; extrude 4 mm; genus 2, reject an open hole |
| Ring torus (10,5) | V=2*pi^2*R*r^2, A=4*pi^2*R*r, genus 1 |
| Rational bilinear patch | 81 normalized UV samples; independent weighted tensor-product sum and quotient rule for first derivatives |

The mesh check independently assembles undirected edge incidences and
orientation balance, connectivity and the expected Euler characteristic
V-E+F=2-2g. Native solid shell count and no faceted fallback are required.
Planar mass tolerances are relative 1e-6, curved mass tolerances 2e-3
(derived mass uses tessellation); point and first-derivative tolerances
are absolute and relative 1e-12. Tolerances were specified before execution.
These checks are necessary, not sufficient, for full manifold certification.

## Verification and remaining work

```sh
cargo test --locked --test nvidia_omega08_regression --test nvidia_omega08_topology -- --nocapture
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
```

This connector session cannot run Cargo or the upstream C++ toolchain.
Compilation and runtime checks await CI. Do not mark any test as passed
until the exact commit has a successful check. No actual C++ differential
run has been performed. The real SMB/SMP fixture loader, healing/fillet
corpus, bidirectional surface residuals, minimized fuzz failures and
C++ harness remain open. A new CI failure must be investigated rather
than silently skipped or blessed. Keep the PR unmerged until checks pass.
