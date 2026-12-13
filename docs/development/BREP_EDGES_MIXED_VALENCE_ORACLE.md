# Brep Edges independent mixed-valence oracle

Base: `54b8034b38e25038460ccc14e0ae30952ddf6565`. Audit-only increment; no production, kernel, decomposition, sewing, persistence, registration, or workflow changes.

## Audit at the base SHA

GH1 Brep Edges accepts a Brep and has three Curve outputs: En (Naked), Ei (Interior), Em (Non-Manifold). The registered NODES `surface_nodes::run(NodeKind::BrepEdges, ...)` instead accepts the restricted `Value::Solid` and emits the 12 straight edges of a box as one list. `ExactBrepFaceEdges` produces face-local edge indices, not curve lanes. `multi_port::declared_outputs` has no classified Brep Edges ports. This fixture does not claim that graph routing or the GH component is already implemented.

Concurrent branches `audit/brep-edges-classification-20261208` and `audit/brep-edges-valence-dec08` already implement candidate classifiers; #1244 owns Deconstruct Brep and #890 owns manifold diagnostics. Do not duplicate their code or register a second node. This external, implementation-independent oracle can be consumed by either classifier after coordination.

## Analytic input and expected outputs

`tests/fixtures/brep_edges_mixed_valence.json` contains a structurally valid portable v3 Brep with separated shells and explicit expected ordered pairs [shell index, edge index]. The pairs refer to snapshot-local IDs only.

| Shell | Geometry | En | Ei | Em |
|---|---|---:|---:|---:|
| 0 | Closed 2 mm cube, six outward planar faces | 0 | 12 | 0 |
| 1 | Planar quad with inner square hole, adjacent extension and two faces at one edge | 15 | 1 | 1 |
| 2 | Open periodic cylinder, radius 1 mm, height 2 mm | 2 | 1 | 0 |
| 3 | Open cylinder with a planar fin sharing its periodic seam | 5 | 0 | 1 |
| Total | 38 edge records | 22 | 14 | 2 |

Shell 1 has 17 edges: edge 0 is used by three faces, edge 1 by two, and edges 2–16 once. Its inner loop is not part of the outer boundary cycle. Shell 2 has two circular rims and one seam used twice by the same face. Shell 3 has two circular rims, three fin boundary lines and a seam with **three trims but only two distinct faces**. Counting distinct adjacent faces would wrongly classify the ordinary seam as naked and the fin seam as interior. Coincidence or a closed edge with equal endpoint IDs does not determine valence.

The expected partition is explicitly authored; the test checks completeness, uniqueness, lane ordering, original curve records and exact oriented use locations against the existing `BrepSnapshot` API. Four circular rims must retain full circle curves rather than zero-length endpoint chords. This is a portable structural/analytic fixture, including intentional non-manifold topology; it is not a geometric validity certificate or proof that the native modeller can construct the compound.

## Handoff / limitations

The NODES candidate convention is 1, 2, and at least 3 oriented edge uses; zero uses must not be silently emitted as naked. The public RhinoCommon documentation describes seams and non-manifold seam trims but GH runtime parity was not exercised. The mixed fixture does not test the candidate adapters, graph ports, or Data Tree routing on this base. After a candidate is accepted, compare its actual three output lists with the fixture (counts, order, curve type and geometry; do not infer IDs from coordinates). No tolerance-based weld, kernel changes, or decomposer modifications are needed.

Existing Check workflow runs `cargo test --all-targets --locked`. Focused command: `cargo test --locked --test brep_edges_mixed_valence_oracle`. The fixture was independently checked with a JavaScript loop/incidence audit; Rust formatting, build, Clippy and tests were not locally executable (cargo/rustfmt missing, direct git DNS failed). Check the PR head SHA's actual Actions run before claiming success.

Public references:
- https://www.rhino3d.com/docs/grasshopper/Surface/Brep-Edges/
- https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.breptrimtype/
- https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.brepedge/
- https://www.rhino3d.com/docs/grasshopper2/topics/TopologicalFaults.html
