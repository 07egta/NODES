# #1363 / #1375 — output requests and local mesh normals

Base: 29305e2b9b9015ac1143966cab004438eed03623.

## Scope and invariants

- PortDemandEvaluator is opt-in and independent of the existing full PortEvaluator.
  Lowering, complete validation, cancellation, cache keys, Data Tree and the
  output endpoint mapping are reused. Only then is the explicit upstream closure
  retained. For trusted graphs outside the restricted API policy (including
  remote channels, clusters and scripts), use the full evaluator. Safe mode
  rejects the entire document before pruning, even an unused forbidden node.
- Partial evaluation has its own output/cache budget; it is not a transparent
  substitute for whole-document diagnostics, Bake, exports or editor evaluation.
  Unselected branches are evicted by the existing evaluator and may recompute
  when selected again. Sequential adapter remapping resets the partial cache.
  No saved format changes, no new dependencies or unsafe code.
- MeshNormalCache owns an immutable Arc<Mesh>, compares ordered topology and
  coordinate bits, stages dirty faces and their incident vertices, sums in the
  original face order, then commits. Topology changes rebuild. Invalid input and
  cancellation leave the previous snapshot intact. This covers area-weighted
  mesh vertex normals only, not crease-aware viewport normals, adaptive NURBS
  tessellation, persistent B-rep IDs or general local Boolean updates.
  Same-topology updates revalidate only changed coordinates and return ordered
  dirty face/vertex IDs. Topology comparison and change discovery remain O(V+F);
  cache memory is
  O(V+F). This is an explicit reusable API, not yet wired into the renderer.
- NurbsSampleCache reuses fixed native-parameter sample points for nonperiodic
  curves under control-coordinate-only edits, preserving scalar de Boor arithmetic.
  All weights, knots, degree and sample parameters are immutable for the cache.
  Adaptive tessellation and surface normals remain separate.

## Related PRs

#838 modifies legacy demand_eval remote dependency handling; #859 modifies
conditional expression evaluation. #981/#978/#980 modify curve/surface
basis or quadrature evaluation. This change does not touch those files.
Do not close either encompassing issue until the remaining integration and
measurement criteria are met.

## Verification

```sh
cargo test --locked --test local_delta_regressions
cargo test --release --locked --test local_delta_regressions -- --ignored --nocapture --test-threads=1
```

The ignored fixture prints p50/p95 and recomputation counts at several edit
sizes, checks full-result equality and bitwise mesh-normal equivalence.
The candidate fixture compares implementations in one build. The dedicated
local-delta workflow copies only the baseline-compatible fixture into the exact
base checkout, measures the two releases on one runner, verifies exact source
SHAs, and uploads timings and test-process peak RSS on Linux (not on Windows).
No measured speedup or peak RSS is claimed without actual runs.
