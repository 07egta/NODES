# Embedded texture export audit (glTF 2.0 / GLB)

Stacked on #952, not on main. Complements #1434 (coordinate and transform
oracles) and the parallel index-boundary/PBR-factor branch. This fixture
targets image payloads and texture reference retention, not their rendering.

The original self-contained triangle uses metres, explicit unit normals,
UVs and unsigned-byte indices. A 70-byte original 1x1 RGBA PNG is used once
as an image bufferView and once as a data URI. The single 170-byte buffer
forces two bytes of GLB BIN padding. The texture sampler and three PBR
texture references are checked separately from the native Mesh path.

References: https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html
(sections 3.6, 3.7, 3.8, 3.9, 4); https://github.com/KhronosGroup/glTF-Validator.

## Reproduce on the exact checked-out SHA

Run `cargo test --locked --test gltf_texture_export`. To retain actual
exported files, set NODES_GLTF_TEXTURE_EXPORT_DIR to a new directory.
Then install the independent Khronos validator outside Cargo dependencies
and run the checker on both files (example in bash):

    export NODES_GLTF_TEXTURE_EXPORT_DIR="$(mktemp -d)"
    cargo test --locked --test gltf_texture_export
    npm install --prefix "$NODES_GLTF_TEXTURE_EXPORT_DIR/validator" --ignore-scripts --no-audit --no-fund gltf-validator@2.0.0-dev.3.10
    export NODE_PATH="$NODES_GLTF_TEXTURE_EXPORT_DIR/validator/node_modules"
    node tests/fixtures/gltf_texture_export/check.cjs "$NODES_GLTF_TEXTURE_EXPORT_DIR/textured.gltf" "$NODES_GLTF_TEXTURE_EXPORT_DIR/textured.glb"

The checker reads file bytes independently and requires zero official
validator errors by default; `--raw-only` explicitly skips Khronos.
An offline run with the original reference JSON and independently packed
reference GLB passed raw checks; that run is not a NODES export test.
The authoring environment lacks Rust and cannot reach npm. Do not treat
the offline result as native execution or Khronos validation.

Native Mesh stores only positions and triangles, not texture or material
assignments, UV or normals. This is a Document metadata/payload contract
only. External images remain explicitly unsupported for re-export.
No renderer, mesh generation, common workflow or dependency changes.
