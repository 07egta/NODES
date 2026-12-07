# Hybrid shape interchange — #1054 / #724

Base main: db4e2d07ffa13e790e50d19e52a29ba082d2fdcd. This is an incremental library API, not a new saved schema or a replacement geometry kernel.

## Contract

`hybrid_shape::Shape` owns an immutable shared geometry, caller-allocated object/revision reference, display unit, object-level attributes, and requested absolute/angular tolerances. Coordinates and absolute tolerances remain mm, radians for angles. Display units never rescale the source. `from_value` and `to_value` adapt existing node values without copying geometry. Legacy Value does not carry metadata, so callers must retain Shape. IDs are session/document scoped; subshape persistent naming, file persistence, face/vertex UV/material mapping and graph registration are outside this increment. Conversion does not mutate the source and requires a distinct output reference.

| Source | Destination | Fidelity / limitation |
|---|---|---|
| Any | Same representation | Lossless identity, shared payload; prior approximation retained |
| Surface, Solid, B-rep, SubD | Mesh | Approximate existing preview, shared allocation; not a certified chord error |
| Triangle mesh | SubD | Validated triangle control cage, not automatic quad retopology; limit surface changes |
| SubD grid / T-spline | NURBS patches | Exact mathematical re-expression through existing grid/tensor/extraction APIs; regular T-spline retains a single tensor surface, T-junctions yield multiple patches; trim/topology semantics not preserved |
| Single supported NURBS patch | SubD | Exact mathematical T-spline re-expression via existing odd-degree backend (not a Catmull-Clark fit); 4096 control-point budget before/after clamping, no automatic joining or trim inference |
| General SubD | NURBS patches | Existing ACC fitting, approximate; unsupported creases/open cases rejected by backend |
| SubD | B-rep | Existing fitting/sewing/capping, conservatively approximate; refuse mesh-only body |
| SDF / Implicit | Mesh | Existing CPU field extraction, approximate; centered clipping cube, resolution 8–64 |
| Mesh | PointCloud | Approximate vertex-only sampling; faces and their correspondence are discarded |
| Voxel backend | Mesh | Explicit approximate boundary extraction, subject to mesh audit; no claim about original scan accuracy |
| Other pairs (e.g. Mesh → B-rep or field, patch set → Mesh, PointCloud → Voxel) | — | Explicit unsupported error, no silent fallback |

Approximation requires opt-in. Neither identity nor an exact re-expression upgrades approximate provenance. The source mesh/preview and output mesh/preview receive indexed topology reports (not a self-intersection proof); optional closed/oriented output requirement. B-rep native closure is distinct from preview topology. Mesh → SubD also measures bounded deterministic bidirectional vertex-to-triangle distances between the input mesh and evaluated preview (not Hausdorff or limit-surface error). Shared previews reuse one topology audit. Unsupported capping and refinement above three levels are rejected. Field vertex residual is sampled on the original field, not a continuous Hausdorff bound. For general implicit fields residual is not a distance, and the SDF property is a caller declaration. Clip-box proximity is only sampled. No certified deviation is fabricated. The ordinary conversion treats metadata tolerance as a request. `convert_checked` explicitly selects an acceptance gate: bidirectional vertex-to-triangle samples, declared SDF vertex residual (reject sampled clip-box contact), or certified continuous bound. Gates fail closed on absent evidence; only a lossless identity can pass without an error measurement (except the SDF-specific gate). The first two gates are not continuous error certificates. A declared SDF is not independently proven; its one-way residual does not cover missing features. Neither sampled gate verifies angular tolerance or earlier approximation. No current approximate route provides a certified bound.

Payload size counts coordinate/triangle bytes, not capacity, allocator, native body, or peak process memory. `triangular_control_mesh` explicitly reconstructs a triangle control cage, not a smoothed limit surface. No automatic reverse conversion is claimed. Curves and existing exact/analytic surfaces retain their native Value representation. Native patch arrays, callable fields, point clouds and voxel backends are runtime-only and not added to the legacy node enum or .morph. `PointCloud` is an immutable Arc-backed positional view using existing `point_cloud::Point` and MAX_POINTS; per-point colour/normals/scan IDs are not supported by this view. The `VoxelBackend` trait retains an externally supplied immutable native payload and exposes pitch, occupied-cell count and explicit boundary extraction without duplicating voxelization or repair. Occupancy metadata is not a memory estimate. #806 already owns attributed sparse occupancy and is not merged into main; wiring its real backend, PointCloud → Voxel and per-point correspondence remains blocked on integration. No fake voxelizer or silent centroid-as-occupancy fallback is provided. The one-cell fixture checks the interface and analytic 8 mm³ volume only, not the #806 engine.

## Forms audit

Pinned upstream SolidCraft [feb7a6c](https://github.com/tangency-labs/solidcraft/tree/feb7a6ceaafe7c436fd439ac3932cfeb60b3b636) [Forms docs](https://github.com/tangency-labs/solidcraft/blob/feb7a6ceaafe7c436fd439ac3932cfeb60b3b636/docs/forms.md), [workspace manifest](https://github.com/tangency-labs/solidcraft/blob/feb7a6ceaafe7c436fd439ac3932cfeb60b3b636/Cargo.toml): version 0.57.0, Rust 1.95, MIT OR Apache-2.0; both MIT and Apache license files present. NODES uses Rust 1.88 and already vendors SolidCraft 0.26.0 per [SOLIDCRAFT_CHANGES.md](../SOLIDCRAFT_CHANGES.md). Upstream Forms is experimental and its current workspace defaults involve SolidCore and numerous other crates. No external code, UI, icons, new dependency or upstream text is imported. Reuse existing NODES Cage, grid/ACC/T-spline and the current vendored geometry kernel instead, consistent with #724's clean-room instruction.

Existing Forms nodes in main: Box/Cylinder, subdivision, crease, extrusion, conversion to mesh and B-rep, cage edit, T-spline patch. Existing work not duplicated: #725 plane/quadball, #733 extrusion, #868 limit masks, #1079 region/edge ring editing, #1078 quad retopology, #910 preview sharing in node layer, #1081 ShrinkWrap, #1091 UV attributes. This PR intentionally changes none of their core or node registry paths. Additional Forms primitive nodes, soft-edit coverage, quad cage node input, full node exposure of the new contract, and certified fitting remain open; do not close either issue based on this increment.

## Verification

Integration tests in `tests/hybrid_shape.rs` cover analytic box volume and shared storage, triangle cage roundtrip vs smoothed preview, metadata and cumulative provenance, non-manifold/cancel/invalid input, cylinder seam and height, ACC cube patch count, planar T-spline endpoint/centre fixture, SDF sphere radial error and clipped implicit diagnostics. Additional tests cover vertex-only cloud sampling and shared identity (96 bytes for four points), a one-cell backend adapter, both sampled/error-certification gate failures, declared SDF residual rejection for implicit/clipped fields, and a nonunit-weight bicubic NURBS/T-spline roundtrip with independent Bernstein midpoint expectation (105/73, 114/73, 72/73 mm), homogeneous controls and sampled positions. The roundtrip requires a single supported tensor patch; general multi-patch reconstruction is unsupported. Tests are authored, not executed in the current environment (no Rust toolchain and direct git clone DNS unavailable). Run:

```sh
cargo fmt --all -- --check
cargo check --locked -p nodes
cargo clippy --locked -p nodes --all-targets -- -D warnings
cargo test --locked -p nodes --test hybrid_shape
cargo test --locked -p nodes
```

Do not merge before target SHA CI passes. Wall-clock/peak-memory benchmarks, general curved B-rep deviation, persistent metadata roundtrip and execution of the independent planar T-spline fixture remain unverified.
