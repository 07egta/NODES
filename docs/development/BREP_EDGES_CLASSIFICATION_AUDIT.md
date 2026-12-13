# Brep Edges audit (GH grouped output, partial)

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Scope: node-local classification and independent analytic fixtures.
Refs #1046 (partial, do not close).

## Audit

- GH1 Brep Edges takes B and emits three Curve lanes, En (Naked), Ei (Interior), Em (Non-Manifold).
- Main `src/surface_nodes.rs` BrepEdges accepts the old restricted Solid and emits one list of straight edge curves. Preserve this legacy behavior. `ExactBrepFaceEdges` returns local face edge indices, deduplicating seams, not classified edge curves.
- Main `multi_port::declared_outputs` has no Brep Edges grouped graph contract. This increment provides three named **portable curve** lanes and does not claim a registered GH-compatible node, Value::Curve conversion, Data Tree routing, or GUI sockets.
- Count native oriented edge uses (1, 2, >=3) via the existing validated snapshot. A seam can occur twice on one face; do not count distinct face IDs. Two opposite uses on one face are marked as a seam candidate, not proof of periodicity. Zero uses are an explicit error (no corresponding GH lane). Orientation/solid validity is separate.
- Return each edge exactly once, in shell/edge order within its lane, retaining its original carrier (including arcs, splines and procedural records). No spatial merging, tessellation, fitting, repair, or persistent identity. Cancellation is checked before/after snapshot acquisition and during classification; no partial result.

## Analytic expected values

| Fixture | En | Ei | Em |
|---|---:|---:|---:|
| Native closed box | 0 | 12 | 0 |
| Native box with one face removed | 4 | 8 | 0 |
| Planar quad | 4 | 0 | 0 |
| Quad as two triangles | 4 | 1 | 0 |
| Three triangles on one common edge | 6 | 0 | 1 |
| Periodic cylinder side with two circle rims and one seam | 2 | 1 | 0 |
| Two coincident, independent cylinder shells | 4 | 2 | 0 |

The non-manifold and periodic fixtures are structurally validated portable B-reps, not a claim that the native kernel can construct all such bodies. Geometry and edge identity are checked as exact portable records; fixture counts are analytic, not obtained from the classification code. Unused/invalid references, cancellation and legacy box output are also covered.

## Coordination and limits

#1244 owns exact Deconstruct Brep; #890 owns snapshot manifold/orientation diagnostics. No edits to those files, topology/kernel, sewing, graph evaluator, persistence, port registration or dependencies. The single module declaration in lib.rs is the only shared file addition. Registry/evaluator integration (#1119/#1130 and related owners) and exact model Curve conversion require separate coordination. GH runtime comparison is not performed; seam rule is a proposed NODES incidence contract consistent with the public trim semantics, not an externally verified GH oracle.

Validation commands: `cargo test --locked --test brep_edges_classification_contract`, `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --all-targets --locked`. Existing Check workflow covers all targets. Local environment has no cargo/rustfmt and git DNS failed; no local Rust execution or formatting success claimed.

## Public references

- https://www.rhino3d.com/docs/grasshopper/Surface/Brep-Edges/
- https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.edgeadjacency/
- https://mcneel.github.io/rhinocommon-api-docs/api/RhinoCommon/html/T_Rhino_Geometry_BrepTrimType.htm

Public behavior only, no proprietary source or icons copied.
