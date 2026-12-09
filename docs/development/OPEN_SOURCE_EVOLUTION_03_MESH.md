# OPEN SOURCE EVOLUTION Ω03 — mesh-only GPU preparation

Baseline: `220d0c30b52ae1900881662f07766599eca42dcd`. This is an incremental implementation, not a full
Manifold/OpenSubdiv port.

## Source survey and boundaries

- [Manifold](https://github.com/elalish/manifold) (Apache-2.0): topological
  robustness, Boolean intersection classification, halfedges, BVH, degeneracy
  handling. General mesh Boolean remains unimplemented by this change.
- [meshoptimizer](https://github.com/zeux/meshoptimizer) (MIT): separate index
  locality and vertex fetch stages; use cache models as diagnostic estimates.
  This patch implements its own simple bounded ordering heuristic and first-use
  remap from the documented concepts; no upstream source code copied.
- [OpenSubdiv](https://github.com/PixarAnimationStudios/OpenSubdiv) (TOST; consult
  upstream LICENSE.txt/NOTICE.txt before redistribution): regular and
  extraordinary patch evaluation and semi-sharp creases. No port in this patch.
- [robust](https://github.com/georust/robust) (MIT OR Apache-2.0): adaptive
  orientation predicates. Useful for subsequent certified intersections; no
  dependency or copied code in this patch.

The public node inputs require Mesh. Exact NURBS, B-rep and SubD cages are
not silently converted. Coordinates remain f64, and faces are neither removed
nor welded. No new dependencies, C++ or FFI.

## Implemented nodes

| Node ID | Contract |
| --- | --- |
| MeshGpuCacheOptimize | Explicit face reorder, preserves vertex IDs and oriented triangle multiset. Candidate accepted only if modeled FIFO16 and FIFO32 are both non-worse, with at least one strict improvement. |
| MeshGpuVertexFetch | First-use vertex remap, preserves face order and winding; retains unreferenced vertices. |
| MeshGpuCacheMissRatio | Average modeled FIFO16 misses per triangle; 0 for empty mesh. |

Use face optimization before vertex fetch. Face IDs or vertex IDs respectively
change, so avoid these nodes if downstream external metadata depends on IDs.
Transparency / overdraw and hardware-specific GPU timings are not modeled.
Optimization is optional and does not change existing node behavior.

The cache simulation is O(V+F). Stable ordering runs in fixed blocks of 4096
faces, O(F log 4096), with cancellation between blocks and periodically during
validation/scans. Extra memory is O(V+F); existing MAX_VERTICES/MAX_TRIANGLES
bounds are checked. Vertex remapping is O(V+F). No claims of measured peak
memory or GPU speedup.

## Verification

```sh
cargo test --locked --lib mesh_gpu
cargo test --release --locked --test mesh_gpu_bench -- --ignored --nocapture
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
```

The ignored benchmark generates a 160801-vertex, 320000-face grid and prints
CPU elapsed time and estimated ACMR. It does not assert wall-clock speed.
The regression oracle is 40 interleaved independent quads: FIFO16 is 3 misses
per face before and 2 after sorting. These are expected values, not executed
Rust results. Rust toolchain unavailable in the authoring environment; CI
verification is required before merge.

## Related work / integration queue

Review #224 (mesh BVH/contact/orthogonal Boolean), #221 (SubD crease safety),
#220 (adaptive tessellation), #255 (incidence queries), #99 (topology and holes),
#215 (additional Grasshopper mesh nodes). Do not merge overlapping/unverified
implementations merely because a title matches. Validate candidate against
current main and review actual behavior. General mesh Boolean, robust
self-contact, simplification with bounded geometric error, LOD, semi-sharp
creases and exact limit evaluation remain separate tasks.
