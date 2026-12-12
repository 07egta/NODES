# #1409 cross-layer B-rep integration gate

Refs #1409; partial, do not close. Base main 29305e2b9b9015ac1143966cab004438eed03623. Independent test-only increment; no changes to registry, evaluator, port IDs, CAD objects, serialization or precision kernel.

## Coordination

| Existing draft | Exact head | Check run | Observed result |
|---|---|---|---|
| #1244 Deconstruct Brep | d46a46bf4fea847c328873985a7b5c0e3ff69e7e | [47939613027](https://github.com/07egta/NODES/actions/runs/47939613027) | Linux formatting failed; Windows skipped |
| #1245 Box | 3684937cd38509829e656b04b1b59f49a282a8ed | [47939617718](https://github.com/07egta/NODES/actions/runs/47939617718) | Linux formatting failed; Windows skipped |
| #1246 mass properties | 2740b5f496ae45b302b23f8e6fa53adaf12319bc | [47939772608](https://github.com/07egta/NODES/actions/runs/47939772608) | Linux formatting failed; Windows skipped |

Actual patches inspected: #1244 owns src/brep_edit_nodes/deconstruct.rs, #1245 owns src/gh_box_analysis.rs, #1246 owns src/mass_outputs.rs. Each has node-local typed tests, but none provides ordinary graph routing. #1117 owns native port graph, #1130 evaluator, #1119 registry/grouped outputs, #1134 independent CAD objects. Do not copy their code into this branch. Current declared_outputs only exposes primary, XYZ for points, and Dispatch A/B.

## Independent analytical fixtures

All coordinates in mm. Absolute tolerance 1e-7 for these small integer planar shapes; not a general curved B-rep tolerance or a Rhino runtime comparison.

- Asymmetric rectangular through-hole prism: outer 12 x 8, hole (7,1)-(10,3), height 5. Section 90 mm2, volume 450 mm3, total area 430 mm2, 10 faces/24 edges/16 vertices; volume centroid (525/90,372/90,2.5). Area centroid from two caps and outer/inner walls separately is (2675/430,1644/430,2.5). Area centroid must not be conflated with volume centroid. Cross-check oriented native records through native codec; compare face/edge incidence and face area-weighted moments.
- Open sheet with same asymmetric hole: 90 mm2, area centroid (525/90,372/90,0); two loops, eight edges; volume error.
- Ordinary graph 10 x 20 x 30 exact box: area 2200, volume 6000, center (0,0,15); six extracted faces, eight vertices, four edges/neighbors of selected face. Existing primary output trees are fixed, serialized and decoded, then downstream face areas recomputed. This is legacy value fixing, not independent CAD Bake or secondary port selection; STEP-based fixing cannot certify persistent face identity.
- Zero/negative/nonfinite exact solid dimensions and mesh-only body must not publish native decomposition. This is rejection, not GH Box degeneration equivalence.

## Compatibility / remaining integration

GH1 public component listing (Grasshopper Surface 1.0.0.0, 2023-12-12): [Deconstruct Brep](https://grasshopperdocs.com/components/grasshoppersurface/deconstructBrep.html) F Surface/E Curve/V Point; [Deconstruct Box](https://grasshopperdocs.com/components/grasshoppersurface/deconstructBox.html) P/X/Y/Z; [Area](https://grasshopperdocs.com/components/grasshoppersurface/area.html) A/C; [Volume](https://grasshopperdocs.com/components/grasshoppersurface/volume.html) V/C. [RhinoCommon AreaMassProperties](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.areamassproperties/) and [VolumeMassProperties](https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.volumemassproperties/) distinguish area and volume moments. GH2 exact release/component behavior and live GH1 oracle are unverified. Native B-rep face copies retain trims; they are not necessarily equivalent to GH Surface type. The portable native snapshot IDs are shell-local, not persistent CAD object IDs. STEP re-import can reindex topology. Current kernel mass API may use tessellation; no claim of general exact area or volume centroid.

Remaining gates: route F/E/V, P/X/Y/Z and Box corners/properties plus A/C and V/C using shared native graph and existing draft contracts; preserve sparse/empty branch paths and per-item grouping; distinguish noncertified native approximation and mesh proxy; confirm face attributes, explicit stable references, actual port-specific CAD Bake and ordinary .morph reload. Do not mark #1409 solved until these gates and exact SHA Linux/Windows CI pass.

## Run

```sh
cargo fmt --all -- --check
cargo test --locked --test brep_cross_layer_1409
cargo clippy --all-targets --locked -- -D warnings
```

Local environment has no cargo/rustfmt and direct Git DNS failed. Assertions are authored against the pinned public APIs, not locally executed. Exact-head CI result must be recorded separately.
