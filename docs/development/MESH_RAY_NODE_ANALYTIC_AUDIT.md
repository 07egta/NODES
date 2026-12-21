# Mesh Ray node-specific contract audit

Baseline: [54b8034b38e25038460ccc14e0ae30952ddf6565](https://github.com/07egta/NODES/commit/54b8034b38e25038460ccc14e0ae30952ddf6565). 2026-12-08. Partial audit, not GH runtime certification.

## Versioned outputs

| Contract | Inputs | Outputs |
| --- | --- | --- |
| [GH1 Mesh / Ray](https://grasshopperdocs.com/components/grasshopperintersect/meshRay.html) | Mesh, start point, direction | first point X and Boolean H |
| [GH2 Mesh-Ray](https://www.rhino3d.com/docs/grasshopper2/specs/00000000e2a34c51bb9fdeff5a9c76c2.html), export 9.3.26341.6001, 2026-12-07 | Ms, Ry (line) | first point Pt, ray parameter Rt |
| [RhinoCommon Intersection.MeshRay](https://developer.rhino3d.com/api/rhinocommon/rhino.geometry.intersect.intersection/meshray) | mesh, Ray3d | first nonnegative ray parameter, negative on miss, optional mesh face index array |
| NODES MeshRayHits | mesh, origin, direction (point tuple) | all forward geometric points, including origin; ascending distance, shared edge deduplication |

The GH2 line/ray parameterization and exact GH miss point/sentinel require a runtime capture. Do not substitute model-unit distance for Rt without evidence. GH1 H is not GH2 Rt. Face IDs are RhinoCommon API metadata, not pins of either documented GH component. NODES exposes generic XYZ coordinate projections, not X/H or Pt/Rt. An empty valid point list and a node error are distinct.

NODES normalizes direction before its triangle intersection scan. The resulting internal parameter is model-unit distance, and it discards face identity when retaining only points. Original face references cannot be reliably reconstructed from deduplicated point coordinates. A shared-edge first hit can belong to multiple original triangles. A nonzero but tiny direction (norm <= 1e-12), a zero vector and nonfinite direction are currently rejected. Parallel/coplanar triangles are skipped; no general overlap classification is established.

## Analytic fixture expectations

The Rust integration target uses the existing public node entry point, not a replica of the raycaster. Absolute point/distance/explicit mathematical parameter tolerance: 1e-8 in these fixture units.

| Fixture | Geometric expectation | Reference only (not NODES output) |
| --- | --- | --- |
| Oblique R(s)=s(3,0,4), triangles at z=8,-4,4 in that order | (3,0,4), (6,0,8) | first original triangle ID 2; first distance 5, raw s=1; second ID 0, distance 10, s=2 |
| Direction scaled by 1/4 or 2 | same points and distances | raw first s=4 or 0.5, respectively; not a captured GH2 Rt |
| Reversed oblique ray | (-3,0,-4) | first ID 1, distance 5 |
| Two triangles of square at z=2, diagonal hit (1,1,2) | one geometric point | original triangle IDs {0,1} |
| Shared vertex (0,0,2), naked edge (0,1,2), interior (1.5,0.5,2) | one geometric point each | respectively {0,1}, {1}, {0} in original ordering |
| Start exactly on shared edge | point at origin; distance zero | both face references geometrically incident |
| Outside square / reverse-only / parallel miss | empty valid list | GH1 H=false; GH runtime point/sentinel unverified |
| Zero, signed zero, tiny vector, NaN, infinity, missing or mistyped input, cancellation | error, not valid miss | no fabricated parameter, distance, or face ID |
| Repeated graph evaluation | hit -> miss -> error -> different valid hits | no stale data from a previous input |

The distance and raw parameter checks derive from returned coordinates and the explicit mathematical ray; they do not assert nonexistent native output ports. Reference IDs above are independent geometric expectations, not API outputs. Face reversal and order permutation exercise the legacy geometric result without forcing a face identity convention.

## Known limitation and explicit reproducer

Two different triangles at z=0 and z=0.25, ray origin z=-500000000 and direction +Z: both distinct hits are representable and should be separate. Current shared ray-hit deduplication uses 1e-9 * (1 + abs(earlier distance)), about 0.5 in this case, and is expected from source inspection to collapse them. The ignored regression asserts the desired two-point result and deliberately does not lock in the incorrect merged output. It has not been executed.

Reproduce:
```sh
cargo test --locked --test mesh_ray_node_analytic_audit
cargo test --locked --test mesh_ray_node_analytic_audit distant_distinct_sheets_should_not_be_merged -- --ignored
```

The second command is a known-gap probe, not part of the normal green suite. Fixing shared hit clustering would require separately coordinated changes and containment-parity tests. No changes to BVH, generic raycast, renderer, inclusion, mesh topology, evaluation, persistence, registry or shared output contracts.

## Coordination and CI

- [#488](https://github.com/07egta/NODES/pull/488) and [#565](https://github.com/07egta/NODES/pull/565) are merged legacy normalization and origin-hit fixes; retain those behaviors.
- [#950](https://github.com/07egta/NODES/pull/950) already proposes first-point / numeric hit companions; do not duplicate or replace those nodes. It also owns the invalid-coordinate input checks. [#1450](https://github.com/07egta/NODES/pull/1450) covers broad versioned intersection output alignment and axial ray ordering; this independent fixture adds oblique parameter/distance, exact edge/vertex ownership expectations, graph recovery, and distant-sheet reproduction. [#1119](https://github.com/07egta/NODES/pull/1119) covers grouped output foundations. No dependencies on their unmerged branches.
- Two additive files only. Future version-specific multi-output adapter must preserve existing all-hit identity, retain solver event provenance, and distinguish a miss from invalid input. Do not infer reference IDs from XYZ.
- The existing Check workflow runs all targets on Linux and Windows. The develop branch also triggers a push check; PR check can evaluate the merge candidate rather than the literal branch commit. Record both run head SHA and event.
- Local cargo/rustc/rustfmt and direct GitHub clone are unavailable. Rust compile, formatting, Clippy, and actual runtime results are not claimed. Keep Draft; no merge.
