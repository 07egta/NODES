# KERNEL EVOLUTION Ω06 — strict Boolean acceptance, increment 1

Base: `b7cce51949ef229eb655bd004d87ee9880d739ac`. This is a safety/acceptance increment, not a replacement SSI or Boolean engine.

## Reference comparison

- [Monstertruck solid](https://github.com/virtualritz/monstertruck/blob/467ac2f50bdca4dd75c6f3d220909443d8853d04/monstertruck-solid/README.md) (Apache-2.0): typed shape-operation errors; modular post-CSG healing. Its [classic intersection implementation](https://github.com/virtualritz/monstertruck/blob/467ac2f50bdca4dd75c6f3d220909443d8853d04/monstertruck-solid/src/transversal/classic/intersection_curve.rs) seeds from mesh interference and reprojects to surfaces. Reprojection alone does not prove coverage.
- [SMLib surface intersector](https://github.com/NVIDIA-Omniverse/usd-brep/blob/9701dd0cf4b8f4fe379290b3032e9407deb220df/source/SMLib/inc/SmSurfaceIntersector.h) (Apache-2.0): crossing, isolated tangency, tangent curve, singular branch and coincidence classifications; [topology intersector](https://github.com/NVIDIA-Omniverse/usd-brep/blob/9701dd0cf4b8f4fe379290b3032e9407deb220df/source/SMLib/inc/SmTopologyIntersector.h) retains both pcurves, 3D curve, types and deviations. Classification and reconstruction must be separate.
- [solidcore SSI notes](https://github.com/tangency-labs/solidcore/blob/43d01b8d600dcc88142fbe6a1314434e3d1fa08a/docs/ssi.md) (Apache-2.0): conservative region exclusion, explicit unresolved tangency and topology-aware goldens. Its published upstream measurement reports 81/119 passing on its primary SSI corpus; not a NODES benchmark. The document also says general curves still use sampled checks and the alternative SSI is not called by the main kernel. Do not treat these as certificates.
- NODES already vendors truck/solidcraft, has an opt-in checked Boolean API, exact predicates in `src/robust_geometry.rs`, and a separate pending certified surface-intersection PR #153. PR #224 concerns mesh Boolean; do not substitute it for native solids. PR #234 covers broader randomized QA. No code copied from references here.

## Increment

- Preserve legacy `boolean_checked` and retry API. Introduce `boolean_strict`: reject truncated/unverified diagnostics and retries that perturb geometry or lack evidence of recovery (including temporary face offsets and bore growth).
- For union/cut candidates check operand-bound containment and sampled source-boundary provenance. Union also checks B's exposed boundary outside A, closing the one-sided validation gap.
- Connect the application binary Boolean path to the strict API; do not use a separate mesh Boolean preview to mark a result closed. An otherwise valid B-rep with a failed display tessellation can now be rejected rather than falsely reported closed. This is an intentional fail-closed trade-off, subject to CI review.
- Native tessellation is used only for necessary rejection checks, not as the result. Success is NOT proof of exact set equality or intersection completeness. No empty output is certified by this increment. Other internal legacy callers (e.g. first_body) are not migrated.
- Independent analytic box tests, adversarial malformed candidates, bounded deterministic contact/near-contact and random offset campaign.

## Verification gate

Local environment has no Rust/Cargo and no Git network; the GitHub connector was used for edits. No compile, tests, success-rate or performance result is claimed. Run:
```sh
cargo test -p solidcraft-kernel omega06_tests
cargo test --test omega06_strict_boolean
cargo test --release --test omega06_strict_boolean strict_contact_campaign -- --ignored --nocapture
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```
Also run existing GUI/bridge Boolean regression suite. Record pass, explicit unresolved, incorrect accepted result, and timings separately. Do not bless regressions or merge without CI.

## Follow-up implementation gates

1. Unify certified broad-phase bounds and exact predicates with #153; closed parameter-space cover must not drop unsolved boxes. BVH candidates are acceleration, never proof by themselves.
2. Native curve/curve, curve/surface and surface/surface analytic cases; track roots, tangency, overlapping domains, singular branch graph, both UV curves and residual bounds. Separate empty, unresolved and invalid statuses.
3. Certified trim classification and atomic B-rep topology reconstruction; preserve face/edge lineage. Validate orientation, adjacency, boundary/parameter agreement, manifoldness, self-intersections; heal only with bounded deviation, never drop a real small feature.
4. Import license-compatible pinned complex STEP fixtures, add thin-wall, holes, tangencies, periodic seams and scale/translation stress. Compare exact independent invariants and report success/accuracy/latency against identical cases across kernels.
