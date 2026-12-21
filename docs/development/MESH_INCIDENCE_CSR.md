# Compact mesh incidence queries

## Scope and design

Base: `f19b5ba7308be052fc06a8657c065667c6e0b027`. The original four indexed
incidence nodes from #255 perform a complete face scan per invocation, after
validating the mesh. The existing editing edge map in `mesh_tools.rs` stores
oriented uses and third corners, which editing operations need. It is not
replaced. Keep #889 (remesh), #723 (mesh analysis), #898 (print statistics and
viewport), #894 (preview normals), #937 (graph result cache) and #976 (scheduler)
separate.

Build a vertex-to-face CSR (compressed sparse row) with two contiguous u32
arrays. Count, prefix sum, fill in original face order, and restore offsets
in place. For V vertices and F triangles, construction is O(V + F), with
4(V + 1 + 3F) bytes of logical index data. The existing scan uses no persistent
index, so this is a deliberate memory/time tradeoff for repeated queries.

- Vertex-to-face: O(1) row lookup, plus output size.
- Vertex neighbours: inspect only incident faces, sort/deduplicate vertex IDs.
- Edge-to-face: intersection of two sorted vertex rows; merge similar-sized
  rows, binary search in the larger row for a skewed pair.
- Face-to-face: union of three edge queries, deduplicated and sorted, excluding
  the selected face. Non-manifold edges return every incident face; no
  materialized quadratic face-neighbour table.
- Cache one validated immutable Arc<Mesh> identity using Weak<Mesh> and an Arc
  to the index. Weak identity does not retain the Mesh or permit stale hits
  after Arc::make_mut. The lock is not held during construction or queries.
  Independent simultaneous misses can build duplicate temporary indexes,
  and alternating meshes may miss the one-entry cache. Cold single queries
  may be slower than a scan.
- Keep existing node limits, validation, IDs, output ordering and output budget.
  The independent index admits up to 10M triangles and 30M vertices. The
  application's 500,000 triangle and 250,000 vertex caps are unchanged;
  **10M is a low-level stress target, not an application import/edit guarantee**.
  Cancellation is checked in bounded loops, except allocation/zeroing itself.

## Local algorithm proxy measurement (not Rust/NODES timings)

No Rust compiler or direct GitHub network is available in the authoring
container. To compare the candidate data layouts, run an isolated optimized
C++17 proxy in the same Linux container (g++ -O3). This is not shipped runtime
code or a native Rust benchmark. It uses a 1000-column rectangular triangle
grid, 500 or 5000 cell rows; 1M/10M triangles. Hash uses an unordered map of
vertex ID to face vectors; sort uses packed 64-bit (vertex, face) keys and
binary search; CSR uses the same count/prefix/fill and in-place cursor shift.
The scan checks each triangle. Each case was run once in a separate process,
with peak RSS from /usr/bin/time. RSS includes the triangle array and process
overhead; it is not just the index. Construction excludes input generation
and query excludes construction. Unlike production, this proxy omits validation,
cancellation and output allocation.

| Faces | Method | Build ms | Query ms | Queries | Peak RSS KiB |
|---:|---|---:|---:|---:|---:|
| 1,000,000 | Scan | 0 | 10.593 | 16 | 13,312 |
| 1,000,000 | CSR | 18.289 | 2.198 | 100,000 | 27,008 |
| 1,000,000 | Hash | 62.411 | 9.692 | 100,000 | 64,256 |
| 1,000,000 | Sort | 68.484 | 25.670 | 100,000 | 36,736 |
| 10,000,000 | Scan | 0 | 115.289 | 16 | 118,784 |
| 10,000,000 | CSR | 104.247 | 4.466 | 100,000 | 255,488 |
| 10,000,000 | Hash | 655.761 | 12.612 | 100,000 | 627,712 |
| 10,000,000 | Sort | 671.798 | 47.498 | 100,000 | 353,152 |

The three indexed methods returned identical 100,000-query checksums:
299783300950 (1M) and 3000157746849 (10M). Scan used only 16 queries,
so do not compare its aggregate time directly. All queries use a seeded
LCG (initial 1234, multiplier 1664525, increment 1013904223, wrap u32),
vertex = state modulo vertex_count, and sum(face ID + 1). At 10M, CSR
index logical payload is 140024008 bytes (not including the input).
The proxy suggests selecting CSR for dense indexed meshes; it does not
establish a Rust speedup, sparse-ID performance, or end-to-end GUI performance.

## Reproduce native Rust measurements

The new standalone example imports the actual production incidence
implementation without requiring application dependencies. Run each mode in
a separate process, repeat at least five times, record medians and peak RSS.
The first_16 checksum should match scan; full indexed checksums should match.
The CSR mode also checks representative edge and face-neighbour queries
against an independent full scan and times three edge lookups per sample.

```sh
rustc --edition=2024 -O examples/mesh_incidence_benchmark.rs -o mesh_incidence_benchmark
for rows in 500 5000; do
  for mode in scan csr hash sort; do
    /usr/bin/time -v ./mesh_incidence_benchmark "$mode" "$rows"
  done
done
cargo test --locked --lib mesh_topology_queries
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
```

Native Rust commands above were **not executed in the authoring environment**.
Existing node tests cover boundary/non-manifold/isolated/coincident-coordinate
cases, invalid inputs, cancellation and output limits. Added tests compare
generated vertex and edge rows against scans, test a skewed high-degree star,
duplicates/reversed faces and snapshot edits. Native CI and release timings
are still required before merge. No claim of Rhino/GH numerical parity or
mesh repair, remeshing, QEM, SubD or printability improvement.
