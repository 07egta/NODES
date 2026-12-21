# Bounded offline mesh PNG export

This is an independent CPU exporter for design illustrations, not a new
photorealistic renderer. It uses the existing `raster::Frame` depth rules
without picking, viewport LOD, live texture upload or GPU Compute changes.

## Usage

```sh
cargo run --release --locked --bin nodes-render -- design.morph design.png 3840 2160 --samples 2 --transparent
cargo run --release --locked --bin nodes-render -- design.morph poster.png 16384 8192 --samples 4 --memory-mib 32 --tile 256 --timeout-ms 900000
```

All explicit Output nodes must be enabled and contain nonempty Mesh values.
The restricted graph API is used; graphs containing unsupported/executable
nodes must be converted to supported mesh outputs outside this tool.
Fixed orthographic views: iso, top, front, right. Models are fitted with a
5% margin per side in the limiting direction. Shading is neutral face-normal
grayscale, not the interactive renderer's materials, lighting, shadow, curves,
points, wireframe, selection, or camera. Explicit tessellation is required
for NURBS/B-rep; this exporter does not silently approximate them. No GUI
dialog or integration with the normal viewport is provided in this increment.

The public library entry point is `nodes::image_export::save_meshes_png`,
accepting borrowed meshes, options and a cancellation predicate. 1, 2, 4
samples per axis (1, 4, 16 subpixels); linear-light resolving and straight alpha
avoid dark transparent fringes. Background can be any solid RGB through the
library, or white/transparent in the CLI. PNG is 8-bit RGBA, sRGB, lossless;
stored DEFLATE deliberately trades larger files for bounded streaming memory.
No JPEG, HDR, material transparency, ray tracing or physically based effects.

## Bounds

- Dimensions 1..16384 each; at most 134217728 output pixels.
- At most 2000000 triangles; projected scene is budgeted before allocation.
- Requested tile 16..512 pixels, automatically reduced within 256 KiB..512 MiB
  exporter-owned allocation budget. CLI defaults to 64 MiB.
- Peak estimate: projected triangle bytes + one RGBA row band (including
  filter bytes) + one supersampled colour/depth frame (8 bytes per subpixel)
  + 256 KiB fixed allowance. Input graph/meshes, allocator metadata, OS and
  process RSS are excluded; this is not a system-wide memory cap.
- Tiles share the global sample grid, depth order and image framing. Numerical
  f32 coverage at near-degenerate edges may differ by rounding; no universal
  bit-identical tiled/untiled claim. Sequential CPU only; no new workers.
- Cancellation checks during scene preparation, tile/triangle batches, output
  rows and PNG chunks. A single raster triangle or blocking filesystem write
  cannot be interrupted instantly. CLI has a cooperative 300s default deadline,
  configurable with --timeout-ms. Hard process termination may leave the
  existing atomic writer's unpublished staging file. The previous destination
  is never deliberately removed before successful staging.
- Maximum uncompressed image payload is about 512 MiB plus PNG overhead;
  ensure disk space. No compression-quality setting because pixels are lossless.

## Validation

```sh
cargo fmt --all -- --check
cargo test --locked --lib image_export
cargo check --locked --bin nodes-render
cargo clippy --all-targets --locked -- -D warnings
```

Tests exercise actual PNG decoding, transparency and partial coverage,
tile boundaries on a deterministic aligned triangle, translated geometry,
invalid data, large-image allocation planning and midstream cancellation
preserving the destination. The large plan test does not allocate or render
a full 16K file. Actual Windows/Intel hardware timing, peak RSS and visual
quality on representative scenes must be measured separately; no claim of
commercial-CAD parity is made.
