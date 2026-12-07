# Read-only manufacturing screening (schema 1)

This change references #272, #1059, #640, #641, #645, #646, #652, #655, #658 and #661. It is **partial**: none of the broad parent issues or unfulfilled acceptance conditions should be closed on merge.

## API and usage

```sh
nodes-cli manufacturing-check examples/mesh-fabrication/rounded-box.morph --timeout-ms 10000
```

The CLI uses the same explicit, enabled, nonempty mesh Output selection as export-stl. Its JSON result has a structured report and a human-readable text rendering. The Rust library entry point is `manufacturing_report::inspect(&[&Mesh], Settings, stop)`; callers may set the bed size, thickness threshold, overhang angle, bed tolerance, clearance, layer height, bridge scan spacing, drain diameter and support gap. The CLI uses the default 180 mm cubic bed; this is an example profile, not automatically detected printer hardware. Report part indices are zero-based, in output tree order. Face indices are local to the original input mesh. Positions are in model coordinates interpreted as millimeters (no implicit unit conversion). Surface areas are mm² and volumes mm³.

Findings sort errors, warnings, then information. Status distinguishes checked index topology, approximate geometric evidence, and not evaluated. No pass certifies printability. The report never repairs or modifies a mesh. Invalid/degenerate input, cancellation and oversized aggregate input return errors; individual bounded checks may report unknown instead of partial success. Contact positions are centers of intersecting face bounding boxes, not certified intersection points.

## Coverage and limitations

| Issue | Implemented | Remaining |
| --- | --- | --- |
| #640 | Per-face centroid inward ray sample, minimum sample, indexed face sample array and thin-face locations; shares legacy ray helper | Global true minimum, sphere and locally thin wall oracle, dedicated node and rendered per-face colors |
| #641 | Existing bounded BVH contact counts, one witness pair, point/edge contact warned; separate approximate solid-angle containment screening when no surface contacts are observed | Exact containment/overlap, exporter warning/gate/UI and 100k-face performance measurements |
| #645 | Bounded support centerline candidates from horizontal/steep overhangs to nearest lower surface or bed, endpoint witnesses and warning on truncation | Radius, mesh construction and full collision validation |
| #646 | Two nearby sections at horizontal underside, two-axis scanlines, both-end-supported gap samples | Arbitrary layer path detection, real slicer comparison; G-code speed/fan is intentionally untouched |
| #652 | Six axes and a configurable azimuth/elevation grid, adaptively coarsened to face-work budget; inclined board fixture | Continuous optimum, build-volume-aware ranking and GUI |
| #655 | Negative oriented island volume and bounded shortest sampled drain centerline candidate | Exact containment, hole clearance, connectivity and hole-volume validation; no hole operation |
| #658 | One structured report and text, warning/error first, location and suggested action fields | GUI integration, color counts and graphical overlay |
| #661 | Projected bed area, XY span, count of non-collinear indexed boundary vertices, longest tessellated segment and merged straight boundary run | Nonplanar bed-contact interpretation and material-specific validation |
| #272 | Conservative shelf nesting with XY clearance and build volume; curvature-slope screening | 3D/rotated nesting, fit, full nonplanar toolpath and real printer tests |
| #1059 | Shared read-only mesh API and CLI | GUI/AI binding and exact B-rep integration; see separate #1084 |

Existing APIs reused: mesh_fabrication audit, signed volume and island splitting; mesh_geometry_checks BVH and ray/triangle predicate; print_info overhang, build volume and PLA weight; gcode slice_plane (read-only, unchanged). Existing planar region PR #930 and B-rep diagnosis PR #1084 were not duplicated. No file codec, slicer, G-code writer, or repair kernel changes.

### Limits and uncertainty

16 input parts, 100k triangles, 300k vertices aggregate. Ray tests are capped at 4 million per wall, support, drain and bridge check; contact traversal retains the existing limits. Up to 128 location samples and 128 support candidates per part. Bridge scan caps: 32 underside levels and 128 lines per axis/level; scan spacing is recorded and may exceed the requested spacing to stay within bounds. The bridge detector uses geometric sections, not actual generated extrusion paths. Negative shells and drain centerlines are only candidates, not verified connected cavities. Support centerlines are not printable cylinders. AABB shelf placement is conservative and not a search for optimal nesting. Curved-layer slopes alone cannot certify nozzle clearance or process feasibility. Bed area includes near-bed faces within configured tolerance and is not a physical adhesion model. Material shrinkage and warp are not predicted.

### Reproducible tests (not yet executed in authoring environment)

```sh
cargo fmt --all -- --check
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test --test manufacturing_report_tests -- --nocapture
cargo test --test fabrication_tests
```

The new integration fixtures use analytic blocks (2 mm / 0.6 mm wall), overlap/separation/point contact, a reversed 4 mm internal cube (64 mm³), open mesh, a watertight 20 mm bridge and solid negative control, JSON round-trip and cancellation/limits. The contact confusion matrix test prints actual TP/TN/FP/FN when executed; expected vector is [2,2,0,0], not measured evidence. Thin-wall tolerance expectation is 0.01 mm for these blocks, not a general guarantee. No Windows/Linux runtime, 100k-face timing, real printer, slicer, STL/3MF round-trip or precision certification has been performed in the authoring environment. Draft PR is intentionally not a completion claim.

### Containment and bed-boundary regression additions

`part_contact` remains a surface-contact count. `part_containment` separately screens representative vertices of each edge-connected shell in both directions, using compensated solid-angle winding over the other closed mesh; it requires positive net volume and no detected self/surface contacts. A winding near +1 is a witness candidate; near zero is outside material (including a correctly oriented empty cavity). Ambiguous winding, invalid conditions, or exhausted work are not evaluated, not negative passes. Maximum 16 shells and 4 million triangle evaluations per direction. This is not certified volume overlap or shell validity. The nested-solid versus empty-cavity fixture independently tests this distinction. `warp_hint` retains `longest_boundary_segment_mm` and adds `longest_straight_boundary_run_mm`, merging collinear indexed boundary edges; invalid boundary graphs are unknown. A rotated arch fixture expects a 30 mm merged boundary versus 20 mm longest segment. Support endpoints now use the same location contract as other findings. These new fixtures are authored, not measured until exact-head CI completes.

### Orientation grid and indexed wall samples

`Settings.orientation_step_deg` accepts 5–90 degrees (default 15; older settings JSON defaults to 15). Directions include the six axes and deduplicated spherical grid samples. Requested/effective angular steps and coarsening are reported; at most 384 directions and 8 million two-pass face visits per part. Height uses actual projected vertices, not rotated AABB corners. The ranking is a finite heuristic and does not certify bed fit at each orientation. A 45-degree rotated 20 × 10 × 2 mm plate fixture expects a zero-overhang, 2 mm-high best direction. `wall_sample.metrics.sample_mm_by_face` preserves original triangle order for coloring consumers, in addition to capped locations; this is still a centroid ray estimate, not a true minimum. All these expectations require execution; they are not observed measurements.
