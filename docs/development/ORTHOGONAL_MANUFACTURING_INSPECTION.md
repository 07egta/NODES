# Orthogonal manufacturing inspection (partial #640, #641, #655, #272)

`nodes::mesh_geometry_checks::inspection` is a read-only Rust API.
It shares the existing coordinate-plane arrangement and three-axis directed
occupancy sweeps, not the centroid sampling API or a voxel raster.
It does not change the .morph schema, node catalog, exporters, or #1167's
general manufacturing report. #1438 characterizes the stock sampled approach.

- `inspect_orthogonal(mesh, threshold, diameter, stop)`: one minimum
  inward normal chord and diagnostic color per input triangle, global minimum
  of those chords, six-connected enclosed voids with cell volumes, and an
  optional shortest enumerated axis-aligned drain candidate per cavity.
- `inspect_orthogonal_overlap(a, b, stop)`: certified triangle predicate
  contact count, including edge/point contact, separately from coordinate-cell
  material overlap volume and an interior overlap witness. Containment can
  have positive volume and zero surface contacts. No Boolean or repair performed.

The projected triangle is tested against every relevant transverse
coordinate cell for positive-area overlap (strict separating axes and
robust orient2d signs). The inward normal exit distance is constant within
each cell of a valid orthogonal solid. This avoids centroid sampling and
detects narrow positive-area patches. The colors are RGBA values (red below
threshold, muted blue otherwise); viewport/node wiring is not included.
All measurements use model units; callers must supply thresholds in the same units.
A wall at exactly the threshold is not marked thin.

Empty cells touching the domain boundary are exterior. Remaining face-connected
components are cavities. Point/edge-only connections are not treated as usable
drains. Candidates cross a contiguous solid column from a cavity to exterior,
with strict circular clearance inside one transverse cell, and are returned as
centerline endpoints plus diameter. They are not drilled, not globally shortest,
not guaranteed printable, and may be absent even when a wider multi-cell,
oblique, or curved path exists. A cavity remains a warning even with a candidate.
No circular-hole volume-removal tolerance or physical drain validation is claimed.

## Exact vs approximate / rejected input

The coordinate arrangement preserves represented coordinate planes and uses
robust orientation signs; arithmetic/volumes are binary64, not arbitrary
precision. The method applies to valid closed axis-aligned polyhedra, not
arbitrary Euclidean minimum thickness, curved CAD, angled meshes or tangential
zero-area features. The ordinary topology audit and approximate nonadjacent
SAT guard are reused. Shared-index contacts are excluded by that guard;
invalid adjacent-face overlaps are not fully certified. Three occupancy sweeps,
volume agreement, and face/cell consistency reduce but do not eliminate
invalid-input risks. A returned report does not certify a valid solid or
printability. In particular hollow spheres are unsupported and must be reported
as unverified rather than safe. Near tolerance features may be rejected.
For arbitrary meshes the existing sampled thickness remains approximate.
Boundary contact counts are triangle-pair counts, not distinct physical contacts.

The current caps are 20,000 faces and 60,000 vertices per operand, 64 coordinate
planes per axis, 16,384 cells, existing contact/occupancy limits and 4 million
additional inspection work ticks. Cancellation and exhaustion return errors
without a partial report. The 100,000-face regression measures early refusal
only, not a successful contact traversal. #1167 owns general contact witnesses;
STL preflight policy, warning UI, node registration and cancellation at file
commit are still pending, as are nonorthogonal minimum thickness and actual
circular drain construction.

## Reproduction

```sh
cargo test --locked --test orthogonal_manufacturing_inspection -- --nocapture --test-threads=1
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
```

Eight authored integration tests: a 2 mm hollow box (216 cubic units cavity,
784 material); 3x3 square through-cut (18 removed, 766 material, no cavity);
a localized 0.6 wall and 1.85 cavity; two cavities; overlap/containment/touch/
disjoint; invalid, oblique, cancellation and oversized inputs; an analytically
measurable faceted radial shell (explicitly not a true sphere); a component
inside a void without material overlap. Tests are
authored, not locally executed: Rust tools unavailable and direct GitHub
checkout could not resolve DNS in the authoring environment.
An independent JavaScript polygon-clipping oracle compared the strict
positive-area triangle/rectangle predicate on 98,392 nondegenerate integer
triangle/rectangle fixtures from 100,000 seeded draws, with zero mismatches
(area threshold 1e-10). This is a model cross-check, not Rust execution or
an error bound for arbitrary floating-point coordinates.
Existing Linux/Windows Check is required. No timing or passing test result
is claimed until a run reports it.
