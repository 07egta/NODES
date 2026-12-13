# Mesh UV projection: independent analytic regression fixture (2026-12-08)

## Ownership and baseline

- Main inspected: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.
- [Draft #1091](https://github.com/07egta/NODES/pull/1091) owns the projection, seam
  and atlas implementation. Reviewed source at
  `aad135a543e76b6e2c81888e0e142a053e80fdbf` (7 ahead / 69 behind main at inspection).
  No edits to its branch, source, or existing tests.
- [Draft #1005](https://github.com/07egta/NODES/pull/1005) owns vertex attributes
  (head `89ce533eb14c91ff5e3210ea2e961fff01c0aa36`). Neither module is in the
  inspected main. No topology, OBJ/glTF codec, renderer, graph, or dependency edits.
- This independent fixture is deliberately staged under tests/fixtures, not a
  Cargo-discovered integration target on main. It must not be counted as a
  passing production test until exercised with the actual UV module.

## Analytic expectations (not computed by the implementation)

| Geometry | Raw UV and orientation | Seam / attribute expectation |
|---|---|---|
| Rotated, translated planar rectangle | U [-1,2], V [-1,3], signed twice-area +12 or -12 after reversing faces | 4 boundary edges, one island, no projection cut, exact vertex column independent of triangle order |
| Closed welded cylinder, four sectors, reference radius 2, height 5 | U [0,4pi], V [-2,3], each triangle signed twice-area 5pi | one longitudinal cut [0,4], 8 boundaries, one connected island, a shared vertex has two U values differing by 4pi; vertex-only export rejected |
| Same cylinder, pre-split indices | Same raw UV and area | 10 boundaries, no projection cut, original coincident positions have independent vertex IDs and UVs |
| Unit octahedron, reference radius 3 | U [0,6pi], V [-3pi/2,3pi/2]; per-sector pole U is sector midpoint; both hemispheres positive winding | 8 meridian cuts, no boundaries, 4 islands, vertex-only export rejected |
| Exact antipodal edge on cylinder / sphere | Axis / center intersects edge at t=1/2; longitude is undefined there | Explicit UndefinedProjection, not a fabricated UV interpolation |
| Near-antipodal cylinder | U = pi - atan(1e-6) at second corner; third U = pi/2, no axis crossing | Accepted, negative signed winding for this input order |

After packing, tests also check every corner is finite and inside the unit tile
with the specified 4/1024 margin, and that orientation is preserved. Raw
coordinates are in model units, not normalized [0,1]. A raw seam corner may
legitimately use a complete turn instead of zero.

## Reproduced defect and proposed local correction

At #1091's inspected head, project_face checks singularity only at vertices,
then accepts a longitude span <= pi + 1e-12. For the cylinder fixture, angles
are exactly 0, pi, pi/2 and the edge midpoint is (0,0,0.5); for the sphere
fixture the midpoint is the origin. A direct JavaScript binary64 evaluation
of the angular branch confirms span pi and acceptance. This is a formula
reproduction, not a compiled NODES run. The two singular-edge regressions
encode the proposed fail-closed contract and are expected to fail on that head.

Recommended change for the existing owner, limited to project_face:
- Check non-pole projected edge endpoints for axis crossing before unwrapping.
  Normalize each XY direction with hypot; use an appropriate robust 2D
  determinant sign and negative dot product to identify antipodal collinear
  directions. Do not use an arbitrary angular epsilon that also rejects the
  near-antipodal noncrossing control. For uncertain predicates, fail explicitly
  or report an unsupported chart, never fabricate coordinates.
- For cylinder faces, also reject a radial-origin interior intersection. The
  existing longitude-span rejection handles many such cases but is not an
  exact predicate. For spheres, reject center-crossing faces and define the
  policy for non-vertex poles intersecting edges/interiors separately; existing
  true pole corners retain their per-face longitude convention.
- Preserve the reference radius, face/corner order, right-handed frame,
  existing explicit seam metadata and source Arc identity. Do not silently
  split or weld source vertices. Treat near-axis precision and chart
  ambiguity as explicit limits, not certified geometry predicates.

## Attribute integration design (not implemented)

The inspected main Mesh holds positions and triangles only. #1005's
AttributedMesh::set_uvs accepts a single UV per original vertex. Keep
UvLayout::vertex_uvs as a lossless-only adapter: the welded case must fail
with VertexSeam, the already-split case must succeed, and explicit seam
metadata must not be silently discarded by callers. No attribute averaging.

A future corner attribute should key UV by (original triangle index,
corner 0..2) with explicit source identity, cardinality and finite-value
checks. Per-corner interpolation uses that face's UV triple. A later export
adapter may construct a derived buffer keyed by (original vertex ID, UV
identity, other discontinuous attributes), preserving a reverse mapping;
the original mesh remains unchanged. Attribute API, persistence and codecs
require their own coordinated work; none are part of this fixture.

## Reproduction and validation status

On a disposable checkout with #1091's API present (and after checking the
dependency head), copy the staged test to the root tests directory:

    cp tests/fixtures/mesh_uv_projection_oracles.rs tests/mesh_uv_projection_oracles.rs
    cargo fmt --all -- --check
    cargo test --locked --test mesh_uv_projection_oracles
    cargo check --all-targets --locked
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --all-targets --locked

Use git restore/remove only on the disposable checkout when done. The two
singularity regressions are intentionally not ignored; resolve with the
projection owner rather than weakening the expected result. Once the UV
module merges, move the fixture into tests/ and run it normally. Main-only
CI cannot verify the staged fixture or the proposed implementation.

[Exact dependency Check](https://github.com/07egta/NODES/actions/runs/47823449958):
Linux failed at rustfmt; check, strict Clippy and tests were skipped; Windows
skipped. Local rustc/cargo/rustfmt absent and GitHub clone DNS failed, so no
compiled Rust run or timings claimed. Do not merge this as a verified UV
implementation; keep the dependency and the production test status explicit.
