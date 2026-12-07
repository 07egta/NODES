# Laser-cut 2D nesting (first conservative increment)

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. No dedicated laser nesting file or code-search match found on this main. #1167 is a separate 3D manufacturing diagnostic draft; its AABB nesting diagnostic is not a 2D placement solver.

## API and contract

`nodes::laser_nesting::nest(&[Region2], &NestingSettings)` accepts valid closed planar regions, sheet width/height, independent edge margin and interpart clearance in mm, and up to 16 candidate angles in degrees. It returns transformed regions, original indices, chosen rotation, rejected indices, and net material utilization. No dependencies, graph registration, Boolean/intersection, CAM, node canvas, or format changes.

Descending net area, deterministic best short-side fit, guillotine disjoint free rectangles. Each allocated box reserves the requested gap on its positive sides; the virtual sheet is extended by the gap so the far sheet edge does not require extra spacing. Recompute transformed bounds and check every previously placed box and the actual sheet before accepting. Cardinal rotations use exact axis swaps; arbitrary angles use the existing Similarity2. Positive-weight conics and Beziers use a conservative control hull; arcs use the whole supporting circle. Hole curves are preserved. Input geometry is not mutated. Bound input at 512 regions / 16 rotations / 20,000 total segments.

Valid simple regions are a precondition, including valid holes; this is not a new topology validator. Zero gap permits contact. Curved bounds can be loose; no part-in-hole, concave interlocking, multiple sheets, backtracking, common-line cutting, grain automation, kerf compensation, cutting path or manufacturing certification. Floating-point tolerances can reject an otherwise feasible candidate. A failed heuristic placement is not a proof of infeasibility. This is a library API; no user-facing node registration yet.

## Independent fixtures and metrics

- 7 x 3 part on a 3 x 7 sheet: 0% with zero rotation alone; 100% success / 100% utilization with 90 degrees.
- Five 4 x 4 parts on an 11 x 11 sheet, 1 mm margin and 1 mm gap: 4 placed; 80% success; 64/121 utilization.
- Ring and concave polygon: expected 59/135 utilization and all three placed; independent line-vertex bounds, pair separation, index partition and shoelace area checks.
- Two radius-2 circles on 9 x 4 sheet with 1 mm gap: expected center distance at least 5 and utilization 8*pi/36.
- 45 degree rotation, invalid settings, malformed empty region, input limits and empty input.
- Batch of 100 9 x 9 parts on a 99 x 99 sheet with 1 mm gap: expected 100% success and 8100/9801 utilization. Rust harness records elapsed microseconds, not a machine-independent latency threshold. Run with output:

```sh
cargo test --locked --test laser_nesting_tests -- --nocapture --test-threads=1
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
```

These numbers are analytic expectations, not observed native test results. Authoring environment: no cargo/rustc/rustfmt and direct GitHub DNS unavailable. Existing Check workflow must validate the submitted head; no native latency, laser hardware validation or comparison to optimal arbitrary shapes is claimed. Keep draft; do not merge before review.
