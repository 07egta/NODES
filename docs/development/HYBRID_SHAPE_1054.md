# Hybrid shape interchange — #1054 / #724

Base main: db4e2d07ffa13e790e50d19e52a29ba082d2fdcd. This is an incremental library API, not a new saved schema or a replacement geometry kernel.

## Contract

`hybrid_shape::Shape` owns an immutable shared geometry, caller-allocated object/revision reference, display unit, object-level attributes, and requested absolute/angular tolerances. Coordinates and absolute tolerances remain mm, radians for angles. Display units never rescale the source. `from_value` and `to_value` adapt existing node values without copying geometry. Legacy Value does not carry metadata, so callers must retain Shape. IDs are session/document scoped; subshape persistent naming, file persistence, face/vertex UV/material mapping and graph registration are outside this increment. Conversion does not mutate the source and requires a distinct output reference.

| Source | Destination | Fidelity / limitation |
|---|---|---|
| Any | Same representation | Lossless identity, shared payload; prior approximation retained |
| Surface, Solid, B-rep, SubD | Mesh | Approximate existing preview, shared allocation; not a certified chord error |
| Triangle mesh | SubD | Validated triangle control cage, not automatic quad retopology; limit surface changes |
| SubD grid / T-spline | NURBS patches | Exact mathematical re-expression through existing grid/extraction APIs; control/trim/topology semantics not preserved |
| General SubD | NURBS patches | Existing ACC fitting, approximate; unsupported creases/open cases rejected by backend |
| SubD | B-rep | Existing fitting/sewing/capping, conservatively approximate; refuse mesh-only body |
| SDF / Implicit | Mesh | Existing CPU field extraction, approximate; centered clipping cube, resolution 8–64 |
| Other pairs (e.g. Mesh → B-rep or field, patch set → Mesh) | — | Explicit unsupported error, no silent fallback |

Approximation requires opt-in. Neither identity nor an exact re-expression upgrades approximate provenance. The source mesh/preview and output mesh/preview receive indexed topology reports (not a self-intersection proof); optional closed/oriented output requirement. B-rep native closure is distinct from preview topology. Mesh → SubD also measures bounded deterministic bidirectional vertex-to-triangle distances between the input mesh and evaluated preview (not Hausdorff or limit-surface error). Shared previews reuse one topology audit. Unsupported capping and refinement above three levels are rejected. Field vertex residual is sampled on the original field, not a continuous Hausdorff bound. For general implicit fields residual is not a distance, and the SDF property is a caller declaration. Clip-box proximity is only sampled. No certified deviation is fabricated. Metadata tolerance is a request, not an enforced bound; a strict geometric-error acceptance gate is future work.

Payload size counts coordinate/triangle bytes, not capacity, allocator, native body, or peak process memory. `triangular_control_mesh` explicitly reconstructs a triangle control cage, not a smoothed limit surface. No automatic reverse conversion is claimed. Curves and existing exact/analytic surfaces retain their native Value representation. Native patch arrays and callable fields are runtime-only and not added to the legacy node enum or .morph.

## Forms audit

Pinned upstream SolidCraft [feb7a6c](https://github.com/tangency-labs/solidcraft/tree/feb7a6ceaafe7c436fd439ac3932cfeb60b3b636) [Forms docs](https://github.com/tangency-labs/solidcraft/blob/feb7a6ceaafe7c436fd439ac3932cfeb60b3b636/docs/forms.md), [workspace manifest](https://github.com/tangency-labs/solidcraft/blob/feb7a6ceaafe7c436fd439ac3932cfeb60b3b636/Cargo.toml): version 0.57.0, Rust 1.95, MIT OR Apache-2.0; both MIT and Apache license files present. NODES uses Rust 1.88 and already vendors SolidCraft 0.26.0 per [SOLIDCRAFT_CHANGES.md](../SOLIDCRAFT_CHANGES.md). Upstream Forms is experimental and its current workspace defaults involve SolidCore and numerous other crates. No external code, UI, icons, new dependency or upstream text is imported. Reuse existing NODES Cage, grid/ACC/T-spline and the current vendored geometry kernel instead, consistent with #724's clean-room instruction.

Existing Forms nodes in main: Box/Cylinder, subdivision, crease, extrusion, conversion to mesh and B-rep, cage edit, T-spline patch. Existing work not duplicated: #725 plane/quadball, #733 extrusion, #868 limit masks, #1079 region/edge ring editing, #1078 quad retopology, #910 preview sharing in node layer, #1081 ShrinkWrap, #1091 UV attributes. This PR intentionally changes none of their core or node registry paths. Additional Forms primitive nodes, soft-edit coverage, quad cage node input, full node exposure of the new contract, and certified fitting remain open; do not close either issue based on this increment.

## Verification

Integration tests in `tests/hybrid_shape.rs` cover analytic box volume and shared storage, triangle cage roundtrip vs smoothed preview, metadata and cumulative provenance, non-manifold/cancel/invalid input, cylinder seam and height, ACC cube patch count, planar T-spline endpoint/centre fixture, SDF sphere radial error and clipped implicit diagnostics. Tests are authored, not executed in the current environment (no Rust toolchain and direct git clone DNS unavailable). Run:

```sh
cargo fmt --all -- --check
cargo check --locked -p nodes
cargo clippy --locked -p nodes --all-targets -- -D warnings
cargo test --locked -p nodes --test hybrid_shape
cargo test --locked -p nodes
```

Do not merge before target SHA CI passes. Wall-clock/peak-memory benchmarks, general curved B-rep deviation, persistent metadata roundtrip and execution of the independent planar T-spline fixture remain unverified.
