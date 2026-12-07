# ShrinkWrap (CPU voxel envelope)

This is an approximate library operation, not an exact B-rep operation or a
certified offset/Hausdorff solver. Call `crate::implicit::shrink_wrap::shrink_wrap`
with mesh references, point samples, `WrapOptions` and a cancellation callback.
A successful result contains an audited triangle mesh and measured sampled
deviation in model units.

## Parameters

- resolution: 16–64 cells along the padded cubic domain (default 48);
  actual spacing is returned as voxel_size.
- closing_radius: nonnegative approximate closing radius; increasing this can
  seal gaps and connect nearby components. This is not a guarantee about the
  diameter of an arbitrary hole.
- offset: signed displacement of the reconstructed boundary; positive expands,
  negative contracts. Offset is relative to the reconstructed support field.
- point_radius: additional support around point samples, not an exact surface
  reconstruction from normals.
- cavities: Fill floods exterior air and fills every disconnected interior air
  region; Preserve uses per-mesh even/odd parity with union between inputs.
  Preserve requires closed, oriented, nonintersecting mesh shells and rejects
  point clouds/open meshes rather than guessing their intended interior.
- max_sample_deviation: optional nonnegative limit on the maximum of the two
  directed sampled deviations. Exceeding it rejects the result.

## Pipeline and guarantees

Use the existing BVH and triangle closest-point routine to sample unsigned
distance in a normalized padded cube. The support band is 0.875 voxel plus
closing radius (and point radius for point data). Six-neighbour exterior flood
fill establishes occupancy; Preserve checks three representative samples of
each isolated air region against the existing closed-mesh parity routine.
Two separable Euclidean distance transforms give distances to solid and air
sample centres. A half-cell correction, closing-radius erosion, signed offset
and small nonzero iso-value clamp form the field. The existing indexed marching
tetrahedra API extracts the surface; its kernel is unchanged. Existing
fabrication audit rejects boundary/non-manifold edges or vertices, inconsistent
orientation, degeneracies, duplicate faces/vertices and isolated vertices.

The result may contain several disconnected closed components; it is not
necessarily a single connected shell. An open sheet can become a thickened
surface, not an inferred solid. Grid scale and morphology may eliminate thin
walls or merge nearby parts. The nominal zero-offset boundary can have roughly
one voxel of outward bias (not a certified error bound). The cavity counters
refer to flood-fill regions before offset, not necessarily to final topology.
Large offsets or a failed audit produce an error. The shared work budget
bounds nearest-point and parity visits; cancellation is checked throughout the
pipeline, with checks before and after the existing BVH construction.

## Deviation

Deterministically sample at most 2,048 triangle primitives per mesh-source
collection or output collection, using each selected triangle's vertices and
centroid; point primitives contribute their point. Nearest distance is evaluated
against the entire opposing primitive collection. Report sample count,
root-mean-square and maximum in each direction. These are not area-weighted
statistics or a certified Hausdorff distance, and a feature between sampled
positions may be missed. Internal input faces intentionally removed by Fill
can contribute a large source-to-wrap deviation.

## Verification

Rust regression tests cover the distance transform against brute force, cube
offset and deviation, damaged narrow/wide gaps, point-only input, nested cavity
policy, mixed parts/points, cancellation and malformed input. Run:
```sh
cargo test --lib implicit::shrink_wrap::tests
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
```
The authoring environment has no Rust toolchain or direct git network access;
actual Rust compile/test and benchmark numbers must be obtained in CI or a
development checkout. No UI or node registration is included. No changes to GPU,
QuadRemesh, mesh repair or shared isosurface internals; no new dependency.
