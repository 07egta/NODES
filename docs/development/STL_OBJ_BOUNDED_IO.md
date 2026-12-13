# STL / OBJ bounded I/O

Base: `3fcf10c7d256823d7da57dfde5fd212e77a98422`. Related issue: #261.
Open PRs #471 (OBJ object welding), #541 (ASCII solid welding), #588 (binary
degenerate facets), #595 (ASCII line endings), #704 (export contact diagnostics),
#898 (topology audit) retain their own responsibilities. Their changed paths
and parser hunks were inspected; this task does not change those algorithms.
Shared files require renewed diff checks before merge.

## Scope and decisions

- Binary STL count and byte length are validated before reserving the known
  face array. The number of unique welded vertices is not known in advance.
- All STL/OBJ imports release their weld map before finalization, retain the
  original buffers when already in canonical first-use order, and remap triangle
  indices in place otherwise. Very sparse facet allocations are shrunk.
- Binary STL and OBJ print export borrow prepared meshes instead of copying
  them into graph values. The original tree-based API remains unchanged.
- Binary STL emits a complete 50-byte record in a single buffered write, with
  identical f32 quantization, normal calculation and zero attribute count.
  OBJ enumerates graph meshes only once. Atomic file replacement, topology
  validation, numeric precision and application limits are unchanged.
- ASCII STL uses its existing buffered writer; no changes to mesh repair,
  simplification, renderer, PLY, 3MF, graph or saved schema.
- Binary STL file import now streams 50-byte records through a 64 KiB
  buffered reader, after checking the opened handle's size and header. The
  in-memory and file paths share the same facet loop and builder. Truncation,
  trailing bytes, excessive count and cancellation are rejected.
- ASCII STL and OBJ file input still reads the bounded source into memory.
  Their reader-based streaming migration is intentionally deferred to avoid
  overlapping #471/#541/#595. The small facet-validation insertion from #588
  must be placed in the shared binary facet loop during integration; this PR
  does not duplicate that independent fix.

## Format audit

References: Library of Congress [ASCII STL](https://www.loc.gov/preservation/digital/formats/fdd/fdd000506.shtml),
[binary STL](https://www.loc.gov/preservation/digital/formats/fdd/fdd000505.shtml),
[Wavefront OBJ](https://www.loc.gov/preservation/digital/formats/fdd/fdd000507.shtml).

| Feature | Current behavior |
| --- | --- |
| Binary / ASCII STL | Supported, bounded, normals regenerated on export |
| OBJ positions, positive/negative indices | Supported, coordinates validated |
| Simple planar polygons | Bounded triangulation, not fan approximation; rejects invalid polygons |
| OBJ UV / normal indices | Geometry-only reader ignores them; not preserved or strictly validated |
| OBJ object / group | Writer emits object names; reader currently flattens into one Mesh; #471 handles object welding |
| MTL reference / usemtl | Ignored; no external file or network lookup |
| STL attribute bytes / material | Not interpreted as color |
| Units | STL/OBJ coordinates interpreted as mm; formats do not enforce units |

A common Mesh stores only positions and triangle indices. Strict attribute
round trips need a compatible attribute-aware data model or separate scene
API; do not silently change the current Mesh contract or claim MTL support.

## Reproducible performance protocol

```sh
cargo test --locked --test stl_obj_io_regressions
cargo build --locked --release --example stl_obj_io_benchmark
/usr/bin/time -v target/release/examples/stl_obj_io_benchmark 100000 binary
/usr/bin/time -v target/release/examples/stl_obj_io_benchmark 400000 binary
/usr/bin/time -v target/release/examples/stl_obj_io_benchmark 100000 ascii
/usr/bin/time -v target/release/examples/stl_obj_io_benchmark 400000 obj
/usr/bin/time -v target/release/examples/stl_obj_io_benchmark 1000000 binary
/usr/bin/time -v target/release/examples/stl_obj_io_benchmark 2000000 obj
```

Copy only the benchmark example into a checkout of the baseline for an
equivalent baseline run. Use the same toolchain, release profile, OS, hardware,
disk, and fixture parameters. Repeat at least five times (separate processes)
and record median export/import time, file bytes and peak resident memory.
On Windows record PeakWorkingSet64 from the benchmark process, with the same
release build and independent runs. Report export-only cases separately.
The benchmark verifies face counts and exact coordinate round trips where
the input fits the existing 64 MiB / 250k vertex / 500k triangle limits.
The export limit is 2m vertices / 2m triangles. Large import remains unsupported.

## Verified versus unverified

- Independent JavaScript reference-model comparison of first-use index
  compaction: 10,000 deterministic arrays, 3,355 fast-path and 6,645 fallback
  cases, zero mismatches. This is an algorithm model, not Rust execution.
- Structural accounting (not RSS): streaming a 400k-facet binary STL avoids
  retaining its 20,000,084-byte input array during parsing (64 KiB reader
  buffer plus one facet instead). A second triangle buffer of
  12 bytes per face is eliminated during import finalization. For 400k faces
  that is 4.8 MB (decimal); in the ordered case the second vertex buffer and
  4-byte-per-vertex remap are also eliminated. On prepared binary STL/OBJ
  export, a copy of 24 bytes per vertex and 12 bytes per triangle is avoided.
  A binary STL facet now requests one buffered write instead of thirteen;
  the underlying OS write count is not claimed to improve by the same factor.
- Native Rust execution is unavailable in this chat container (no rustc/cargo;
  GitHub DNS unavailable). Native regression, formatting, CI and benchmark
  results remain unverified; no timings or peak RSS measurements are claimed.
  Do not merge before exact-head checks.
