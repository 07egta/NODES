# Native glTF / GLB scale and landmark check

The original synthetic geometry is two deliberately separate box meshes, not
a fused or printable assembly. The assembled extents are 40 × 20 × 80 mm.
The small key is offset to one top corner so a position error can be separated
from the overall scene bounds. No codec, material or renderer change.

From the repository root in a compatible Rust and Blender environment:

```sh
out="$(mktemp -d)/書き出し確認"
mkdir "$out"
NODES_GLTF_KEYED_OUTPUT_DIR="$out" cargo test --locked --test gltf_keyed_native_audit -- --ignored
blender --background --python-exit-code 1 --python tests/fixtures/gltf_keyed_audit/check_blender.py -- "$out"
```

The ignored Rust test requires an empty destination and runs the native writer
for both formats. The separate Blender consumer checks world-space coordinates
from the scene objects, the glTF's embedded buffer, and matching per-body
landmarks across the two formats. It writes two synthetic GLB negative
controls into the same directory: an added 1,000× scene transform and a moved
key that leaves global bounds unchanged. These copies are not product output.

Expected file coordinates in meters (X, Y-up, Z): merged bounds
(.005, .000, −.033)–(.045, .080, −.013), with key bounds
(.030, .070, −.020)–(.045, .080, −.013). This checks import geometry, not pixels,
material appearance, Khronos Validator conformance, Windows, or iPad behavior.
