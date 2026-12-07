# Real mesh decimation (QEM)

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.

## Contract

The existing `MeshDecimate` node emits a real indexed mesh, not a preview
representation. Its first two port keys (`mesh`, `cell`) and the legacy
cell-clustering behavior are retained for existing projects. Two appended
inputs are available:

- `target`: integer triangle-count upper bound (0 selects legacy mode).
  For a positive target the cell input is ignored. If already at or below
  the target, a validated input is returned unchanged. Otherwise interior
  edge collapse removes two triangles; odd targets may yield one fewer.
  If safety constraints prevent reaching the target, report an error rather
  than silently exceeding the requested bound.
- `max_error`: optional maximum bidirectional sampled surface distance, in
  model units (0 means no limit). A nonzero value requires explicit target
  mode. Failure to meet the error budget is an error, not a damaged mesh.

## Geometry implementation

The geometry-specific implementation lives in
`src/gh_params_mesh/decimation.rs`. The existing display-only QEM in
`crates/sc-geom/src/simplify.rs` inspired the plane quadrics and priority
queue; no display code or calls to display `levels` are modified. No new
dependency; use existing SolidCraft vector, BVH and closest-point primitives.

- Normalize QEM coordinates to avoid translation-dependent plane costs.
  Minimize the summed face-plane quadrics on an edge segment, with endpoints
  and midpoint as alternatives. Queue by cost, length, vertex IDs and parameter;
  invalidate affected one-ring candidates and bound stale queue growth.
- Do not weld coincident but separately indexed vertices. Reject nonfinite
  coordinates, degenerate/duplicate faces, nonmanifold edges/vertices and
  inconsistent input winding. Boundary vertices are pinned exactly (outer
  contours and holes); no boundary edges collapse.
- Require two incident faces and vertex-link equality for each collapse,
  reject duplicate surviving triangles, near-zero relative face area and
  face normal turns greater than 60 degrees relative to both current and
  original face. Check emitted world coordinates as well as using normalized
  positions for the cost. Keep disconnected components; do not discard them.
- Compact unused vertices in the resulting real mesh. The shape budget checks
  nearest distances at triangle vertices, edge midpoints and centroids in
  both directions via BVH. This is a sampled error metric, **not** a certified
  continuous Hausdorff bound. It is checked after simplification; no guarantee
  of finding a different collapse sequence if the budget fails. Global
  self-intersection testing and explicit sharp-crease constraints are not
  implemented. Boundary locking can restrict very aggressive targets.

## Independent validation and measurements

```sh
cargo test --locked --test mesh_decimation_contract -- --nocapture --test-threads=1
```

The tests invoke the actual `gh_params_mesh::run_item(MeshDecimate, ...)`
node, not the display LOD. Their surface-distance oracle uses independent
brute-force plane projection and clamped segment distances, not the
production BVH/closest-point implementation. They check:

- 12 x 12 planar grid (288 triangles): compare legacy clustering against QEM
  at the legacy output triangle count; report input, target, actual count,
  two-sided sampled maximum/RMS error and elapsed milliseconds for each.
  Require exact boundary edges, positive winding, unchanged area and lower
  sampled deviation at the same triangle count.
- Grid with an interior square hole (256 triangles): request 140 triangles;
  check both boundary loops, area and sampled deviation.
- Indexed sphere (512 triangles): request 129 triangles; expect 128, closed
  oriented edges, outward normals and bounded sampled error. Reject a
  deliberately unrealistic error budget; check no-op and deterministic output.
- Bad target/tolerance, impossible target, invalid topology and cancellation.

Elapsed time covers the node call (including validation and optional sampled
error gate); independent error calculation is outside that timing. Timings
are informational and machine/profile dependent, not a speedup assertion.
The exact-head workflow checks out the PR head SHA, verifies it, runs this
test and uploads a SHA-named log. The existing Check workflow is separate and
tests the integration/merge candidate.

## Verification status

The editing environment has no Rust toolchain and cannot clone the GitHub
repository over the network. Consequently no local compile, test, formatting,
or measured Rust timings are claimed. Review CI evidence for the final
head SHA before accepting results; earlier commits/runs are not evidence.
Keep this PR a draft pending successful independent tests, Check, and actual
measurements. The tested inputs are synthetic, not imported production meshes.
