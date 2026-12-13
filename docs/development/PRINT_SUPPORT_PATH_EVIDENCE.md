# Finite-radius support and path bridge evidence

Refs #645, #646, #652, #661, #272 (partial, do not close). Independent from
main at `29305e2b9b9015ac1143966cab004438eed03623`.
[Draft #1167](https://github.com/07egta/NODES/pull/1167) already owns the
manufacturing report, support centerlines, section-sampled bridges, orientation
grid and warp hints. This change does not edit that draft, its paths, the
slicer, writer, NodeKind or project format.

## New library API

- `print_info::support_columns::propose_columns`: explicit bed plane in mm,
  angle from vertical (same strict threshold as OverhangCheck), 16-sided
  outward-oriented closed meshes, top and non-bed bottom gap, lower
  surface selected by vertical centroid ray. A finite-radius enclosing box
  is checked using the existing certified triangle-contact predicate; model
  vertices inside the box and approximate solid-angle containment are also
  rejected. An off-axis collision cannot be accepted merely because its axis
  is clear. All returned columns are proposals only, not production supports.
- `print_info::bridge_paths::inspect_bridges`: inspect planned horizontal
  path runs with the preceding geometric slice, preserving even-odd holes
  and islands. Intersection parameters split the straight run into intervals.
  Only gaps bounded by two interior intervals are candidates. A resampled
  straight 20 mm gap is not split into smaller false spans. Path index, layer,
  inclusive run edge range, endpoints and length are returned; the run edge
  range may include anchored portions. G-code is not changed.
- Independent inclined plate fixture verifies the existing strict overhang
  rule at 45 degrees and the difference from the flat placement at 30
  degrees. The full orientation ranking, bed area and warp reporting remain
  in #1167; no competing implementation.

## Assumptions and limits

All coordinates are interpreted in mm, not inferred units. Columns are
bounded to 20,000 triangles, 60,000 vertices, 32 examined candidate faces,
and coordinate magnitude 1e6 mm; the existing contact BVH also enforces its
own per-call budgets. Cancellation is checked throughout. Truncation and
rejected counts are explicit. Exhausted contact budget is an error, not
success. Each proposal is a separate mesh and is never inserted in a print
job automatically. Surface separation uses a conservative enclosing square
prism, not a nearest-distance calculation; it rejects some safe cylinders.
Solid-angle containment and nonadjacent self-contact screening are approximate;
a valid outward-oriented non-self-intersecting solid is assumed. No claim of
complete coverage, enclosure drainage, removal accessibility, minimum support
density, nozzle clearance, material adhesion or physical safety. Closed
cavities can still receive unusable candidate columns. Multiple columns
are screened for mutual overlap. A sloping roof may require a larger gap
or smaller radius; this implementation rejects uncertain collisions.

Bridge checks are bounded by 2 million edge/interval operations and 20,000
returned spans, plus existing job size limits. The preceding slice is only
a proxy for deposited material; sparse infill can leave the apparent anchors
unsupported. Input contours must be valid simple non-crossing polygons;
this API does not independently certify topology. Boundary, cantilever,
nonplanar and stored closed-seam cases are conservatively omitted or counted
as ambiguous/skipped. Actual extrusion width, fan/speed overrides and splitting
G-code moves are not implemented. The report never authorizes printing.

No material-specific warp prediction or physical measurement was performed.
Existing #1167's projected bed area/corners/longest edge are geometric
metrics; warp advice is a heuristic, not a measured risk or prediction.
The GUI/node registration, shared reporting integration, real slicer/print
validation and selective bridge speed/fan output remain open acceptance
criteria. No production file codec or dependency changes.

## Verification

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test print_support_fixtures
```

Fixtures: floating slab reaches actual bed with 0.2 mm tip gap, outward
watertight column and analytic polygonal volume, lower pier with bottom
gap, off-axis obstruction, on-bed negative control, cap/cancel/open mesh,
45-degree inclined plate vs flat, resampled 20 mm bridge, solid lower slice,
hole, reverse direction, boundary, cantilever, nonplanar and invalid slice.
These are analytic expectations, not measured printer data. Rust toolchain
and repository checkout are unavailable locally; CI is required to establish
actual compilation and fixture results.
