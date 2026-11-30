# Ω02 — SMLib / solidcore migration checkpoint

## Source and licensing audit (2026-11-29)
- NVIDIA USD BRep, SMLib and SM_API: Apache-2.0; solidcore uses upstream v1.0.1 at 3fd5b95. See https://github.com/NVIDIA-Omniverse/usd-brep and its THIRD_PARTY_NOTICES.md.
- solidcore: Apache-2.0 derivative, with typed arena topology and explicit kernel state. Preserve its LICENSE, NOTICE, ATTRIBUTION.md and per-file headers when importing any code. See https://github.com/tangency-labs/solidcore/blob/main/ATTRIBUTION.md.
- No upstream source is copied by this PR; the Gauss–Legendre quadrature is an independent mathematical implementation. SmIntegrator.cpp attributes some routines to Numerical Recipes; do not transplant those routines without verifying their specific redistribution rights. No C++ dependency or Cargo dependency is introduced.
- NODES currently uses vendored SolidCraft sc-geom/sc-kernel/sc-sketch and truck. The kernel API hides truck types. Keep this boundary; do not replace the production backend wholesale while the new backend is experimental.

## Audited migration targets
Status below is evidence for selected upstream units, not a full per-symbol audit or a statement that NODES has integrated them.
| Area | Evidence | NODES next action |
|---|---|---|
| Geometry / numerical math | solidcore README: Rust counterpart for every kernel module; mass.integrator partial | use existing types and bounded Result-based math |
| SSI | intersect.surface_intersector_p2 partial; 40 known mismatches in its Nov 4 note | isolate SSI behind a backend adapter and test tangent/coincident/freeform cases |
| B-rep topology and trim | solidcore README: typed topology exists but deferred paths remain | preserve stable IDs, verify loops/pcurves/orientations; explicitly fail on unsupported cases |
| Boolean / solid edits | existing NODES truck boundary already has operations | differential tests on touching, overlapping, disjoint and nested solids before any backend switch |
| Fillet | blend.feature_executive blocked; its record reports 125 pass, 4 fail, 19 C++ rejections of 148 cases | do not adopt as default until failures triaged; compare topology and invariants, not just status |
| Healing / validation | NVIDIA SmApiHealBrep entry point exists; existing NODES healing/sewing | report defects before/after; never silently alter valid topology |
| Offset / sweep | present in scope of both kernels; exact completeness not verified | validate self-intersections, local radii, sweep frames and caps |
| Mass / centroid | solidcore mass.integrator partial; existing NODES measure.rs uses tessellations | first improve untrimmed NURBS area evaluation; later integrate oriented trims and closed-shell volume/moments |

Upstream evidence:
- https://github.com/tangency-labs/solidcore/blob/main/plan/units/mass.integrator.toml
- https://github.com/tangency-labs/solidcore/blob/main/plan/units/intersect.surface_intersector_p2.toml
- https://github.com/tangency-labs/solidcore/blob/main/plan/units/blend.feature_executive.toml
- https://github.com/NVIDIA-Omniverse/usd-brep/blob/3fd5b95/source/SMLib/src/SmIntegrator.cpp
- https://tangency-labs.github.io/solidcore/units/index.html

## Implemented in this PR
- sc-geom mass_quadrature: rational first derivatives, fixed local-support arrays, knot-span subdivision, adaptive tensor Gauss–Legendre 3/5 estimates, explicit finite checks and evaluation/depth limits.
- Tests: translated planar rectangle, rational quarter-cylinder, knot-insertion invariance, invalid tolerance. Error estimate is heuristic, not a proof.
- Development-only SMLib comparison script and Rust example; same mathematical rectangle and cylinder lateral area. No production C++ runtime. The cylinder comparison measures one quarter of the C++ cylinder's lateral area after subtracting its two analytical caps; timing is descriptive, not an equivalent workload speedup claim.
- Not wired to the production B-rep measure path yet. It handles only full rectangular parameter domains, not trimmed faces. It does not compute closed-shell volume or centroid.

## Verification
Not executed in this chat environment: no Rust toolchain or direct GitHub clone access; no installed usd_brep. Run from the repository root:
```sh
cargo fmt --all --check
cargo test -p solidcraft-geom --locked mass_quadrature
cargo clippy -p solidcraft-geom --all-targets --locked -- -D warnings
python scripts/compare_smlib_area.py
```
The last command requires the independently installed NVIDIA usd-brep development package and Cargo. Record its package version and machine/OS, results and timings. Do not merge unverified code. Compare exact shape properties and classify any upstream defects separately from Rust defects.

## Follow-up (issue #259)
1. Inspect existing native NODES area implementation and consolidate the duplicate quadrature code if appropriate.
2. Add oriented trimmed-domain quadrature with analytic/independent reference cases and error diagnostics.
3. Integrate volume and first moments over validated, consistently oriented closed shells; handle cavities and large translations.
4. Add an opt-in solidcore backend pinned to a reviewed revision with notices and conversion tests; keep existing backend as fallback only for explicitly supported operations.
5. Expand the comparison corpus to SSI, trimmings, healing, booleans, fillets, offsets and sweeps; report precision, failures and timing independently.
