# PLY attribute contract audit (2026-12-08)

Refs #261 (partial; do not close). Main snapshot: `29305e2b9b9015ac1143966cab004438eed03623`.
Source: [main import.rs](https://github.com/07egta/NODES/blob/29305e2b9b9015ac1143966cab004438eed03623/src/import.rs),
[main stl_export.rs](https://github.com/07egta/NODES/blob/29305e2b9b9015ac1143966cab004438eed03623/src/stl_export.rs),
[main persistence.rs](https://github.com/07egta/NODES/blob/29305e2b9b9015ac1143966cab004438eed03623/src/persistence.rs).
Specification: [Greg Turk, PLY 1.0](https://paulbourke.net/dataformats/ply/), [Library of Congress format description](https://www.loc.gov/preservation/digital/formats/fdd/fdd000501.shtml). Header-declared property order and scalar width control the byte stream; list count precedes indices. No universal unit or coordinate-frame field.

## Existing ownership and support matrix

[PR #1166](https://github.com/07egta/NODES/pull/1166) owns the importer, head `eb04f0dee87960684b9c1df4ad370fc68c88675a`.
Its [Check run 47837834381](https://github.com/07egta/NODES/actions/runs/47837834381) failed Linux formatting and skipped Windows. The baseline main push [Check 48012929493](https://github.com/07egta/NODES/actions/runs/48012929493) was cancelled. These are not successful runtime evidence. #1224 owns export placement fixtures; #1260 edits existing STL/PLY test isolation. This PR does not modify their files, existing workflows, codec, common point-cloud/mesh repair or file admission.

| Case | Main native read | #1166 source contract (not executed here) | Main writer |
| --- | --- | --- | --- |
| ASCII / binary LE / BE indexed triangles, XYZ | Not registered | All three, float/double, original order and indices | Binary LE only, double XYZ |
| Arbitrary vertex RGB (reordered fields) | Not registered | Typed `ply::parse` retains original RGB; ordinary mesh read rejects | Optional generated body palette, not imported RGB |
| Vertex normals (nx/ny/nz) | Not registered | Rejected | Not emitted |
| Extra vertex confidence, intensity, alpha; face material_id | Not registered | Rejected; no generic property carrier | Not emitted |
| Point-only, no face element or zero faces | Not registered | Rejected; triangle mesh only | Standalone point-only export rejected |
| Nontriangle faces, custom elements, texture coordinates | Not registered | Outside the declared subset | Triangle-only mesh |

The native `Mesh` API contains only vertices and triangles; do not interpret a successful geometry-only export as lossless attribute round-trip. PLY may legitimately describe point sets and additional properties. No implicit normals calculation or conversion to a mesh is a preservation result. Units are a NODES millimetre convention; the writer comment is not standardized metadata. Mixed mesh/point batches and arbitrary polygons are outside this fixture set.

## Independent fixtures

18 original, tiny PLY files under `tests/fixtures/ply_attribute_contract/`: XYZ, RGB, normals, extra scalar properties and point-only in each of ASCII, binary LE and binary BE (15); zero-face ASCII, face material ASCII, palette LE (3). Binary files were independently packed by Python struct for reference and byte-identically reconstructed for submission. Coordinates are exactly representable, deliberately offset; faces are [0,2,1], [0,1,3], [0,3,2], [1,2,3]. RGB values intentionally differ at every vertex and occur in interleaved/reordered header fields. Normals are explicitly authored, not computed from geometry. confidence is [0.125, 0.25, 0.375, 0.5], intensity [256,1256,2256,3256], alpha [255,224,193,162]; face material_id [4,5,6,7]. Palette oracle is independently set to [230,75,53] for all four vertices, corresponding to first-body palette.

External check with trimesh 4.11.1 and process=False: 18/18 coordinate and geometry/type checks, three RGB + one palette, three normals, three raw extra-vertex and one raw face-attribute checks all matched (coordinate max absolute error 0; RGB, face indices exact). Extra properties inspected in trimesh raw PLY metadata, not claimed to be retained by a downstream exporter. Reproduce in an isolated environment with trimesh==4.11.1 and numpy:
```sh
python tests/fixtures/ply_attribute_contract/verify_reference.py
```

## NODES verification and handoff

```sh
cargo test --locked --test ply_attribute_contract -- --nocapture
```

Four integration tests: exact independent binary schema/body comparison for uncolored and palette export; point-only export rejection; stable public native import admission and loss-boundary probe. The latter explicitly reports unavailable import on current main; a passing rejection test is not import or round-trip success. Tests target current geometry-only API; if later attributed API is integrated, update the contract with positive attribute assertions rather than relaxing silent-loss checks. The candidate-only `pr1166_probe.rs` is intentionally not a Cargo target on main. On an isolated checkout containing #1166 and these fixtures, copy that file to `tests/ply_attribute_candidate.rs` and run `cargo test --locked --test ply_attribute_candidate -- --nocapture`. It checks all three original RGB orders/values through the actual attributed API and separate rejection reasons. Do not copy it onto main until that API exists.

No local Rust compiler/Cargo or direct GitHub DNS was available; NODES Rust tests, candidate probe, Windows runtime and attribute round-trip are not locally executed. A path-scoped Windows workflow checks the exact PR head SHA and runs the focused native test; the existing full Check is unchanged. Record actual Actions outcome separately; do not treat queued/skipped/cancelled runs as success or merge this draft.
