# GPU instancing experiment (partial #167, #171)

## Scope and architecture

Base main: 1daf5712ac431d53aad5bdc8fa8db1e64cde10f5.
The actual NODES viewport currently projects CPU-side triangles into
`Frame::with_picking` in src/viewport.rs and transfers an RGBA egui texture.
The fallback painter builds an egui mesh. Neither submits each repeated mesh
as a GPU draw call. The existing wgpu 27 dependency is a compute path, and
eframe uses glow. Consequently the experiment below is NOT a product
performance baseline or an integrated viewport renderer. A retained
instance representation and a depth/pick-coherent graphics pass are needed
before the desktop can benefit. No production geometry, scene, renderer,
Cargo, export, or other PR branch was modified.

Related open changes: #842 and #866 (CPU raster), #1090 (viewport styles),
#1092 (shared block definitions/transforms), #1175 (preview mesh chunks/LOD).
No dependency on these branches for this standalone experiment. Coordinate
the eventual Rust/glow or wgpu integration with their owners; do not change
the block/scene model or override viewport work in this PR.

## Reproduction

On Linux with Python 3, Mesa-compatible EGL 1.5 and desktop OpenGL >= 3.3
(surfaceless platform support):

```sh
python -m py_compile tools/gpu-instancing-lab/benchmark.py
python tools/gpu-instancing-lab/benchmark.py
```

Do not use Python -O; the fixture uses assertions as its test oracle.
Run in a separate process; absence of EGL or GL support is a failure to run,
not a successful zero-duration test. No pip dependencies, Rust dependencies,
startup or distribution changes. Python ctypes is a temporary independent
developer measurement harness because this editing environment has no Rust
toolchain, native checkout or physical GPU; a product implementation must
be Rust using the existing graphics backend. No continuing runtime Python
dependency or new redistributable libraries are proposed.

The two modes use the same GLSL program, same 1024 x 1024 offscreen
color/owner/depth target, same six-vertex quad and same per-object data.
The baseline expands six vertices per object, including attributes, into
one buffer, then issues N ordinary draw calls. The instanced mode uploads
one 48-byte shared vertex buffer and N 52-byte instance records (2D affine
rotation/translation and depth, RGBA, low/high u32 of the selection ID),
sets vertex divisors and submits one glDrawArraysInstanced call. The full
RGBA8 and RG32UI output bytes must match, with independent center-pixel
color/ID checks for every occurrence (including zero ID). An overlapping
front/back test in both draw orders checks depth-coherent IDs and color;
background uses all-ones ID, distinct from zero. This sentinel is only
a fixture convention; production must support all existing u64 IDs,
including u64::MAX, using a separate hit-valid marker or dense owner map.
This is a quad experiment, not general 3D affine/normal, perspective,
transparency, selected highlight or CAD surface coverage validation.

Timing: one warm-up and three measured frames per mode; CPU wall time
around clear, draw submission and glFinish. Buffer creation/upload and
readback are outside timing. FPS = reciprocal of median frame time.
Baseline runs first and includes Python ctypes per-call overhead, so
ratios are neither Rust-native nor guaranteed GPU performance. Buffer size
queried with GL_BUFFER_SIZE: vertex/instance buffer payload only,
excludes framebuffer, driver allocation, staging, alignment and actual
resident VRAM. Baseline is deliberately expanded and per-object-drawn;
an indexed or already-batched native baseline may be substantially better.

## Observed results (2026-12-08 JST)

Source blob b219ba742b0bb351730558e8289dd367aad35f49, commit
230d2350e7acdab851904795bf59efc24b9867ed, exact byte match to the locally
executed source. Python syntax check and complete experiment passed.
Mesa llvmpipe (LLVM 19.1.7, 256 bits), OpenGL 4.5 core Mesa 25.0.7-2,
CPU software rendering; no physical GPU device available. See
results-llvmpipe.jsonl for each raw timing and GL buffer query.

| Instances | Baseline FPS | Instanced FPS | Draw calls before/after | Buffer bytes before/after |
| ---: | ---: | ---: | ---: | ---: |
| 1,000 | 587.30 | 957.41 | 1000 / 1 | 360000 / 52048 |
| 10,000 | 79.44 | 299.17 | 10000 / 1 | 3600000 / 520048 |
| 100,000 | 8.71 | 40.60 | 100000 / 1 | 36000000 / 5200048 |

All 111,000 individual center-pixel color/ID checks and full image equality
checks passed; overlapping depth test passed in both orders and modes.
Physical GPU FPS, GPU time, physical VRAM and Windows Intel Arc:
NOT MEASURED. Root cargo fmt/check/clippy/test unavailable locally; inspect
CI against the final PR head, not against the fixture-only commit or an
older branch.

## Integration gate (not implemented here)

- Retain immutable local geometry and stable resource identity; never infer
  identity from a lossy position hash. Batch only identical geometry and
  compatible material, topology, winding and draw state; prevent stale
  buffers on revisions and release resources on device/context loss.
- Retain per-occurrence affine transforms, normals (inverse transpose and
  mirrored determinant handling), color and full selection ID. Render
  color and owner with the same depth, clipping and visibility. Preserve
  CPU fallback and exact shape/export, wire/point and overlay behavior.
- Coordinate with existing viewport/block/LOD owners. Scene currently
  flattens triangles, so this PR deliberately does not claim integration
  without a compatible source of reusable geometry and transforms.
- Repeat with native Rust backend on Windows Intel Arc and another hardware
  adapter, identical viewport/camera/mesh, indexed non-instanced baseline,
  1k/10k/100k instances. Record median/p95, draw calls, buffer allocation,
  driver-reported resident VRAM (or explicitly unavailable on UMA), upload,
  render and pick times, color/owner/depth comparisons, context loss and
  exact export regression. Separate software renderer from hardware.
- Do not close #167 or #171, or merge as a product implementation, based on
  this prototype alone.
