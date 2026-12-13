# UV texture mapping / テクスチャ UV

## Scope

The public Rust API in src/uv_mapping.rs operates on an immutable, shared
model::Mesh (Arc). It does not edit vertices or triangles, add a graph value,
alter persistence, render materials, or perform manufacturing development.
No new dependencies. The initial implementation is deliberately a projection
and atlas tool, not a general purpose LSCM/ABF/xatlas-style unwrap solver.

## Projection and seams

- Right-handed orthonormal frame, with explicit origin and XYZ axes.
- Planar: local X/Y in model units.
- Cylinder: U = reference radius * longitude; V = local Z. No cylinder-axis
  vertices. The positive local X direction defines the angular seam.
- Sphere: U = reference radius * longitude; V = reference radius * latitude.
  Pole U is the mean of the other locally unwrapped corner angles, so a pole
  can have several UVs. The center is undefined. Faces spanning more than
  half a turn after unwrapping are rejected rather than stretched across the
  seam. The reference radius is supplied by the caller, not inferred.
- Box: dominant signed local face normal selects one of six planar projections.
  Axis ties use a fixed order. No geometry transformation.
- Each triangle has three UVs in its original corner order. Explicit seams
  use original undirected edge indices. Adjacent faces with different
  corner UVs or box directions are cut automatically; boundaries and
  nonmanifold edges are recorded and not traversed. Chart labels are stable
  for the same input ordering. A nonseparating explicit edge is recorded
  but does not force the surrounding connected component into two islands.

## Packing and analysis

PackOptions specifies square texture resolution and per-island padding in
pixels. A deterministic height-sorted shelf heuristic packs axis-aligned
island bounding rectangles in the unit tile. All islands share one isotropic
scale; no chart is individually stretched to fill its rectangle. Padding
is applied on each side, so neighboring rectangles have twice the requested
padding between their content. There is no rotation, arbitrary polygon
packing, multi-tile packing, or guarantee of globally optimal occupancy.
The algorithm tries a bounded number of scales and reports infeasibility
rather than overlapping rectangles. A zero-width/height projected chart
can be represented, but is reported as degenerate by analysis; an atlas
with no positive chart extent cannot be packed.

Distortion reports per-triangle 3D and UV area, relative area scale
(area_uv / area_3d divided by the atlas-wide area ratio), geometric mean
texels per model unit (sqrt(area_uv / area_3d) * texture resolution), zero
UV-area triangles and negative UV winding. This is area-density analysis,
not a conformal/angular distortion certificate or global orientation proof.
UV areas are summed per triangle and can double count overlapping faces.

Overlap detection uses an X-axis bounding-box sweep and triangle clipping.
Positive intersection area above a caller-supplied normalized UV area
threshold is reported; shared boundaries alone are not an overlap.
It examines same-island pairs as well as different-island pairs. It uses
binary64 arithmetic, not exact predicates, so choose a meaningful tolerance
for near-coincident or tiny UV triangles. The explicit pair budget bounds
the candidate scan; incomplete reports cannot certify an overlap-free
atlas. Up to 32 example original face-index pairs are returned. Packing
does not repair intra-island overlap.

## Existing attributes: integration boundary

At the inspected main SHA b6adb9e7688104acc1971ac87c617ca8b9fc0699,
model::Mesh has only vertices and triangles. PR #1005 owns the proposed
AttributedMesh vertex attribute API; it is not merged and explicitly does
not support per-corner seams. This PR therefore compiles independently
of it and never edits that API. UvLayout::vertex_uvs checks the Arc identity
and returns the exact Vec<[f64; 2]> column only if all incident corners
agree at each original vertex and each vertex is referenced.

Once #1005 is integrated, a caller can connect the lossless subset using:
    
    let mut attributes = AttributedMesh::new(layout.mesh().clone(), stop)?;
    let column = layout.vertex_uvs(attributes.mesh(), stop)?;
    attributes.set_uvs(column, stop)?;

This is an integration example, not a compiled adapter on current main;
the caller's error type must support conversion from both APIs. For seams,
retain the corner layout. Do not silently average UVs or split/modify the
source mesh, and do not discard cut metadata when it is needed. A future
corner-attribute channel, material/render and UI integration are separate
work.

## Validation and resource limits

Uses existing MAX_VERTICES and MAX_TRIANGLES; bounds seam count and rejects
nonfinite/out-of-range coordinates, invalid indices, degenerate original
triangles, invalid frames/radii and undefined angular projections. Long
loops poll caller cancellation; sorting itself is not interruptible.
Memory grows linearly in vertices, faces, edges and charts; packing uses
at most 40 binary-search iterations, overlap worst-case work is limited by
the caller's pair budget. Allocation and runtime on target Windows hardware
have not been benchmarked. Large coordinate/radius inputs beyond 1e100 are
rejected; binary64 is not an exact geometry predicate.

Tests cover rotated planar frames, explicit and angular seams, sphere poles,
six box charts, chart spacing, same-island positive overlap, zero-budget
reports, independent analytic area and density, nonmanifold edges, invalid
inputs and cancellation. Run:

    cargo fmt --all -- --check
    cargo check --all-targets --locked
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --lib --locked uv_mapping
    cargo test --all-targets --locked

The authoring environment had no rustc, cargo or rustfmt and could not resolve
github.com for a local clone; no local Rust checks or target-machine
measurements were run. Keep the PR in draft until the exact head passes
required Linux/Windows CI. Do not close the parent Issues on this increment.
