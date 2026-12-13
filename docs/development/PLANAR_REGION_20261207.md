# Planar region foundation — 2026-12-07

Base main: 3fcf10c7d256823d7da57dfde5fd212e77a98422. Related #272 (manufacturing, partial scope only). Existing PR #283 added point Delaunay, #193 exact planar predicates, #117 translated polygon area. Open #705 (G-code contours), #860 (NURBS trim mass), #826/#827 (native trim topology), #566 (curve orientation) are outside this work. Checked 181 open PR titles and selected relevant file diffs; #777/#778 also edit shared manifests. No claim of exclusive file lock.

Scope: new 2D region library and Rust example; minimal public module export and manifest/lock entry for existing locked clipper2-rust 1.3.0 (BSL-1.0, already present through manifold-rust), reuse existing spade 2.15.1. No modifications to 3D Booleans, offsets, NURBS or existing import triangulation. No new node IDs or graph/persistence changes.

Plan: explicit local integer grid, bounded coordinate range, caller-selected fill rules, hole-aware regularized Boolean results; exact integer containment/area/topology checks, constrained triangulation with area and boundary audits; arbitrary plane projection with explicit distance tolerance. Document quantization and distinguish valid region from laser-cut-safe boundary.

Validation pending. The connector can edit GitHub but local shell has no Rust toolchain and cannot resolve GitHub; do not claim compilation or industrial certification without checks on the target commit.

## Implemented API

- `Grid::new(step)`: caller-selected spacing, 1e-100 to 1e100 caller units. Coordinates after rounding must be within ±1e12 grid units; choose a nearby origin and an appropriate spacing.
- `Grid::validate_contours`: raw contour geometry inspection. Explicit repeated closing points and consecutive exact duplicates are removed; nonfinite coordinates, collinear rings, quantization-collapsed distinct vertices, crossing and overlapping edges, backtracking and T-junctions are rejected. Shared endpoints are inspected for crossing vs. tangency. Validation is not a kerf or minimum-clearance certification.
- `Region::from_contours`: explicit EvenOdd or NonZero regularization via Clipper64. `Region::boolean`: union, difference and intersection of already normalized operands on the same grid. Only caller-selected repair may split self-crossing contours or remove zero-area regions. Empty results are legitimate. The caller must use the same plane frame and units.
- Output rings are canonicalized by rotating to the lexicographically smallest vertex and sorting; outer/island rings CCW, holes CW. Existing grid vertices on edges are inserted, repeated contact vertices are split into cycles, and exact integer segment/containment checks reject inconsistent topology. Point-touching loops are distinguished from disjoint cut paths.
- `Region::contour_info`: immediate parent, nesting depth, signed twice-grid-area and hole flag. `locate` distinguishes inside/outside/boundary **after snapping the query**. Area predicates use i128 and are exact on represented integer coordinates.
- `Region::triangulate`: Spade CDT with a non-panicking conflict callback, deterministic vertex ordering, rational-centroid winding filter, exact area and oriented boundary audit. Does not reuse the simple-polygon import routine or the B-rep tessellator.
- `PlaneFrame`: explicit orthonormal frame, projection requires a caller-provided perpendicular tolerance; lift returns 3D points. Binary64 projection/round trip is not exact and does not recover detail lost in world-space representation.

## Numerical contract and limitations

A grid is a modeling decision, not an exact-real geometry claim. Input coordinate rounding has nominal component error at most half the step (plus binary64 division/multiplication error). Clipper constructs intersections on the integer grid: near-degenerate features, topology changes and very small resulting pieces may be lost. No global Hausdorff or engineering error bound for arbitrary Boolean results is certified. Exact area, winding and orientation concern **returned grid geometry**, not the original unquantized shapes. The code rejects distinct authored vertices collapsing to the same snapped location within one operand; that does not detect every possible sub-grid feature. Callers must choose spacing relative to smallest meaningful feature and independently verify the result.

The combined input and audited output limit is 4096 vertices. Pair checks and nesting inspection are quadratic; Clipper and Spade library calls are bounded by input size, not a strict wall-time or peak-memory budget, and are checked for cancellation immediately before and after, not during library execution. No worst-case performance or cross-platform bit-identical result is claimed. Result order is canonicalized, but different operand orders near rounding ties need not yield identical geometry. Point contacts may be valid area topology but are not disjoint laser-cut paths. No kerf compensation, machine-specific settings, minimum web width, nesting solver, curve approximation, UI node registration, .morph project or fabrication-machine verification is included.

## OSS decision

Use the already locked clipper2-rust 1.3.0 (Boost Software License 1.0; previously a transitive dependency of manifold-rust) directly rather than writing a polygon arrangement implementation. The public Clipper64 API documents status-returning execute, integer paths, and winding policies: https://docs.rs/clipper2-rust/latest/clipper2_rust/engine_public/struct.Clipper64.html (retrieved public docs displayed 1.2.0; compilation against locked 1.3.0 remains required). The existing locked spade 2.15.1 provides constrained Delaunay and try_bulk_load_cdt: https://docs.rs/spade/2.15.1/spade/struct.ConstrainedDelaunayTriangulation.html. Existing source src/generative/spade_planar.rs uses unconstrained point Delaunay, not hole-aware region triangulation. i_overlay is another overlay implementation, but adding a new dependency family was unnecessary for this initial path. Cargo.toml adds one direct dependency; Cargo.lock adds only the root package dependency edge. No version/checksum/license change. Reconfirm third-party notices during CI review.

## Regression and fabrication sample

Unit tests cover rectangles (625 deterministic integer translation pairs with analytic area oracle), disjoint/empty operands, edge and point contact, tangent holes, self-intersecting bow-tie, winding, nested island, hierarchy, micro-scale geometry, duplicate and invalid input, nonplanar points, large translation, diagonal intersection, repeatability, vertex budgets and cancellation. Tests are authored but **not executed locally**.

The Rust example constructs a dimensioned 120 × 80 mm plate minus one 40 × 20 mm opening and four 5 × 5 mm mounting openings. Nominal area 8,700 mm²; the example checks area and disjoint loops, triangulates, then emits an SVG with mm dimensions and closed paths. It is a geometry demonstration, not a machine-ready cut job. Review actual material and kerf separately.

```sh
cargo fmt --all -- --check
cargo check --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked planar_region
cargo run --locked --example laser_cut_panel > panel.svg
cargo test --locked
```

Local toolchain unavailable and direct clone DNS fails. PR #930 remains Draft until exact-head CI and tests are verified. Shared lib.rs changes with #933/#936 and manifest changes with #777/#778 require integration review. No changes were made to those PRs or to main.
