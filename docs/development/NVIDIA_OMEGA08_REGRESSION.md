# NVIDIA KERNEL EVOLUTION Ω08 — Industrial CAD Regression Testing

## Scope and provenance (2026-11-29)

Base: NODES main `220d0c30b52ae1900881662f07766599eca42dcd`.
Focused branch: `develop/nvidia-omega08-regression`. No production-kernel changes,
new dependencies or direct changes to main. Existing PR #291 handles native
Boolean and near-contact cases; do not duplicate or overwrite that campaign.

- NVIDIA USD BRep: [9701dd0](https://github.com/NVIDIA-Omniverse/usd-brep/tree/9701dd0cf4b8f4fe379290b3032e9407deb220df).
  [LICENSE](https://github.com/NVIDIA-Omniverse/usd-brep/blob/9701dd0cf4b8f4fe379290b3032e9407deb220df/LICENSE)
  and [THIRD_PARTY_NOTICES](https://github.com/NVIDIA-Omniverse/usd-brep/blob/9701dd0cf4b8f4fe379290b3032e9407deb220df/THIRD_PARTY_NOTICES.md):
  Apache-2.0 for NVIDIA-authored portions except where noted.
  Adapted the primitive dimensions and invalid-input expectations in
  [TestSmPrimitives.cpp](https://github.com/NVIDIA-Omniverse/usd-brep/blob/9701dd0cf4b8f4fe379290b3032e9407deb220df/tests/SM_API_test/src/TestSmPrimitives.cpp)
  (TestSmCreateBox / Sphere / Cone) and circle case from
  [TestSmCurves.cpp](https://github.com/NVIDIA-Omniverse/usd-brep/blob/9701dd0cf4b8f4fe379290b3032e9407deb220df/tests/SM_API_test/src/TestSmCurves.cpp).
- solidcore: [70832f0](https://github.com/tangency-labs/solidcore/tree/70832f00054e0e17f490cace7a5cb454e4a40015);
  [Apache-2.0 LICENSE](https://github.com/tangency-labs/solidcore/blob/70832f00054e0e17f490cace7a5cb454e4a40015/LICENSE),
  [attribution](https://github.com/tangency-labs/solidcore/blob/70832f00054e0e17f490cace7a5cb454e4a40015/ATTRIBUTION.md).
  Reused three explicitly recorded failure statuses from
  [primitive.api_primitives.jsonl](https://github.com/tangency-labs/solidcore/blob/70832f00054e0e17f490cace7a5cb454e4a40015/crates/goldens/expected/primitive.api_primitives.jsonl)
  and input dimensions from [upstream.json](https://github.com/tangency-labs/solidcore/blob/70832f00054e0e17f490cace7a5cb454e4a40015/fixtures/primitive.api_primitives/upstream.json)
  and [constructor_refusals.json](https://github.com/tangency-labs/solidcore/blob/70832f00054e0e17f490cace7a5cb454e4a40015/fixtures/primitive.api_primitives/constructor_refusals.json).
  NODES compares acceptance/rejection, not foreign integer status values.
  The success golden is a compressed digest of many outputs, not a direct
  mass-property oracle; no equality to that digest is claimed.
- Upstream notices: Copyright (c) 2020-2026 NVIDIA CORPORATION & AFFILIATES.
  All rights reserved. Adapted test file is Apache-2.0; the repository's
  LICENSE-APACHE supplies the license text. No binary fixtures or GPL/LGPL code
  copied. NODES retains its existing project licensing.

## CI gate and independent truth

`tests/nvidia_omega08_regression.rs` is a normal Cargo integration-test target.
The existing Check workflow (`.github/workflows/windows.yml`) runs
`cargo test --all-targets --locked` on Linux, including this target, with
format and strict Clippy gates. No second workflow or dependency is required.
Targeted reproduction:

```sh
cargo test --locked --test nvidia_omega08_regression -- --nocapture
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
```

| Coverage | Independent oracle |
|---|---|
| Original 5 × 10 × 20 box | V=w*d*h, A=2(w*d+d*h+h*w), centroid, bounds, raw B-rep (8V,12E,6F), mesh Euler characteristic 2 |
| Five scales (0.01–1000) | Same analytic formula, no tolerance widening to obtain a pass |
| Three solidcore rejection cases | Pinned reference status mapped to accepted/rejected; zero and negative sizes independently invalid; 1e-6 is the NODES bridge limit |
| Primitive malformed inputs | Non-finite/zero/negative dimensions, zero axis and cancellation must fail at the NODES boundary |
| Periodic circle | Radius, plane, tangent orthogonality and reversed-parameter locus |
| 32 seeded rational quadratics × 17 samples | Independent rational Bernstein sum on native knot interval [2,5], seed and case in failure text |
| Failed fillets | No returned body and unchanged source preview, closure and volume |

Tolerances are explicitly stated in code (mm, mm², mm³ as appropriate).
Analytic box geometry compares raw topology; preview Euler checks do not compare
triangle or face segmentation to another kernel. For periodic topology in future,
compare merged topology and seam-aware invariants rather than raw face counts.

## Outstanding reference execution and failure register

- The current environment has no Rust toolchain and cannot resolve github.com
  for cloning. GitHub API access permits commits, not arbitrary build execution.
  Local compile, format, Clippy and test execution have **not** been run.
- NVIDIA C++ has **not** been built or executed. The selected solidcore goldens
  are Rust-generated snapshots, not live C++ results. Do not call this
  C++/Rust numerical parity.
- Inventoried `tests/SM_API_test/src`, `tests/prog_test/src`,
  `TestFiles/pt_TestFiles` (97 top-level entries including 6 Boolean and 97
  Fillet directory entries) and solidcore's 284 expected-directory entries.
  No claim that every file has been inspected or that each fixture is licensed
  for redistribution. SMB/SMP inputs require a proven converter or reference
  loader; preserve pinned source, notices, units, geometry and trim data.
- Existing NODES `tests/omega92_boolean.rs` and `tests/nurbs_kernel.rs` cover
  analytic box Booleans, intersecting cylinders, fillets and other exact
  operations. Ω08 adds complementary tests, not an assertion of completeness.
- Still required: a pinned C++ harness with finite JSON outputs and explicit
  operation status; per-fixture rights check; neutral exchange or a faithful
  SMB/SMP reader; robust surface/trim/intersection residuals; bidirectional
  sampled boundary distance; normalized shell/component and genus checks;
  healing and complex fillet corpus; bounded fuzzing with persisted minimized
  reproducers. A C++ result is a reference, never the only correctness oracle.
- Failure log: no observed runtime results yet. For each failure record source
  revision, case ID/seed, dimensions/units, actual/reference/independent truth,
  threshold, error category, minimized reproducer and CI URL. Do not bless a
  wrong or deferred result, and do not relax tolerances to conceal failures.

First change is intentionally additive and must remain unmerged until the
repository's required checks pass. A failed case is evidence to investigate,
not evidence that the expected math should be changed.
