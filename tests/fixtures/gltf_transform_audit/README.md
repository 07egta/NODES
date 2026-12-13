# 独立 glTF / GLB Transform 監査

Refs #261, #952. Test-only stacked draft: codec head 00e4d8b386b7d8a799c5c208eb68ba31281952e0; main at inspection 29305e2b9b9015ac1143966cab004438eed03623 did not contain gltf_io. No production, dependency, renderer, instancing, shared transforms, material UI or workflow changes. The base branch is #952's branch, not main; do not merge or change #952 without its owner's review.

## Independent fixtures
Two original files, same one slanted triangle and four named instances. Constructed from Khronos glTF 2.0 sections [3.4](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#coordinate-system-and-units), [3.5.3](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#transformations), [3.7.4](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#instantiation), and [4](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#glb-file-format-specification), not by the NODES codec. Local positions (0,0,0), (2,0,1), (0,1,1), source unit normal (-1,-2,2)/3; float32 positions/normals, uint16 indices 0,1,2, 78 declared binary bytes (80 in the GLB BIN chunk). Both are self-contained.

glTF is right-handed, Y-up, meters. NODES documents the right-handed rotation/unit conversion (x,-z,y)*1000; inverse (x,z,-y)/1000. Local TRS applies S then R then T; world transform is parent times child. Negative global determinant reverses triangle winding when baking; a second reflection restores it. Nonuniform scales transform explicit normals by inverse-transpose then normalize. A matrix is column-major; its translation occupies entries 12–14 (zero-based).

Expected glTF world coordinates (meters), normal direction before normalization:

| Instance | World mapping | det | Positions | Normal |
|---|---|---:|---|---|
| mirror | (-3-6y,2-2z,17-4x) | -48 | (-3,2,17); (-3,0,9); (-9,0,17) | (4,-12,3)/13 |
| double_mirror | (9-6y,2-2z,17+4x) | +48 | (9,2,17); (9,0,25); (3,0,17) | (4,-12,-3)/13 |
| matrix | (10+2x,-1-z,2+3y) | +6 | (10,-1,2); (14,-2,2); (10,-2,5) | (-3,-12,-4)/13 |
| identity | (x,y,z) | +1 | (0,0,0); (2,0,1); (0,1,1) | (-1,-2,2)/3 |

## Actual independent reference run (2026-12-08)
The exact fixture Git blob IDs were computed locally and matched the uploaded blobs: glTF af45a71c2eed1647c0c123eb09136298537f5dc6; GLB 1a818ab586e2772d363806622a777f64ff5a4cb8.

Python trimesh 4.11.1 / NumPy 2.3.5; Playwright 1.57.0 / Chromium 144.0.7559.96 / Three.js r140 GLTFLoader (bundled offline in trimesh). The loader parsed the original two files, not a trimesh re-export. Both independently matched all four named instances, all 12 world positions, signs and normal directions (including determinant-corrected face normal). Results identical for both containers:

| Independent reference | Max component position error (m) | Max Euclidean unit normal error |
|---|---:|---:|
| trimesh | 0.0 | 1.1443916996305594e-16 |
| Three.js loader | 3.9968028886505635e-15 | 3.554447978966673e-16 |

Pixel-level rendering is **NOT VERIFIED**: Chromium reported Error creating WebGL context for both. Numerical scene-graph/normal comparison passed, not a visual raster match. Khronos Validator was not run. The checks do not claim that NODES itself ran.

Reproduce from this directory (external optional dependencies; no changes to Cargo or CI):
```sh
python -m pip install trimesh==4.11.1 numpy==2.3.5 playwright==1.57.0
python check_external.py --chromium /path/to/chromium
```
On a WebGL-capable machine, the script additionally attempts a fixed-camera render and compares the two PNG byte streams. Treat an explicit raster NOT RUN as incomplete, not success. For manual check, open both files separately in the [Khronos Sample Viewer](https://github.khronos.org/glTF-Sample-Viewer-Release/), select the same camera/lighting and examine all four front-facing triangles from the negative-Y direction.

## NODES checks and scope
`cargo test --locked --test gltf_transform_oracles` (three normal integration tests on #952's API; default Cargo discovery). Tests cover independent original imports, cross-container hierarchy/NORMAL byte retention, native mesh geometric winding, and direct inspection of native export POSITION and indices independently of the import conversion. Optional environment variable NODES_GLTF_AUDIT_EXPORT_DIR writes native.gltf and native.glb for external inspection. No claim of successful Rust execution: local Rust absent. Native Mesh has only positions/triangles; explicit NORMAL and hierarchy do not survive flattening. Document preserves original local normal accessors and transforms, not evaluated vertex normals. Native export does not emit NORMAL; geometric normal can be reconstructed from triangles. A visual comparison of NODES output vs viewer requires running the Rust test and importing the generated exports (not done here).

Existing codec CI: Check run [47715517164](https://github.com/07egta/NODES/actions/runs/47715517164) failed at Linux Check formatting; later tests and Windows skipped. Engine perf run 47715517149 skipped. Record this new PR head's CI separately; do not report base results as new-head success. No owner files touched.
