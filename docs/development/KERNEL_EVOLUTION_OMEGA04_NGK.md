# NGK — Kernel Evolution Ω04 (v0 boundary)

## Decision

Keep the existing NODES mathematical curve/surface implementations and vendored SolidCraft
0.26.0 / patched Truck as the first two adapters. Do not replace the graph Value enum,
file format, Cargo dependencies or existing kernel bridge. New consumers can opt in via
`nodes::ngk`. This is a foundation, not a claim of a completed universal CAD kernel.

## Upstream comparison (README audit, no measurements)

| Candidate | Observed capability | NGK role | Status |
|---|---|---|---|
| [Monstertruck](https://github.com/virtualritz/monstertruck) | Rust Truck fork; active-window spline basis, trimmed tessellation, seam healing, variable fillets, STEP | Candidate for independently benchmarked algorithm ports | No dependency or adapter yet |
| [USD BRep / SMLib](https://github.com/NVIDIA-Omniverse/usd-brep) | C++ kernel, analytic/NURBS B-rep, topology, healing and validation, OpenUSD BrepArray | Reference implementation and offline comparison corpus; not a production C++ dependency | No execution or adapter yet |
| [solidcore](https://github.com/tangency-labs/solidcore) | Safe Rust port and new constructions, analytic/NURBS topology, certificate-aware design; upstream reports deferred paths and experimental 0.0.x API | Candidate for qualified Rust adapter and certified operations | No dependency or adapter yet |
| [Current NODES](../SOLIDCRAFT_CHANGES.md) | Mathematical curves and surfaces plus vendored SolidCraft/Truck, native Body snapshot, checked Boolean | Initial implementation | Wired into opt-in API, CI pending |

Source README blob SHAs: Monstertruck c8c2e6739b4145f40dd738c774650e13e9575804;
USD BRep 19fe5b2c70de5e94da435d83a0fdf86041c4e4a5;
solidcore 25192e382647c871024b137508f0e7ad349a854c.
These are file blobs, not pinned releases or benchmark results. No upstream code copied.

## Contracts

- Keep f64 mathematical curves, analytic/NURBS surfaces, native B-rep bodies, validated
  native rectangular solids, and explicit mesh values as distinct geometry variants.
- A mesh-backed SolidCraft Body is not a B-rep. Display tessellation never becomes
  authoritative geometry. A legacy sampled curve without an exact basis is not promoted.
- Use existing mm/radian tolerance constants; no custom tolerance is claimed to propagate
  to backend internals. Parameter evaluation uses normalized [0,1].
- Explicit backend selection; unsupported operations and unavailable adapters are typed
  errors. Checked Boolean candidates reject approximate, ambiguous and unresolved results.
  Necessary topology and sampled checks are not proof of an exact Boolean.
- Same-backend transfer shares the immutable object. Native rectangular solid -> SolidCraft
  constructs from analytic bounds and checks topology counts. Subshape identity mapping
  and general cross-kernel conversion are not implemented; other conversions fail.
- NGK01 versioned snapshots preserve point/mesh coordinates as IEEE-754 bits, rectangular
  box bounds, or the existing native B-rep binary (SCBREP04). No STEP or mesh roundtrip is
  used to store a B-rep. Only trusted producer snapshots are supported. Curves/surfaces
  explicitly reject serialization until a complete schema for native basis, oriented trim,
  periodicity and procedural definitions is implemented.
- Runtime shape IDs are not persisted and are not face/edge naming. The shape store does not
  overwrite IDs; it caches only point evaluation results, keyed by ID and parameter bits.
  Both shape count and sample count are bounded; total geometry bytes are not yet budgeted.

## PR coordination

Open PR search reviewed at branch creation. Changed paths checked for #235 numeric guards,
#224 mesh operations, #220 explicit tessellation, #218 continuity, #217 curves,
#216 GH curve/surface, #153 intersection, #151 T-spline and #246 persistence.
Only #216 directly shares the module export file. Others change upstream implementations
or tests, not the NGK API. Rebase/merge and CI must revalidate the API against actual main;
none of these PRs was merged by this task. Keep NGK additive while other agents work.

## Acceptance matrix before adopting another backend

Measure release builds on identical hardware, same corpus, tolerances, and features, pinned
commits and warm/cold configuration. Include NURBS rational conic, reversed trim,
repeated/near-coincident knots, periodic surface, trimmed hole, shared seam, analytic sphere,
coplanar/tangent Boolean, small features at large coordinates, open sheet and closed solid.
Record median/p95, peak memory, allocations, failure codes, topology/orientation/trim counts,
independently bounded geometric residuals, and roundtrip metadata/shape identities.
Reject missing or sampled-only evidence for exact conversion; distinguish numerical
candidates from certified results. Preserve unsupported cases as errors, not fallback meshes.
Use upstream license/attribution review before porting any implementation.

## Verification / next steps

`cargo test --test ngk_contract`, `cargo fmt --all -- --check`, and repository CI.
Local execution is unavailable in the authoring environment (no rustc/cargo and no GitHub
network from the shell); tests are written but not reported as passing.

Next: exact curve/surface snapshots; persistent topology naming and provenance; certified
general solid representation; common topology/trim exchange and adapter qualification;
operation-specific performance/accuracy corpora; byte-budgeted caches; staged node migration.
