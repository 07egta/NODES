# Independent QuadRemesh quality audit (#1054 / #1078 / #1144)

Inspected main: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5` (2026-12-08 JST).
This branch contains only an independent small-mesh oracle and this design note. No change to production geometry, SubD, editable decimation, shared conversions, dependencies, or existing owner branches. Do not close #1054/#724 or merge based on these results.

## Existing implementation and boundaries

- #1078, head `63e37d6e8cc11959c3bb41bdd3ab77dedb3d753e`, owns `src/quad_remesh.rs`. Native quads, uniform harmonic four-sided single-disk chart, approximate tensor target count, sampled UV correspondence error, and an explicit conservative three-quads-per-triangle partition. The latter is a partition, not face-count reduction or curvature-aligned retopology.
- #1144, head `ea326f923c1f27fca5160eb8a3f182276dbea022`, owns hybrid shape references and conversion provenance. Do not duplicate its evidence/fidelity API. Native quads must not be counted after conversion to legacy triangles; a SubD control cage is not its evaluated limit surface.
- The inspected main tree has neither draft's new module. No integration or product execution is asserted.
- #1078 [Check](https://github.com/07egta/NODES/actions/runs/47822245858) and #1144 [Check](https://github.com/07egta/NODES/actions/runs/47844051928): completed failure at Linux formatting; check, strict Clippy, test and Windows skipped. Both engine performance workflows skipped. These runs do not verify this audit branch.

## Executable independent fixture

```sh
node scripts/quad_remesh_quality_oracle.mjs --self-test
node scripts/quad_remesh_quality_oracle.mjs pair.json
```

Optional Node.js runtime; standard library only, no Cargo dependency. The existing Rust Check workflow does not invoke this script. The algorithm body was executed in the JavaScript tool environment before publishing; the Node CLI wrapper itself was not executed. One comment correcting the valence explanation was changed after the run, without affecting behavior.

The JSON contract is deliberately detached from the Rust API:
```json
{"source":{"vertices":[[0,0,0],[1,0,0],[1,1,0],[0,1,0]],"faces":[[0,1,2],[0,2,3]]},"output":{"vertices":[[0,0,0],[1,0,0],[1,1,0],[0,1,0]],"faces":[[0,1,2,3]]},"target":1,"featureAngleDeg":45}
```

Use zero-based indices and oriented triangles/quads in the same model units. Preserve native quad indices. The oracle computes quad fraction and target-count error, min edge-length ratio, min signed corner sine, diagonal normal angle, face area CV, Euler characteristic, boundary loops and incidence, winding conflicts, extraordinary interior vertices and inferred sharp edges. Source/output surfaces use an explicit AC diagonal for quads. Both directions of nearest point-to-triangle sample max and RMS use barycentric lattice points and centroid, not the product's UV correspondence. Boundary and feature polyline distances sample both directions; an empty/nonempty mismatch is explicit and has no numeric distance. Centroid normal discrepancy is oriented (reversed normals give 180 degrees), with the minimum angle on near ties. Do not use triangle diagonals of warped quads as semantic feature edges: the current feature heuristic intentionally differs for polygon vs triangle inputs.

### Executed results: independent synthetic/reference geometries

Nine self-tests passed (8 geometric cases + invalid repeated index rejection). Units are fixture model units. The partition is an independent mathematical reference of the documented subdivision, NOT a run of #1078. Values displayed below are rounded.

| Case | Quad count | Quad fraction | Min edge ratio | Min corner sine | Shape max | Boundary max | Other result |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Unit square | 1 | 1 | 1 | 1 | 0 | 0 | 1 boundary loop |
| 10:1 rectangle | 1 | 1 | 0.1 | 1 | 0 | 0 | thin despite zero deviation |
| Reversed square | 1 | 1 | 1 | 1 | 0 | 0 | oriented normal error 180 deg |
| Ideal cube | 6 | 1 | 1 | 1 | 0 | 0 | 12 crease edges, 8 extraordinary vertices |
| Cube partition reference | 36 | 1 | 0.333333 | 0.6 | 0 | 0 | 24 crease segments, 16 extraordinary vertices, target error 500% vs 6 |
| Filled square hole | 1 | 1 | 1 | 1 | 0.25 | 0.25 | boundary loops 2 -> 1, Euler 0 -> 1 |
| Flattened peak | 1 | 1 | 1 | 1 | 1 | 0 | boundary alone misses shape error |
| Warped quad | 1 | 1 | 0.707107 | 0.816497 | 0 | 0 | AC diagonal normal angle 60 deg |

The cube partition has 38 vertices (8 originals + 18 edge midpoints + 12 centroids), preserves the source polyhedral locus and feature polylines, yet creates 36 quads vs six ideal cube faces. Quad fraction alone cannot distinguish these outcomes.

Limits: this is a bounded O(n*m) small-mesh audit, not a certified Hausdorff bound, global collision test, manifold vertex-link check, or scalable benchmark. Uniform per-triangle samples are not area-weighted RMS and can miss localized defects; fixed floating point tolerances are not appropriate for extreme coordinates. Boundary loop counts are only degree-two components. No actual NODES wall time, memory, Rust-produced geometry, or CAD accuracy measured. Local cargo/rustc/rustfmt unavailable, direct GitHub clone DNS failed. Node CLI invocation and production adapter are unverified.

## Proposed improvements (owner handoff, no implementation here)

1. Preserve hard features and boundary loops as first-class constraints; compare independent bidirectional distances and topology before accepting. Do not silently close holes or substitute partition on failure.
2. Select integer grid dimensions by evaluating neighboring factor pairs under target and aspect/quality costs, reporting achieved count and error. Keep corners and feature intersections mandatory. Search budget and deterministic tie-break are required.
3. For curved disks, improve positive-weight parameterization and metric-aware spacing; retain rejection of foldovers. Reproject interior vertices to input under boundary and feature constraints, accept smoothing only when sampled error, face normals and quality improve. Report warp separately; optionally sample edge midpoints and refine near curvature/features. Never call sampled maxima certified bounds.
4. Extend to segmented charts only after #1078 is integrated: construct feature-aligned charts, solve integer seam counts, stitch matching samples without T-junctions, audit orientation, manifold vertex links, component count and holes. Closed curved surfaces require singularities/poles and a cross-field or comparable global strategy. No automatic multi-chart or closed-field implementation in this PR.
5. Replace bounded brute-force UV triangle location with an independent 2D index or existing applicable API in the owner's branch; compare counts, errors and elapsed times with identical sampling. Do not modify shared BVH or editor decimation.
6. Integrate fidelity/diagnostics using #1144's accepted API only after it lands. Native quads, triangle preview and evaluated SubD limit must remain distinct. Avoid external algorithms/dependency imports without license review.

## Acceptance gates (proposed, not existing Rhino/NODES specification)

- Analytic square/cube: exact topology and model-unit sampled deviation <= 1e-8 at unit scale; cube crease locus preserved, not necessarily same segment count.
- General accepted output: no inverted/degenerate faces or nonmanifold topology; boundary/feature and shape deviations within explicit caller tolerances; target count error disclosed even when accepted. Do not set a universal target count tolerance before benchmarking anisotropic cases.
- Record min edge ratio, min signed corner sine, warp and area CV; compare candidate with current algorithm on identical input and target. Tune thresholds per chart and geometry scale; no claim that all quads are equally good.
- Add annulus and closed sphere/cylinder charts, crease cube, concave and high-curvature patches, large/small coordinates, deterministic input permutation and cancellation fixtures with actual outputs. Compare sampled nearest-distance and report evidence on Linux/Windows; measure release elapsed median/p95 after warm-up with same hardware/input. Record output counts, source/head/checkout SHA and run URLs.
- Once #1078 builds, an adapter should export Mesh vertices/triangles plus QuadMesh vertices/quads into pair.json, also record product elapsed time and result/error status. Rejected inputs are recorded as rejected, not fabricated geometry. Do not modify the owner branch from this audit.

This is a design and fixture-only proposal; production quality improvement and CI acceptance are not claimed.
